//! PTY 终端管理 — P2-005
//!
//! 使用 portable-pty（Windows 上为 ConPTY，Unix 上为 openpty）提供真正的
//! 伪终端。旧实现用 std::process 管道模拟，存在成套缺陷：
//! - 管道不是 TTY：shell 进入非交互模式，无回显、无行编辑、Ctrl+C 无效、
//!   无法 resize；
//! - GUI 进程派生控制台子进程会额外弹出独立的 conhost 控制台窗口
//!   （用户看到的"系统弹窗"来源），启动失败还会出现系统错误框；
//! - 管道输出按 OEM 代码页（中文系统为 GBK）编码，前端按 UTF-8 解码出现
//!   乱码；ConPTY 的 VT 流按约定统一为 UTF-8；
//! - 任一端句柄失效即 stdin EOF，shell 立即退出（[process exited]）。
//!
//! 事件契约保持不变：输出走 `pty-output-{id}`（payload { data }），退出走
//! `pty-exit-{id}`。错误一律通过 Result<String> 返回给前端内联展示，绝不
//! 触发任何系统对话框。

use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, Emitter};
use tokio::sync::Mutex;

/// 创建会话后返回给前端的信息：实际选用的 shell 与解析后的工作目录。
#[derive(Debug, Clone, serde::Serialize)]
pub struct PtyCreateInfo {
    /// 展示用名称（"PowerShell" / "Windows PowerShell" / "CMD" / "bash" …）
    pub shell: String,
    /// 实际可执行文件完整路径
    pub shell_path: String,
    /// 会话真实工作目录（绝对路径）
    pub cwd: String,
}

/// 选定的 shell：展示名 + 程序路径 + 启动参数。
#[derive(Debug, Clone)]
struct ShellSelection {
    label: &'static str,
    program: PathBuf,
    args: Vec<&'static str>,
}

/// 在 PATH 中查找可执行文件。
fn find_in_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

/// shell 选择：Windows 优先 pwsh（PowerShell 7+），回退 Windows PowerShell，
/// 最后 cmd；Unix 用 $SHELL，回退 bash / sh。
fn select_shell() -> ShellSelection {
    #[cfg(windows)]
    {
        // pwsh / powershell 用 -NoLogo 抑制版权横幅：横幅在中文系统按 OEM
        // 代码页输出最容易出乱码，且 §3.7 要求打开即见提示符。
        if let Some(program) = find_in_path("pwsh.exe").or_else(|| {
            std::env::var_os("ProgramFiles")
                .map(|pf| PathBuf::from(pf).join("PowerShell").join("7").join("pwsh.exe"))
                .filter(|p| p.is_file())
        }) {
            return ShellSelection { label: "PowerShell", program, args: vec!["-NoLogo"] };
        }
        let system_root =
            std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("C:\\Windows"));
        let windows_powershell = system_root
            .join("System32")
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe");
        if let Some(program) =
            find_in_path("powershell.exe").or_else(|| windows_powershell.is_file().then_some(windows_powershell))
        {
            return ShellSelection { label: "Windows PowerShell", program, args: vec!["-NoLogo"] };
        }
        let comspec = std::env::var_os("ComSpec")
            .map(PathBuf::from)
            .filter(|p| p.is_file())
            .unwrap_or_else(|| system_root.join("System32").join("cmd.exe"));
        ShellSelection { label: "CMD", program: comspec, args: vec![] }
    }
    #[cfg(not(windows))]
    {
        if let Some(shell) = std::env::var_os("SHELL").map(PathBuf::from).filter(|p| p.is_file()) {
            let label = match shell.file_name().and_then(|n| n.to_str()) {
                Some("zsh") => "zsh",
                Some("fish") => "fish",
                Some("bash") => "bash",
                _ => "shell",
            };
            return ShellSelection { label, program: shell, args: vec![] };
        }
        for (label, path) in [("bash", "/bin/bash"), ("sh", "/bin/sh")] {
            let program = PathBuf::from(path);
            if program.is_file() {
                return ShellSelection { label, program, args: vec![] };
            }
        }
        ShellSelection { label: "sh", program: PathBuf::from("sh"), args: vec![] }
    }
}

