//! 供应商品牌 SVG 安全清洗
//!
//! 只允许白名单元素与安全属性，禁止脚本、事件属性、外部引用与 data URI。
//! 清洗后的 SVG 由后端品牌注册表统一分发，前端不得直接渲染任意远程 SVG。

use sha2::{Digest, Sha256};

/// 清洗结果：安全 SVG 与其内容 hash（清洗后 SVG 的完整 sha256 hex，64 字符）
#[derive(Debug)]
pub struct SanitizedSvg {
    pub svg: String,
    pub hash: String,
}

/// SVG 输入大小上限：超过直接拒绝，防止超大文档进入解析器与数据库
pub const MAX_SVG_INPUT_BYTES: usize = 16 * 1024;

/// 允许保留的元素（小写）
const ALLOWED_ELEMENTS: &[&str] = &[
    "svg", "path", "g", "circle", "rect", "line", "polyline", "polygon",
];

/// 允许保留的属性（小写）；`stroke-width` 等带连字符属性名按原样比较
const ALLOWED_ATTRIBUTES: &[&str] = &[
    "viewbox",
    "fill",
    "stroke",
    "stroke-width",
    "stroke-linecap",
    "stroke-linejoin",
    "d",
    "cx",
    "cy",
    "r",
    "rx",
    "ry",
    "x",
    "y",
    "width",
    "height",
    "points",
    "fill-rule",
    "clip-rule",
    "opacity",
    "transform",
];

/// 清洗品牌 SVG：
/// - 输入超过 16KB 直接拒绝
/// - 仅保留白名单元素与安全属性
/// - 删除 `on*` 事件属性、`style`（动态 CSS）、`href`/`xlink:href`（外部引用）
/// - 删除值含 `javascript:` 或 `data:` 的属性
/// - 非白名单元素（script/foreignObject/style/link/image/use/...）连同内容整体移除
pub fn sanitize_svg(input: &str) -> Result<SanitizedSvg, String> {
    use quick_xml::events::Event;
    use quick_xml::{Reader, Writer};

    if input.len() > MAX_SVG_INPUT_BYTES {
        return Err(format!(
            "svg exceeds size limit ({} > {MAX_SVG_INPUT_BYTES} bytes)",
            input.len()
        ));
    }

    let mut reader = Reader::from_str(input);
    reader.config_mut().trim_text(true);
    let mut writer = Writer::new_with_indent(Vec::new(), b' ', 2);

    // 非白名单元素的嵌套深度（跳过其子树）
    let mut skip_depth = 0usize;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                if skip_depth > 0 {
                    skip_depth += 1;
                    continue;
                }
                if !is_allowed_name(e.name().as_ref()) {
                    skip_depth = 1;
                    continue;
                }
                let cleaned = clean_start(&e)?;
                writer
                    .write_event(Event::Start(cleaned))
                    .map_err(|e| format!("svg serialize failed: {e}"))?;
            }
            Ok(Event::Empty(e)) => {
                if skip_depth > 0 {
                    continue;
                }
                if !is_allowed_name(e.name().as_ref()) {
                    continue;
                }
                let cleaned = clean_start(&e)?;
                writer
                    .write_event(Event::Empty(cleaned))
                    .map_err(|e| format!("svg serialize failed: {e}"))?;
            }
            Ok(Event::End(e)) => {
                if skip_depth > 0 {
                    skip_depth -= 1;
                    continue;
                }
                if is_allowed_name(e.name().as_ref()) {
                    writer
                        .write_event(Event::End(e))
                        .map_err(|err| format!("svg serialize failed: {err}"))?;
                }
            }
            Ok(Event::Text(t)) => {
                if skip_depth == 0 {
                    // 仅保留纯空白文本（元素间换行/缩进），丢弃任何实体文本
                    if String::from_utf8_lossy(&*t).trim().is_empty() {
                        writer
                            .write_event(Event::Text(t))
                            .map_err(|err| format!("svg serialize failed: {err}"))?;
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("svg parse failed: {e}")),
            _ => {}
        }
    }

    let svg = String::from_utf8(writer.into_inner())
        .map_err(|e| format!("svg utf8 encode failed: {e}"))?;
    if svg.trim().is_empty() {
        return Err("svg produced no output".to_string());
    }
    let mut hasher = Sha256::new();
    hasher.update(svg.as_bytes());
    let hash = hex_encode(&hasher.finalize());

    Ok(SanitizedSvg { svg, hash })
}

