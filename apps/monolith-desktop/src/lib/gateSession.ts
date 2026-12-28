// 登录门「本次运行已解锁」标记（sessionStorage）
//
// 背景：解锁状态原本只存在 App.tsx 的 useState 内存态，WebView2 默认右键菜单的
// 「刷新」或 F5/Ctrl+R 触发整页 reload 后即丢失，用户被踢回本地 PIN 登录门。
// sessionStorage 在同一 WebView 会话内跨 reload 存活、应用退出后自动清空，
// 生命周期恰好等于「本次运行」：
// - 通过登录门（PIN 校验成功 / 完成首次设置 / 访客直通）→ markGateUnlocked()；
// - App 启动判定 isGateUnlockedThisRun() 为 true → 跳过登录门直达主界面；
// - File > Log Out 主动锁定（monolith-logout 事件）→ clearGateUnlocked()，
//   之后即使刷新也会回到登录门。
//
// 与 monolith.gate.remember（localStorage，跨冷启动的「记住解锁」）互补：
// 本标记只覆盖单次运行内的 reload，不改变冷启动语义。
// 个别受限环境下 sessionStorage 可能抛异常，统一 try/catch 降级为「无标记」
// （代价仅是刷新后多输一次 PIN，不影响功能）。

const GATE_UNLOCKED_KEY = "monolith.gateUnlocked";

/** 本次 WebView 会话（应用运行期间）是否已通过登录门 */
export function isGateUnlockedThisRun(): boolean {
  try {
    return sessionStorage.getItem(GATE_UNLOCKED_KEY) === "1";
  } catch {
    return false;
  }
}

/** 通过登录门后调用：本次运行内 reload 不再要求重新解锁 */
export function markGateUnlocked(): void {
  try {
    sessionStorage.setItem(GATE_UNLOCKED_KEY, "1");
  } catch {
    /* 写入失败仅意味着刷新后需重新输 PIN，静默忽略 */
  }
}

/** 主动锁定（Log Out）时调用：使后续刷新重新回到登录门 */
export function clearGateUnlocked(): void {
  try {
    sessionStorage.removeItem(GATE_UNLOCKED_KEY);
  } catch {
    /* ignore */
  }
}