/// 工作目录解析：显式请求的目录（存在才用）→ 用户主目录 → 进程当前目录。
/// 打包版从资源管理器/开始菜单启动时进程当前目录是 exe 所在目录
/// （如 C:\Program Files\Monolith），绝不能作为默认终端目录，因此主目录
/// 兜底在前、当前目录只作为主目录缺失时的最后手段（并记录警告）。
fn resolve_cwd(requested: Option<&str>) -> PathBuf {
    if let Some(requested) = requested {
        let path = PathBuf::from(requested);
        if path.is_dir() {
            return path;
        }
        tracing::warn!(requested, "terminal cwd does not exist; falling back to home directory");
    }
    if let Some(home) = dirs::home_dir().filter(|p| p.is_dir()) {
        return home;
    }
    tracing::warn!("home directory unavailable; terminal falls back to process cwd");
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

/// 跨读块的增量 UTF-8 解码器。
///
/// PTY 按字节块输出，多字节字符（中文、emoji）可能被切在块边界上；
/// 逐块 `from_utf8_lossy` 会把半个字符替换成 U+FFFD 造成乱码。此解码器
/// 把不完整的尾部字节留到下一块，仅对真正非法的字节输出替换符。
struct Utf8StreamDecoder {
    pending: Vec<u8>,
}

impl Utf8StreamDecoder {
    fn new() -> Self {
        Self { pending: Vec::new() }
    }

    fn push(&mut self, chunk: &[u8]) -> String {
        self.pending.extend_from_slice(chunk);
        let mut buffer = std::mem::take(&mut self.pending);
        let mut out = String::with_capacity(buffer.len());
        loop {
            match std::str::from_utf8(&buffer) {
                Ok(valid) => {
                    out.push_str(valid);
                    buffer.clear();
                    break;
                }
                Err(error) => {
                    let valid_up_to = error.valid_up_to();
                    out.push_str(std::str::from_utf8(&buffer[..valid_up_to]).expect("validated prefix"));
                    match error.error_len() {
                        // 非法字节序列：输出替换符并跳过
                        Some(invalid_len) => {
                            out.push('\u{FFFD}');
                            buffer.drain(..valid_up_to + invalid_len);
                        }
                        // 块尾不完整的多字节序列：留待下一块
                        None => {
                            buffer.drain(..valid_up_to);
                            break;
                        }
                    }
                }
            }
        }
        self.pending = buffer;
        out
    }

    /// 流结束时冲刷残留字节（只可能是被截断的序列，按替换符输出）。
    fn finish(self) -> String {
        if self.pending.is_empty() {
            String::new()
        } else {
            String::from_utf8_lossy(&self.pending).into_owned()
        }
    }
}

/// 终端会话：writer 负责输入，master 保活 ConPTY 并提供 resize，
/// killer 可独立于阻塞在 wait() 的回收线程终止子进程。
/// 会话从表中移除即析构 master —— ConPTY 关闭，读线程解除阻塞收到 EOF。
struct TerminalSession {
    writer: Box<dyn Write + Send>,
    master: Box<dyn MasterPty + Send>,
    killer: Box<dyn ChildKiller + Send + Sync>,
}

/// 终端管理器
pub struct PtyManager {
    sessions: Arc<Mutex<HashMap<String, TerminalSession>>>,
}

impl PtyManager {
    pub fn new() -> Self {
        Self {
            sessions: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// 创建新的终端会话。所有失败都以 Err(String) 返回，由前端内联展示。
    pub async fn create(
        &self,
        app: AppHandle,
        id: String,
        cwd: Option<String>,
        cols: u16,
        rows: u16,
    ) -> Result<PtyCreateInfo, String> {
        let shell = select_shell();
        let cwd = resolve_cwd(cwd.as_deref());
        tracing::info!(
            session = %id,
            shell = %shell.program.display(),
            cwd = %cwd.display(),
            "terminal shell selected"
        );

        let pty = native_pty_system()
            .openpty(PtySize {
                rows: rows.max(2),
                cols: cols.max(2),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|error| format!("openpty failed: {error}"))?;

        let mut command = CommandBuilder::new(&shell.program);
        command.args(shell.args.iter());
        command.cwd(&cwd);
        #[cfg(not(windows))]
        command.env("TERM", "xterm-256color");

        let mut child = pty
            .slave
            .spawn_command(command)
            .map_err(|error| format!("failed to launch {}: {error}", shell.program.display()))?;
        // slave 端句柄必须在 spawn 后立刻释放，否则子进程退出后 ConPTY
        // 不会关闭，读线程永远收不到 EOF。
        drop(pty.slave);

        let mut reader = pty
            .master
            .try_clone_reader()
            .map_err(|error| format!("failed to open pty reader: {error}"))?;
        let writer = pty
            .master
            .take_writer()
            .map_err(|error| format!("failed to open pty writer: {error}"))?;
        let killer = child.clone_killer();

        // 读线程：按块读取 → 增量 UTF-8 解码 → 推送前端；EOF/错误后补发
        // pty-exit。不能按行缓冲：提示符（PS E:\Monolith>）没有换行。
        let reader_app = app.clone();
        let reader_id = id.clone();
        tokio::task::spawn_blocking(move || {
            let mut decoder = Utf8StreamDecoder::new();
            let mut buffer = [0_u8; 8192];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(size) => {
                        let text = decoder.push(&buffer[..size]);
                        if !text.is_empty() {
                            let _ = reader_app.emit(
                                &format!("pty-output-{reader_id}"),
                                serde_json::json!({ "data": text }),
                            );
                        }
                    }
                    Err(_) => break,
                }
            }
            let tail = decoder.finish();
            if !tail.is_empty() {
                let _ = reader_app.emit(
                    &format!("pty-output-{reader_id}"),
                    serde_json::json!({ "data": tail }),
                );
            }
            let _ = reader_app.emit(&format!("pty-exit-{reader_id}"), serde_json::json!({}));
        });

        // 会话必须先入表、再启动回收线程：若 shell 秒退，回收线程可能抢在
        // 插入之前执行 remove（落空），死会话将永久滞留、ConPTY 不关闭、
        // 读线程收不到 EOF，前端也就永远等不到 pty-exit。
        self.sessions.lock().await.insert(
            id.clone(),
            TerminalSession {
                writer,
                master: pty.master,
                killer,
            },
        );

        // 回收线程：子进程退出（例如用户输入 exit）后移除会话并析构
        // master —— 这一步关闭 ConPTY，读线程才能解除阻塞、发出 pty-exit。
        let waiter_sessions = self.sessions.clone();
        let waiter_id = id;
        tokio::task::spawn_blocking(move || {
            let _ = child.wait();
            let removed = waiter_sessions.blocking_lock().remove(&waiter_id);
            drop(removed);
        });

        Ok(PtyCreateInfo {
            shell: shell.label.to_string(),
            shell_path: shell.program.display().to_string(),
            cwd: cwd.display().to_string(),
        })
    }

    /// 向终端写入数据（键入、粘贴、Ctrl+C —— ConPTY 会把 0x03 翻译成
    /// 控制台中断事件）。
    pub async fn write(&self, id: &str, data: &str) -> Result<(), String> {
        let mut sessions = self.sessions.lock().await;
        let session = sessions.get_mut(id).ok_or("terminal session not found")?;
        session
            .writer
            .write_all(data.as_bytes())
            .map_err(|e| e.to_string())?;
        session.writer.flush().map_err(|e| e.to_string())?;
        Ok(())
    }

    /// 调整终端大小（同步到 ConPTY，子进程会收到窗口尺寸变更）。
    pub async fn resize(&self, id: &str, cols: u16, rows: u16) -> Result<(), String> {
        let sessions = self.sessions.lock().await;
        let session = sessions.get(id).ok_or("terminal session not found")?;
        session
            .master
            .resize(PtySize {
                rows: rows.max(2),
                cols: cols.max(2),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| e.to_string())
    }

    /// 关闭终端会话：先终止子进程，再析构会话（关闭 ConPTY，读线程随之
    /// 结束）。会话已被回收线程移除时是无害的空操作。
    pub async fn kill(&self, id: &str) -> Result<(), String> {
        let session = self.sessions.lock().await.remove(id);
        if let Some(mut session) = session {
            let _ = session.killer.kill();
        }
        Ok(())
    }
}

impl Default for PtyManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── Utf8StreamDecoder ──

    #[test]
    fn utf8_decoder_passes_ascii_through() {
        let mut decoder = Utf8StreamDecoder::new();
        assert_eq!(decoder.push(b"PS E:\\Monolith> "), "PS E:\\Monolith> ");
        assert_eq!(decoder.finish(), "");
    }

    #[test]
    fn utf8_decoder_joins_multibyte_sequence_split_across_chunks() {
        // "终端" = E7 BB 88 E7 AB AF，故意在字符中间切开
        let bytes = "终端".as_bytes();
        let mut decoder = Utf8StreamDecoder::new();
        let first = decoder.push(&bytes[..4]);
        let second = decoder.push(&bytes[4..]);
        assert_eq!(format!("{first}{second}"), "终端");
        assert_eq!(decoder.finish(), "");
    }

    #[test]
    fn utf8_decoder_replaces_invalid_bytes_without_stalling() {
        let mut decoder = Utf8StreamDecoder::new();
        // 0xFF 永远不是合法 UTF-8 首字节
        let out = decoder.push(&[b'a', 0xFF, b'b']);
        assert_eq!(out, "a\u{FFFD}b");
        assert_eq!(decoder.finish(), "");
    }

    #[test]
    fn utf8_decoder_flushes_truncated_tail_on_finish() {
        let mut decoder = Utf8StreamDecoder::new();
        // 只推送"终"的前两个字节，流即结束
        let out = decoder.push(&"终".as_bytes()[..2]);
        assert_eq!(out, "");
        assert_eq!(decoder.finish(), "\u{FFFD}");
    }

    // ── resolve_cwd ──

    #[test]
    fn resolve_cwd_prefers_existing_requested_directory() {
        let dir = std::env::temp_dir();
        let resolved = resolve_cwd(Some(dir.to_str().expect("temp dir utf8")));
        assert_eq!(resolved, dir);
    }

    #[test]
    fn resolve_cwd_falls_back_to_home_for_missing_directory() {
        let ghost = std::env::temp_dir().join(format!("monolith-pty-ghost-{}", uuid::Uuid::now_v7()));
        let resolved = resolve_cwd(Some(ghost.to_str().expect("temp dir utf8")));
        assert_ne!(resolved, ghost);
        if let Some(home) = dirs::home_dir() {
            assert_eq!(resolved, home);
        }
    }

    #[test]
    fn resolve_cwd_defaults_to_home_not_exe_directory() {
        let resolved = resolve_cwd(None);
        if let Some(home) = dirs::home_dir() {
            assert_eq!(resolved, home, "default terminal cwd must be the user home directory");
        }
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(std::path::Path::to_path_buf));
        if let Some(exe_dir) = exe_dir {
            assert_ne!(resolved, exe_dir, "terminal must never start in the exe directory");
        }
    }

    // ── select_shell ──

    #[test]
    fn select_shell_returns_existing_program() {
        let shell = select_shell();
        assert!(
            shell.program.is_file() || shell.program == PathBuf::from("sh"),
            "selected shell must exist: {}",
            shell.program.display()
        );
        assert!(!shell.label.is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn select_shell_prefers_powershell_family_with_nologo() {
        let shell = select_shell();
        match shell.label {
            "PowerShell" | "Windows PowerShell" => {
                assert!(shell.args.contains(&"-NoLogo"), "banner must be suppressed");
                let name = shell.program.file_name().and_then(|n| n.to_str()).unwrap_or_default();
                assert!(name.eq_ignore_ascii_case("pwsh.exe") || name.eq_ignore_ascii_case("powershell.exe"));
            }
            "CMD" => {
                let name = shell.program.file_name().and_then(|n| n.to_str()).unwrap_or_default();
                assert!(name.eq_ignore_ascii_case("cmd.exe"));
            }
            other => panic!("unexpected shell label {other}"),
        }
    }

    // ── PTY 集成冒烟 ──

    /// 在真实 PTY（Windows 上为 ConPTY）中跑一条 echo，校验回显与退出码。
    ///
    /// 关键背景：portable-pty 以 PSEUDOCONSOLE_INHERIT_CURSOR 创建 ConPTY，
    /// conhost 启动时会向 master 侧发送光标位置查询（CSI 6n），并等收到
    /// 应答后才放行子进程。生产环境由 xterm.js 自动应答该查询；测试必须
    /// 手动应答，否则子进程永不执行、wait() 无限悬挂。
    #[test]
    fn pty_roundtrip_echo_reports_output_and_exit_code() {
        let pty = native_pty_system()
            .openpty(PtySize { rows: 24, cols: 80, pixel_width: 0, pixel_height: 0 })
            .expect("openpty should succeed");

        let mut command = if cfg!(windows) {
            let mut c = CommandBuilder::new("cmd.exe");
            c.args(["/d", "/c", "echo pty-echo-ok"]);
            c
        } else {
            let mut c = CommandBuilder::new("/bin/sh");
            c.args(["-c", "echo pty-echo-ok"]);
            c
        };
        command.cwd(std::env::temp_dir());

        let mut child = pty.slave.spawn_command(command).expect("spawn echo in pty");
        drop(pty.slave);

        // 应答 conhost 的光标位置查询（见函数注释），解除 INHERIT_CURSOR 等待。
        let mut writer = pty.master.take_writer().expect("pty writer");
        writer.write_all(b"\x1b[1;1R").expect("answer cursor query");
        writer.flush().expect("flush cursor answer");

        // 看门狗：环境异常时强杀子进程，把悬挂转化为明确的断言失败。
        let mut watchdog_killer = child.clone_killer();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(20));
            let _ = watchdog_killer.kill();
        });

        let mut reader = pty.master.try_clone_reader().expect("pty reader");
        let (sender, receiver) = std::sync::mpsc::channel::<Vec<u8>>();
        std::thread::spawn(move || {
            let mut buffer = [0_u8; 4096];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(size) => {
                        if sender.send(buffer[..size].to_vec()).is_err() {
                            break;
                        }
                    }
                }
            }
        });

        let status = child.wait().expect("wait for echo child");
        assert!(status.success(), "echo must exit cleanly, got {status:?}");

        let mut decoder = Utf8StreamDecoder::new();
        let mut output = String::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while std::time::Instant::now() < deadline && !output.contains("pty-echo-ok") {
            match receiver.recv_timeout(std::time::Duration::from_millis(200)) {
                Ok(chunk) => output.push_str(&decoder.push(&chunk)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        output.push_str(&decoder.finish());
        drop(pty.master);

        assert!(
            output.contains("pty-echo-ok"),
            "expected echo in pty output, got: {output:?}"
        );
        assert!(
            !output.contains('\u{FFFD}'),
            "pty output must decode as clean utf-8: {output:?}"
        );
    }
}