fn is_allowed_name(name: &[u8]) -> bool {
    ALLOWED_ELEMENTS.iter().any(|allowed| allowed.as_bytes() == name)
}

fn clean_start(
    e: &quick_xml::events::BytesStart<'_>,
) -> Result<quick_xml::events::BytesStart<'static>, String> {
    // 元素名拷贝为 owned，返回 'static 事件，避免借用调用方的临时缓冲
    let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
    let mut cleaned = quick_xml::events::BytesStart::new(name);
    // 保留原始 self-closing 标记语义（BytesStart 不携带，Empty 由调用方决定）
    for attr in e.attributes().flatten() {
        let key_lower = String::from_utf8_lossy(attr.key.as_ref()).to_ascii_lowercase();
        let value_str = String::from_utf8_lossy(attr.value.as_ref());

        // 事件属性 / 动态样式 / 外部引用 / 危险协议 / 超长值一律移除
        if key_lower.starts_with("on") {
            continue;
        }
        if key_lower == "style" {
            continue;
        }
        if key_lower == "href" || key_lower == "xlink:href" {
            continue;
        }
        let lower_value = value_str.to_ascii_lowercase();
        if lower_value.contains("javascript:") || lower_value.contains("data:") {
            continue;
        }
        // 属性值长度上限：`d`（路径数据）放宽到 2048——真实品牌标识的官方路径
        // （simple-icons / lobe-icons）普遍在 600–2000 字符；其余属性维持 512。
        // 文档总量仍受 16KB 输入上限约束。
        let max_len = if key_lower == "d" { 2048 } else { 512 };
        if attr.value.len() > max_len {
            continue;
        }
        if !ALLOWED_ATTRIBUTES.iter().any(|a| *a == key_lower) {
            continue;
        }
        cleaned.push_attribute((attr.key.as_ref(), attr.value.as_ref()));
    }
    Ok(cleaned)
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_whitelist_elements_and_drops_unknown() {
        let svg = r#"<svg viewBox="0 0 24 24"><path d="M1 1L2 2"/><rect x="1" y="1" width="2" height="2"/><unknown-tag x="9"/></svg>"#;
        let out = sanitize_svg(svg).unwrap();
        assert!(out.svg.contains("<path"));
        assert!(out.svg.contains("<rect"));
        assert!(!out.svg.contains("unknown-tag"));
        // 完整 sha256 hex
        assert_eq!(out.hash.len(), 64);
    }

    #[test]
    fn rejects_oversized_input() {
        let big_path = format!(
            r#"<svg viewBox="0 0 24 24"><path d="M{}"/></svg>"#,
            "1 1L2 2".repeat(4 * 1024)
        );
        assert!(big_path.len() > MAX_SVG_INPUT_BYTES);
        let error = sanitize_svg(&big_path).unwrap_err();
        assert!(error.contains("size limit"), "unexpected error: {error}");
    }

    #[test]
    fn strips_scripts_and_event_attributes() {
        let svg = r#"<svg viewBox="0 0 24 24" onload="alert(1)"><script>alert(2)</script><path d="M1 1" onclick="evil()"/></svg>"#;
        let out = sanitize_svg(svg).unwrap();
        assert!(!out.svg.contains("script"));
        assert!(!out.svg.contains("onload"));
        assert!(!out.svg.contains("onclick"));
        assert!(out.svg.contains("<path"));
    }

    #[test]
    fn strips_href_style_and_dangerous_values() {
        let svg = r#"<svg viewBox="0 0 24 24" style="position:fixed"><path d="M1 1" href="javascript:alert(1)"/><circle cx="2" cy="2" r="1" stroke="data:image/svg+xml;base64,xx"/></svg>"#;
        let out = sanitize_svg(svg).unwrap();
        assert!(!out.svg.contains("style"));
        assert!(!out.svg.contains("href"));
        assert!(!out.svg.contains("javascript"));
        assert!(!out.svg.contains("data:"));
        assert!(out.svg.contains("<circle"));
    }

    #[test]
    fn strips_foreign_object_subtree_entirely() {
        let svg = r#"<svg viewBox="0 0 24 24"><foreignObject width="24" height="24"><div onclick="evil()">embedded html</div></foreignObject><path d="M1 1L2 2"/></svg>"#;
        let out = sanitize_svg(svg).unwrap();
        assert!(!out.svg.contains("foreignObject"));
        assert!(!out.svg.contains("div"));
        assert!(!out.svg.contains("evil"));
        assert!(!out.svg.contains("embedded html"));
        assert!(out.svg.contains("<path"));
    }

    #[test]
    fn strips_external_href_and_use_elements() {
        let svg = r#"<svg viewBox="0 0 24 24"><use href="https://evil.example/icon.svg#x"/><image xlink:href="https://evil.example/a.png"/><path d="M1 1L2 2"/></svg>"#;
        let out = sanitize_svg(svg).unwrap();
        assert!(!out.svg.contains("use"));
        assert!(!out.svg.contains("image"));
        assert!(!out.svg.contains("evil.example"));
        assert!(out.svg.contains("<path"));
    }

    #[test]
    fn path_data_limit_is_2048_and_other_attrs_512() {
        // d ≤ 2048 保留（真实品牌路径普遍 600–2000 字符）
        let long_d = format!("M0 0{}Z", "L1 1".repeat(500));
        assert!(long_d.len() > 512 && long_d.len() <= 2048);
        let out = sanitize_svg(&format!(r#"<svg viewBox="0 0 24 24"><path d="{long_d}"/></svg>"#))
            .unwrap();
        assert!(out.svg.contains(&long_d), "long path data must survive");

        // d > 2048 丢弃
        let too_long = format!("M0 0{}Z", "L1 1".repeat(600));
        assert!(too_long.len() > 2048);
        let out =
            sanitize_svg(&format!(r#"<svg viewBox="0 0 24 24"><path d="{too_long}"/></svg>"#))
                .unwrap();
        assert!(!out.svg.contains("d="), "oversized path data must be dropped");

        // 其余属性仍是 512 上限
        let long_points = format!("0 0 {}", "1 1 ".repeat(200));
        assert!(long_points.len() > 512);
        let out = sanitize_svg(&format!(
            r#"<svg viewBox="0 0 24 24"><polyline points="{long_points}"/></svg>"#
        ))
        .unwrap();
        assert!(!out.svg.contains("points="), "oversized non-d attr must be dropped");
    }

    #[test]
    fn builtin_brand_icons_survive_sanitization() {
        for (id, _, _, svg) in monolith_domain::provider::builtin_brands() {
            let out = sanitize_svg(svg)
                .unwrap_or_else(|e| panic!("builtin brand {id} failed sanitize: {e}"));
            assert!(out.svg.contains("<svg"), "brand {id} lost svg root");
            assert_eq!(out.hash.len(), 64);
            // 所有路径数据必须原样存活（防止长度上限静默丢弃 d 导致空图标）
            let mut rest = svg;
            while let Some(pos) = rest.find(" d=\"") {
                let tail = &rest[pos + 4..];
                let end = tail.find('"').expect("unterminated d attribute");
                let d_value = &tail[..end];
                assert!(
                    out.svg.contains(d_value),
                    "brand {id} lost path data after sanitize"
                );
                rest = &tail[end..];
            }
        }
    }
}