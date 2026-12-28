//! Provider / Model / Credential 领域模型

use crate::ids::*;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Provider 协议类型
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    Openai,
    Anthropic,
}

impl Protocol {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Openai => "openai",
            Self::Anthropic => "anthropic",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "openai" => Some(Self::Openai),
            "anthropic" => Some(Self::Anthropic),
            _ => None,
        }
    }
}

/// Provider 实体
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Provider {
    pub id: Uuid,
    pub name: String,
    pub protocol: Protocol,
    pub base_url: String,
    pub credential_id: Option<Uuid>,
    /// 受控品牌注册表引用（provider_brands.id）。
    ///
    /// 品牌只用于展示（SVG/显示名），不决定请求格式；请求格式始终由
    /// `protocol` 决定。内置品牌由后端随版本维护，用户品牌经 SVG 安全清洗后入库。
    #[serde(default)]
    pub brand_id: Option<String>,
    pub default_headers_json: Option<String>,
    pub timeout_ms: u32,
    pub max_retries: u32,
    pub max_parallelism: u32,
    /// Provider-level request rate budget shared by all models.
    #[serde(default = "default_requests_per_second")]
    pub requests_per_second: f64,
    pub enabled: bool,
    #[serde(flatten)]
    pub timestamps: Timestamps,
}

/// 供应商品牌注册表条目 — 仅用于展示（SVG/显示名），不决定请求协议。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderBrand {
    pub id: String,
    pub display_name: String,
    pub default_protocol: Protocol,
    pub icon_svg: String,
    pub icon_hash: String,
    pub builtin: bool,
    pub enabled: bool,
    #[serde(flatten)]
    pub timestamps: Timestamps,
}

// ── 内置品牌 SVG（真实品牌标识，单色 currentColor）──────────
//
// 路径数据来源（均为开源图标库的官方品牌路径，viewBox 0 0 24 24）：
// - simple-icons（CC0-1.0）：anthropic、googlegemini、qwen、moonshotai、
//   minimax、mistralai、meta
// - lobe-icons（MIT, LobeHub）：openai、deepseek、kimi、zhipu、xai、
//   groq、openrouter
// 全部继承 currentColor，深浅主题均可读；入库前经 monolith-security 的
// sanitize_svg 清洗（元素/属性白名单，path d ≤ 2048 字节）并计算 hash。
// ollama/generic 无合适的紧凑官方单色路径，维持几何示意图形。

/// OpenAI — 六瓣旋结标（lobe-icons）
const SVG_OPENAI: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor" fill-rule="evenodd"><path d="M9.205 8.658v-2.26c0-.19.072-.333.238-.428l4.543-2.616c.619-.357 1.356-.523 2.117-.523 2.854 0 4.662 2.212 4.662 4.566 0 .167 0 .357-.024.547l-4.71-2.759a.797.797 0 00-.856 0l-5.97 3.473zm10.609 8.8V12.06c0-.333-.143-.57-.429-.737l-5.97-3.473 1.95-1.118a.433.433 0 01.476 0l4.543 2.617c1.309.76 2.189 2.378 2.189 3.948 0 1.808-1.07 3.473-2.76 4.163zM7.802 12.703l-1.95-1.142c-.167-.095-.239-.238-.239-.428V5.899c0-2.545 1.95-4.472 4.591-4.472 1 0 1.927.333 2.712.928L8.23 5.067c-.285.166-.428.404-.428.737v6.898zM12 15.128l-2.795-1.57v-3.33L12 8.658l2.795 1.57v3.33L12 15.128zm1.796 7.23c-1 0-1.927-.332-2.712-.927l4.686-2.712c.285-.166.428-.404.428-.737v-6.898l1.974 1.142c.167.095.238.238.238.428v5.233c0 2.545-1.974 4.472-4.614 4.472zm-5.637-5.303l-4.544-2.617c-1.308-.761-2.188-2.378-2.188-3.948A4.482 4.482 0 014.21 6.327v5.423c0 .333.143.571.428.738l5.947 3.449-1.95 1.118a.432.432 0 01-.476 0zm-.262 3.9c-2.688 0-4.662-2.021-4.662-4.519 0-.19.024-.38.047-.57l4.686 2.71c.286.167.571.167.856 0l5.97-3.448v2.26c0 .19-.07.333-.237.428l-4.543 2.616c-.619.357-1.356.523-2.117.523zm5.899 2.83a5.947 5.947 0 005.827-4.756C22.287 18.339 24 15.84 24 13.296c0-1.665-.713-3.282-1.998-4.448.119-.5.19-.999.19-1.498 0-3.401-2.759-5.947-5.946-5.947-.642 0-1.26.095-1.88.31A5.962 5.962 0 0010.205 0a5.947 5.947 0 00-5.827 4.757C1.713 5.447 0 7.945 0 10.49c0 1.666.713 3.283 1.998 4.448-.119.5-.19 1-.19 1.499 0 3.401 2.759 5.946 5.946 5.946.642 0 1.26-.095 1.88-.309a5.96 5.96 0 004.162 1.713z"/></svg>"#;

/// Anthropic — "A" 双斜柱标（simple-icons）
const SVG_ANTHROPIC: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor"><path d="M17.3041 3.541h-3.6718l6.696 16.918H24Zm-10.6082 0L0 20.459h3.7442l1.3693-3.5527h7.0052l1.3693 3.5528h3.7442L10.5363 3.5409Zm-.3712 10.2232 2.2914-5.9456 2.2914 5.9456Z"/></svg>"#;

/// DeepSeek — 鲸鱼标（lobe-icons）
const SVG_DEEPSEEK: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor" fill-rule="evenodd"><path d="M23.748 4.482c-.254-.124-.364.113-.512.234-.051.039-.094.09-.137.136-.372.397-.806.657-1.373.626-.829-.046-1.537.214-2.163.848-.133-.782-.575-1.248-1.247-1.548-.352-.156-.708-.311-.955-.65-.172-.241-.219-.51-.305-.774-.055-.16-.11-.323-.293-.35-.2-.031-.278.136-.356.276-.313.572-.434 1.202-.422 1.84.027 1.436.633 2.58 1.838 3.393.137.093.172.187.129.323-.082.28-.18.552-.266.833-.055.179-.137.217-.329.14a5.526 5.526 0 01-1.736-1.18c-.857-.828-1.631-1.742-2.597-2.458a11.365 11.365 0 00-.689-.471c-.985-.957.13-1.743.388-1.836.27-.098.093-.432-.779-.428-.872.004-1.67.295-2.687.684a3.055 3.055 0 01-.465.137 9.597 9.597 0 00-2.883-.102c-1.885.21-3.39 1.102-4.497 2.623C.082 8.606-.231 10.684.152 12.85c.403 2.284 1.569 4.175 3.36 5.653 1.858 1.533 3.997 2.284 6.438 2.14 1.482-.085 3.133-.284 4.994-1.86.47.234.962.327 1.78.397.63.059 1.236-.03 1.705-.128.735-.156.684-.837.419-.961-2.155-1.004-1.682-.595-2.113-.926 1.096-1.296 2.746-2.642 3.392-7.003.05-.347.007-.565 0-.845-.004-.17.035-.237.23-.256a4.173 4.173 0 001.545-.475c1.396-.763 1.96-2.015 2.093-3.517.02-.23-.004-.467-.247-.588zM11.581 18c-2.089-1.642-3.102-2.183-3.52-2.16-.392.024-.321.471-.235.763.09.288.207.486.371.739.114.167.192.416-.113.603-.673.416-1.842-.14-1.897-.167-1.361-.802-2.5-1.86-3.301-3.307-.774-1.393-1.224-2.887-1.298-4.482-.02-.386.093-.522.477-.592a4.696 4.696 0 011.529-.039c2.132.312 3.946 1.265 5.468 2.774.868.86 1.525 1.887 2.202 2.891.72 1.066 1.494 2.082 2.48 2.914.348.292.625.514.891.677-.802.09-2.14.11-3.054-.614zm1-6.44a.306.306 0 01.415-.287.302.302 0 01.2.288.306.306 0 01-.31.307.303.303 0 01-.304-.308zm3.11 1.596c-.2.081-.399.151-.59.16a1.245 1.245 0 01-.798-.254c-.274-.23-.47-.358-.552-.758a1.73 1.73 0 01.016-.588c.07-.327-.008-.537-.239-.727-.187-.156-.426-.199-.688-.199a.559.559 0 01-.254-.078c-.11-.054-.2-.19-.114-.358.028-.054.16-.186.192-.21.356-.202.767-.136 1.146.016.352.144.618.408 1.001.782.391.451.462.576.685.914.176.265.336.537.445.848.067.195-.019.354-.25.452z"/></svg>"#;

/// Qwen — 千问六边形标（simple-icons）
const SVG_QWEN: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor"><path d="M23.919 14.545 20.817 9.17l1.47-2.544a.56.56 0 0 0 0-.566l-1.633-2.83a.57.57 0 0 0-.49-.283h-6.207L12.487.402a.57.57 0 0 0-.49-.284H8.732a.56.56 0 0 0-.49.284L5.139 5.775h-2.94a.56.56 0 0 0-.49.284L.077 8.887a.56.56 0 0 0 0 .567L3.18 14.83l-1.47 2.545a.56.56 0 0 0 0 .566l1.634 2.83a.57.57 0 0 0 .49.283h6.205l1.47 2.545a.57.57 0 0 0 .49.284h3.266a.57.57 0 0 0 .49-.284l3.104-5.375h2.94a.57.57 0 0 0 .49-.283l1.634-2.828a.55.55 0 0 0-.004-.568M8.733.686l1.634 2.828-1.634 2.828H21.8L20.164 9.17H7.425L5.63 6.06Zm1.306 19.801-6.205-.002 1.634-2.83h3.265L2.201 6.344h3.267q3.182 5.517 6.367 11.032zm10.124-5.66L18.53 12l-6.532 11.315-1.634-2.83c2.129-3.673 4.25-7.351 6.373-11.028h3.592l3.102 5.374z"/></svg>"#;

/// Zhipu AI — 智谱点阵球标（lobe-icons；原始路径 >2048，经绝对化重排为 3 段 path，逐像素校验与原图一致）
const SVG_ZHIPU: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor" fill-rule="evenodd"><path d="M11.991 23.503A.24.24 0 00 11.747 23.751.24.24 0 00 11.991 24 .24.24 0 00 12.236 23.751.24.24 0 00 12.016 23.504L11.991 23.503ZM9.671 5.365A1.697 1.697 0 01 10.77 7.497L10.699 7.669 10.683 7.709 10.665 7.763C10.595 7.923 10.561 8.083 10.561 8.261 10.526 8.971 11.031 9.54 11.747 9.575L12.113 9.575C13.422 9.628 14.451 10.748 14.399 12.098 14.347 13.43 13.247 14.478 11.921 14.425L11.747 14.425C11.032 14.443 10.473 15.065 10.508 15.793 10.508 15.917 10.526 16.023 10.561 16.13 10.77 16.503 11.101 16.788 11.521 16.93 12.271 17.16 13.038 16.805 13.421 16.148L13.439 16.113C13.841 15.473 14.609 15.153 15.359 15.402 16.213 15.686 16.737 16.628 16.458 17.569A1.661 1.661 0 01 14.381 18.671 1.711 1.711 0 01 13.474 17.96L13.457 17.925C13.257 17.602 12.994 17.345 12.606 17.214L12.55 17.196A1.646 1.646 0 00 10.596 17.942 1.66 1.66 0 01 9.531 18.706 1.677 1.677 0 01 7.542 17.427C7.333 16.521 7.874 15.597 8.799 15.384A1.51 1.51 0 01 9.095 15.349L9.113 15.349C9.793 15.278 10.264 14.727 10.229 14.016A1.307 1.307 0 00 10.002 13.323 2.515 2.515 0 01 9.636 11.92 2.39 2.39 0 01 10.002 10.712C10.142 10.517 10.212 10.268 10.229 10.019 10.247 9.309 9.723 8.758 9.043 8.687L8.973 8.669A1.43 1.43 0 01 8.674 8.599L8.624 8.58A1.7 1.7 0 01 7.577 6.466 1.68 1.68 0 01 9.671 5.365ZM4.096 15.475C4.356 15.211 4.735 15.108 5.09 15.205 5.445 15.301 5.723 15.584 5.818 15.945 5.913 16.307 5.811 16.693 5.551 16.958 5.149 17.368 4.498 17.368 4.096 16.958A1.062 1.062 0 01 4.096 15.476ZM18.941 15.181C19.3 15.091 19.679 15.205 19.933 15.478 20.187 15.752 20.277 16.143 20.17 16.503 20.063 16.863 19.774 17.137 19.414 17.221 18.863 17.349 18.314 17.001 18.184 16.44A1.05 1.05 0 01 18.941 15.18ZM18.877 10.791C19.191 11.111 19.367 11.544 19.367 11.997 19.367 12.449 19.191 12.883 18.877 13.203 18.562 13.523 18.137 13.703 17.692 13.703 17.248 13.703 16.822 13.523 16.508 13.203A1.727 1.727 0 01 16.508 10.791 1.654 1.654 0 01 18.877 10.791Z"/><path d="M7.634 10.954C7.998 11.438 8.081 12.082 7.852 12.645A1.665 1.665 0 01 5.664 13.568C4.809 13.208 4.404 12.21 4.757 11.34A1.68 1.68 0 01 6.087 10.302C6.68 10.222 7.27 10.471 7.634 10.954ZM19.179 6.733C19.547 6.733 19.887 6.933 20.071 7.257 20.255 7.581 20.255 7.981 20.071 8.305A1.026 1.026 0 01 19.179 8.829C18.611 8.829 18.149 8.359 18.149 7.781 18.149 7.202 18.611 6.733 19.179 6.733ZM4.821 6.733C5.189 6.733 5.528 6.933 5.712 7.257 5.896 7.581 5.896 7.981 5.712 8.305A1.026 1.026 0 01 4.821 8.829C4.252 8.829 3.791 8.359 3.791 7.781 3.791 7.202 4.252 6.733 4.821 6.733ZM14.852 5.258C15.777 5.258 16.527 6.022 16.527 6.964 16.527 7.906 15.777 8.669 14.852 8.669 13.927 8.669 13.178 7.906 13.178 6.964 13.178 6.022 13.928 5.258 14.852 5.258ZM12.226 4.574C12.588 4.492 12.879 4.218 12.987 3.856A1.062 1.062 0 00 12.749 2.828 1.017 1.017 0 00 11.753 2.534C11.206 2.674 10.872 3.234 11.001 3.791 11.131 4.349 11.676 4.698 12.226 4.574ZM12.226 21.45C12.585 21.363 12.87 21.09 12.976 20.73A1.062 1.062 0 00 12.739 19.711 1.018 1.018 0 00 11.754 19.41 1.037 1.037 0 00 10.992 20.127C10.884 20.488 10.975 20.881 11.231 21.155 11.476 21.418 11.837 21.532 12.184 21.46L12.227 21.45ZM17.19 3.5A.631.631 0 00 17.818 2.86C17.818 2.505 17.539 2.22 17.19 2.22A.631.631 0 00 16.562 2.86C16.562 3.215 16.842 3.5 17.19 3.5ZM6.81 3.5A.631.631 0 00 7.438 2.86C7.438 2.505 7.158 2.22 6.81 2.22A.631.631 0 00 6.182 2.86C6.182 3.215 6.461 3.5 6.81 3.5ZM1.628 11.352A.631.631 0 00 1 11.992C1 12.346 1.28 12.631 1.628 12.631A.63.63 0 00 2.255 12.025L2.256 11.991A.62.62 0 00 1.628 11.351ZM6.81 20.482A.631.631 0 00 6.182 21.122C6.182 21.477 6.461 21.762 6.81 21.762A.631.631 0 00 7.438 21.122C7.438 20.767 7.158 20.482 6.81 20.482ZM17.19 20.5A.631.631 0 00 16.562 21.14C16.562 21.495 16.842 21.78 17.19 21.78A.631.631 0 00 17.818 21.14C17.818 20.785 17.539 20.5 17.19 20.5ZM22.372 11.352A.631.631 0 00 21.744 11.992C21.744 12.346 22.023 12.631 22.372 12.631A.631.631 0 00 23 11.991C23 11.636 22.72 11.351 22.372 11.351Z"/><path d="M21.988 6.36A.24.24 0 00 22.232 6.111.24.24 0 00 21.988 5.862.24.24 0 00 21.744 6.111C21.744 6.253 21.866 6.36 21.988 6.36ZM11.991.497A.24.24 0 00 12.236.249.24.24 0 00 11.99 0 .24.24 0 00 11.746.249C11.746.382 11.854.485 11.969.496L11.99.497ZM2.011 6.36A.24.24 0 00 2.256 6.111.24.24 0 00 2.012 5.862.24.24 0 00 1.768 6.111.24.24 0 00 2.012 6.36ZM2.011 17.623A.24.24 0 00 1.768 17.871.24.24 0 00 2.012 18.12.24.24 0 00 2.256 17.871.252.252 0 00 2.012 17.623ZM22.006 17.605A.24.24 0 00 21.761 17.853.24.24 0 00 22.006 18.103.24.24 0 00 22.25 17.853.252.252 0 00 22.006 17.605Z"/></svg>"#;

/// Moonshot AI — 月面斜纹球标（simple-icons moonshotai）
const SVG_MOONSHOT: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor"><path d="m1.053 16.91 9.538 2.55a21 20.981 0 0 0 .06 2.031l5.956 1.592a12 11.99 0 0 1-15.554-6.172m-1.02-5.79 11.352 3.035a21 20.981 0 0 0-.469 2.01l10.817 2.89a12 11.99 0 0 1-1.845 2.004L.658 15.918a12 11.99 0 0 1-.625-4.796m1.593-5.146L13.573 9.17a21 20.981 0 0 0-1.01 1.874l11.297 3.02a21 20.981 0 0 1-.67 2.362l-11.55-3.087L.125 10.26a12 11.99 0 0 1 1.499-4.285ZM6.067 1.58l11.285 3.016a21 20.981 0 0 0-1.688 1.719l7.824 2.091a21 20.981 0 0 1 .513 2.664L2.107 5.218a12 11.99 0 0 1 3.96-3.638M21.68 4.866 7.222 1.003A12 11.99 0 0 1 21.68 4.866"/></svg>"#;

/// Kimi — "K" 字标（lobe-icons）
const SVG_KIMI: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor" fill-rule="evenodd"><path d="M21.846 0a1.923 1.923 0 110 3.846H20.15a.226.226 0 01-.227-.226V1.923C19.923.861 20.784 0 21.846 0z"/><path d="M11.065 11.199l7.257-7.2c.137-.136.06-.41-.116-.41H14.3a.164.164 0 00-.117.051l-7.82 7.756c-.122.12-.302.013-.302-.179V3.82c0-.127-.083-.23-.185-.23H3.186c-.103 0-.186.103-.186.23V19.77c0 .128.083.23.186.23h2.69c.103 0 .186-.102.186-.23v-3.25c0-.069.025-.135.069-.178l2.424-2.406a.158.158 0 01.205-.023l6.484 4.772a7.677 7.677 0 003.453 1.283c.108.012.2-.095.2-.23v-3.06c0-.117-.07-.212-.164-.227a5.028 5.028 0 01-2.027-.807l-5.613-4.064c-.117-.078-.132-.279-.028-.381z"/></svg>"#;

/// MiniMax — 声波字标（simple-icons）
const SVG_MINIMAX: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor"><path d="M11.43 3.92a.86.86 0 1 0-1.718 0v14.236a1.999 1.999 0 0 1-3.997 0V9.022a.86.86 0 1 0-1.718 0v3.87a1.999 1.999 0 0 1-3.997 0V11.49a.57.57 0 0 1 1.139 0v1.404a.86.86 0 0 0 1.719 0V9.022a1.999 1.999 0 0 1 3.997 0v9.134a.86.86 0 0 0 1.719 0V3.92a1.998 1.998 0 1 1 3.996 0v11.788a.57.57 0 1 1-1.139 0zm10.572 3.105a2 2 0 0 0-1.999 1.997v7.63a.86.86 0 0 1-1.718 0V3.923a1.999 1.999 0 0 0-3.997 0v16.16a.86.86 0 0 1-1.719 0V18.08a.57.57 0 1 0-1.138 0v2a1.998 1.998 0 0 0 3.996 0V3.92a.86.86 0 0 1 1.719 0v12.73a1.999 1.999 0 0 0 3.996 0V9.023a.86.86 0 1 1 1.72 0v6.686a.57.57 0 0 0 1.138 0V9.022a2 2 0 0 0-1.998-1.997"/></svg>"#;

/// Meta — 无限环标（simple-icons）
const SVG_META: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor"><path d="M6.915 4.03c-1.968 0-3.683 1.28-4.871 3.113C.704 9.208 0 11.883 0 14.449c0 .706.07 1.369.21 1.973a6.624 6.624 0 0 0 .265.86 5.297 5.297 0 0 0 .371.761c.696 1.159 1.818 1.927 3.593 1.927 1.497 0 2.633-.671 3.965-2.444.76-1.012 1.144-1.626 2.663-4.32l.756-1.339.186-.325c.061.1.121.196.183.3l2.152 3.595c.724 1.21 1.665 2.556 2.47 3.314 1.046.987 1.992 1.22 3.06 1.22 1.075 0 1.876-.355 2.455-.843a3.743 3.743 0 0 0 .81-.973c.542-.939.861-2.127.861-3.745 0-2.72-.681-5.357-2.084-7.45-1.282-1.912-2.957-2.93-4.716-2.93-1.047 0-2.088.467-3.053 1.308-.652.57-1.257 1.29-1.82 2.05-.69-.875-1.335-1.547-1.958-2.056-1.182-.966-2.315-1.303-3.454-1.303zm10.16 2.053c1.147 0 2.188.758 2.992 1.999 1.132 1.748 1.647 4.195 1.647 6.4 0 1.548-.368 2.9-1.839 2.9-.58 0-1.027-.23-1.664-1.004-.496-.601-1.343-1.878-2.832-4.358l-.617-1.028a44.908 44.908 0 0 0-1.255-1.98c.07-.109.141-.224.211-.327 1.12-1.667 2.118-2.602 3.358-2.602zm-10.201.553c1.265 0 2.058.791 2.675 1.446.307.327.737.871 1.234 1.579l-1.02 1.566c-.757 1.163-1.882 3.017-2.837 4.338-1.191 1.649-1.81 1.817-2.486 1.817-.524 0-1.038-.237-1.383-.794-.263-.426-.464-1.13-.464-2.046 0-2.221.63-4.535 1.66-6.088.454-.687.964-1.226 1.533-1.533a2.264 2.264 0 0 1 1.088-.285z"/></svg>"#;

/// Mistral — 像素 "M" 字标（simple-icons mistralai）
const SVG_MISTRAL: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor"><path d="M17.143 3.429v3.428h-3.429v3.429h-3.428V6.857H6.857V3.43H3.43v13.714H0v3.428h10.286v-3.428H6.857v-3.429h3.429v3.429h3.429v-3.429h3.428v3.429h-3.428v3.428H24v-3.428h-3.43V3.429z"/></svg>"#;

/// xAI — 斜切 X 字标（lobe-icons）
const SVG_XAI: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor" fill-rule="evenodd"><path d="M6.469 8.776L16.512 23h-4.464L2.005 8.776H6.47zm-.004 7.9l2.233 3.164L6.467 23H2l4.465-6.324zM22 2.582V23h-3.659V7.764L22 2.582zM22 1l-9.952 14.095-2.233-3.163L17.533 1H22z"/></svg>"#;

/// Google — Gemini 四芒星标（simple-icons googlegemini）
const SVG_GOOGLE: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor"><path d="M11.04 19.32Q12 21.51 12 24q0-2.49.93-4.68.96-2.19 2.58-3.81t3.81-2.55Q21.51 12 24 12q-2.49 0-4.68-.93a12.3 12.3 0 0 1-3.81-2.58 12.3 12.3 0 0 1-2.58-3.81Q12 2.49 12 0q0 2.49-.96 4.68-.93 2.19-2.55 3.81a12.3 12.3 0 0 1-3.81 2.58Q2.49 12 0 12q2.49 0 4.68.96 2.19.93 3.81 2.55t2.55 3.81"/></svg>"#;

/// Groq — "G" 字标（lobe-icons）
const SVG_GROQ: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor" fill-rule="evenodd"><path d="M12.036 2c-3.853-.035-7 3-7.036 6.781-.035 3.782 3.055 6.872 6.908 6.907h2.42v-2.566h-2.292c-2.407.028-4.38-1.866-4.408-4.23-.029-2.362 1.901-4.298 4.308-4.326h.1c2.407 0 4.358 1.915 4.365 4.278v6.305c0 2.342-1.944 4.25-4.323 4.279a4.375 4.375 0 01-3.033-1.252l-1.851 1.818A7 7 0 0012.029 22h.092c3.803-.056 6.858-3.083 6.879-6.816v-6.5C18.907 4.963 15.817 2 12.036 2z"/></svg>"#;

/// OpenRouter — 双环路由标（lobe-icons）
const SVG_OPENROUTER: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor" fill-rule="evenodd"><path d="M18.654 3.87a5.087 5.087 0 110 10.174L23.7 19.09c.64.641.187 1.737-.72 1.737H8.48a8.479 8.479 0 010-16.958h10.175zM8.479 7.26a5.087 5.087 0 100 10.176 5.087 5.087 0 000-10.175z"/></svg>"#;

/// Ollama — 波浪 + 圆点
const SVG_OLLAMA: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="2 13 7 8 12 13 17 8 22 13"/><circle cx="12" cy="17.5" r="1.6"/></svg>"#;

/// Generic — 通用模型图标（圆角矩形 + 三点）
const SVG_GENERIC: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="4" y="6" width="16" height="12" rx="3"/><circle cx="9" cy="12" r="0.9"/><circle cx="12" cy="12" r="0.9"/><circle cx="15" cy="12" r="0.9"/></svg>"#;

/// 内置品牌定义：由后端随应用版本维护，启动时经清洗后写入注册表。
///
/// 返回 `(id, display_name, default_protocol, icon_svg)`。
pub fn builtin_brands() -> Vec<(&'static str, &'static str, Protocol, &'static str)> {
    vec![
        ("openai", "OpenAI", Protocol::Openai, SVG_OPENAI),
        ("anthropic", "Anthropic", Protocol::Anthropic, SVG_ANTHROPIC),
        ("google", "Google", Protocol::Openai, SVG_GOOGLE),
        ("deepseek", "DeepSeek", Protocol::Openai, SVG_DEEPSEEK),
        ("qwen", "Qwen", Protocol::Openai, SVG_QWEN),
        ("kimi", "Kimi", Protocol::Openai, SVG_KIMI),
        ("minimax", "MiniMax", Protocol::Openai, SVG_MINIMAX),
        ("zhipu", "Zhipu AI", Protocol::Openai, SVG_ZHIPU),
        ("mistral", "Mistral", Protocol::Openai, SVG_MISTRAL),
        ("meta", "Meta", Protocol::Openai, SVG_META),
        ("moonshot", "Moonshot", Protocol::Openai, SVG_MOONSHOT),
        ("groq", "Groq", Protocol::Openai, SVG_GROQ),
        ("openrouter", "OpenRouter", Protocol::Openai, SVG_OPENROUTER),
        ("xai", "xAI", Protocol::Openai, SVG_XAI),
        ("ollama", "Ollama", Protocol::Openai, SVG_OLLAMA),
        ("generic", "Generic", Protocol::Openai, SVG_GENERIC),
    ]
}

// ── 确定性品牌匹配（§7.2 / §10：只做词边界与官方域名级精确匹配，不模糊猜测）──

/// 品牌自动关联规则：`(brand_id, 名称词别名, 官方域名)`。
///
/// - 词别名只收品牌/产品专名（词边界完整匹配，如 `deepseek`、`claude`），
///   不收 `deep`、`seek`、`gpt` 这类有歧义的碎片；
/// - 域名只收该品牌官方 API/主站域（按 host 全等或 `.{domain}` 后缀匹配）；
/// - `generic` 不参与自动匹配：匹配不到就留空，由前端回退通用图标。
fn brand_match_rules() -> &'static [(&'static str, &'static [&'static str], &'static [&'static str])]
{
    &[
        ("openai", &["openai", "chatgpt"], &["openai.com", "chatgpt.com", "openai.azure.com"]),
        ("anthropic", &["anthropic", "claude"], &["anthropic.com", "claude.ai"]),
        ("google", &["google", "gemini"], &["googleapis.com", "google.com"]),
        ("deepseek", &["deepseek"], &["deepseek.com"]),
        ("qwen", &["qwen"], &["qwen.ai"]),
        ("kimi", &["kimi"], &["kimi.com"]),
        ("moonshot", &["moonshot"], &["moonshot.cn", "moonshot.ai"]),
        ("minimax", &["minimax"], &["minimax.chat", "minimaxi.com", "minimax.io"]),
        ("zhipu", &["zhipu", "chatglm", "bigmodel"], &["bigmodel.cn", "zhipuai.cn", "z.ai"]),
        ("mistral", &["mistral"], &["mistral.ai"]),
        ("meta", &["meta"], &["meta.com", "llama.com"]),
        ("groq", &["groq"], &["groq.com"]),
        ("openrouter", &["openrouter"], &["openrouter.ai"]),
        ("xai", &["xai", "grok"], &["x.ai"]),
        ("ollama", &["ollama"], &["ollama.com"]),
    ]
}

/// 按非字母数字边界分词并小写化："DeepSeek-V4 Flash" → ["deepseek","v4","flash"]。
fn tokenize(value: &str) -> Vec<String> {
    value
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(|token| token.to_ascii_lowercase())
        .collect()
}

/// 从 Base URL 提取小写 host（无 scheme 也可；去端口/路径）。
fn host_of(base_url: &str) -> Option<String> {
    let rest = match base_url.find("://") {
        Some(index) => &base_url[index + 3..],
        None => base_url,
    };
    let authority = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .trim();
    if authority.is_empty() {
        return None;
    }
    // 去掉端口（"host:8080" → "host"）；纯数字段才视为端口，避免误伤。
    let host = match authority.rsplit_once(':') {
        Some((head, tail)) if !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) => head,
        _ => authority,
    };
    Some(host.to_ascii_lowercase())
}

/// host 与官方域匹配：全等或以 `.{domain}` 结尾（`notdeepseek.com` 不算）。
fn host_matches(host: &str, domain: &str) -> bool {
    host == domain || host.ends_with(&format!(".{domain}"))
}

/// 词元命中判定：全等，或「品牌词 + 纯数字版本尾缀」（如 `qwen3`、`claude3`）。
/// 字母尾缀（`deepseeker`）视为不同词，拒绝匹配。
fn token_matches_word(token: &str, word: &str) -> bool {
    token == word
        || (token.starts_with(word)
            && token[word.len()..].bytes().all(|b| b.is_ascii_digit()))
}

/// 收集一组词元命中的品牌集合（去重，保持规则表顺序）。
fn brands_hit_by_tokens(tokens: &[String]) -> Vec<&'static str> {
    let mut hits = Vec::new();
    for (brand, words, _) in brand_match_rules() {
        if words
            .iter()
            .any(|word| tokens.iter().any(|token| token_matches_word(token, word)))
            && !hits.contains(brand)
        {
            hits.push(*brand);
        }
    }
    hits
}

/// 确定性品牌自动关联（§7.2：不根据名称随意猜测品牌；§10：无法识别留空）。
///
/// 按信号优先级分层评估，取第一个**无歧义**（恰好命中一个品牌）的层：
/// 1. Provider 名称词元（用户命名最能反映意图，如 `deepseek-v4-flash`）；
/// 2. Base URL 官方域名（如 `api.deepseek.com`）；
/// 3. 附加标识词元（存量回填时传入该 Provider 下的 model_key 列表）。
///
/// 词边界完整匹配 + 官方域名后缀匹配，杜绝 `seek`/`deep`/`deepseeker` 之类
/// 的碎片或粘连误配；某层命中多个品牌视为歧义，交给下一层消歧；全部
/// 无果返回 `None`（保持留空，前端回退通用图标）。
pub fn deterministic_brand_match(
    name: &str,
    base_url: &str,
    extra_texts: &[&str],
) -> Option<&'static str> {
    let name_hits = brands_hit_by_tokens(&tokenize(name));
    if let [only] = name_hits.as_slice() {
        return Some(only);
    }

    if let Some(host) = host_of(base_url) {
        let mut domain_hits = Vec::new();
        for (brand, _, domains) in brand_match_rules() {
            if domains.iter().any(|domain| host_matches(&host, domain))
                && !domain_hits.contains(brand)
            {
                domain_hits.push(*brand);
            }
        }
        if let [only] = domain_hits.as_slice() {
            return Some(only);
        }
    }

    let extra_tokens: Vec<String> = extra_texts.iter().flat_map(|text| tokenize(text)).collect();
    let extra_hits = brands_hit_by_tokens(&extra_tokens);
    if let [only] = extra_hits.as_slice() {
        return Some(only);
    }

    None
}

/// Credential 引用（密钥本体不落库，只存 Keychain 引用和掩码）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderCredential {
    pub id: Uuid,
    pub label: String,
    pub keychain_service: String,
    pub keychain_account: String,
    pub secret_last4: String,
    #[serde(flatten)]
    pub timestamps: Timestamps,
}

/// Endpoint 模式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EndpointMode {
    Responses,
    ChatCompletions,
    Messages,
    Custom,
}

impl EndpointMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Responses => "responses",
            Self::ChatCompletions => "chat_completions",
            Self::Messages => "messages",
            Self::Custom => "custom",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "responses" => Some(Self::Responses),
            "chat_completions" => Some(Self::ChatCompletions),
            "messages" => Some(Self::Messages),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }
}

/// Model 实体
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Model {
    pub id: Uuid,
    pub provider_id: Uuid,
    pub model_key: String,
    pub display_name: String,
    pub endpoint_mode: EndpointMode,
    pub endpoint_path: Option<String>,
    pub context_window_tokens: Option<u32>,
    pub max_output_tokens: Option<u32>,
    pub reasoning_effort: Option<String>,
    pub request_overrides_json: Option<String>,
    /// Model 级自定义 Headers（JSON object 序列化）。
    /// 与 Provider 级 headers 相同的白名单与敏感头过滤；合并顺序：
    /// 协议强制头 > 认证头 > Model 级头 > Provider 级头 > HTTP 客户端默认头。
    #[serde(default)]
    pub request_headers_json: Option<String>,
    /// 备注（模型卡片 hover 展示；对齐 cursor-byok 的 tooltipData）。
    #[serde(default)]
    pub notes: Option<String>,
    pub max_parallelism: u32,
    /// Model-level request rate budget.
    #[serde(default = "default_requests_per_second")]
    pub requests_per_second: f64,
    pub enabled: bool,
    #[serde(flatten)]
    pub timestamps: Timestamps,
}

fn default_requests_per_second() -> f64 {
    10.0
}

/// 模型能力类型
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    TextGenerate,
    VisionInput,
    VisionDescribe,
    VisionOcr,
    VisionDetect,
    VisionLayout,
    AudioInput,
    AudioAsr,
    AudioEvent,
    VideoTimeline,
    ToolCall,
    JsonSchema,
    ReasoningEffort,
    PromptCache,
    Streaming,
    Embedding,
}

/// Explicit model capability probes. A probe is deliberately separate from
/// a user declaration so a failed or unsupported sample cannot overwrite a
/// previously valid capability record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelProbeProfile {
    Text,
    Streaming,
    ToolCall,
    JsonSchema,
    Vision,
    Audio,
}

impl ModelProbeProfile {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Streaming => "streaming",
            Self::ToolCall => "tool_call",
            Self::JsonSchema => "json_schema",
            Self::Vision => "vision",
            Self::Audio => "audio",
        }
    }

    pub fn from_str(value: &str) -> Option<Self> {
        match value {
            "text" => Some(Self::Text),
            "streaming" => Some(Self::Streaming),
            "tool_call" => Some(Self::ToolCall),
            "json_schema" => Some(Self::JsonSchema),
            "vision" => Some(Self::Vision),
            "audio" => Some(Self::Audio),
            _ => None,
        }
    }

    pub fn capability(self) -> Capability {
        match self {
            Self::Text => Capability::TextGenerate,
            Self::Streaming => Capability::Streaming,
            Self::ToolCall => Capability::ToolCall,
            Self::JsonSchema => Capability::JsonSchema,
            Self::Vision => Capability::VisionInput,
            Self::Audio => Capability::AudioInput,
        }
    }

    pub fn requires_media(self) -> bool {
        matches!(self, Self::Vision | Self::Audio)
    }

    pub const fn all() -> [Self; 6] {
        [
            Self::Text,
            Self::Streaming,
            Self::ToolCall,
            Self::JsonSchema,
            Self::Vision,
            Self::Audio,
        ]
    }
}

impl Capability {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::TextGenerate => "text.generate",
            Self::VisionInput => "vision.input",
            Self::VisionDescribe => "vision.describe",
            Self::VisionOcr => "vision.ocr",
            Self::VisionDetect => "vision.detect",
            Self::VisionLayout => "vision.layout",
            Self::AudioInput => "audio.input",
            Self::AudioAsr => "audio.asr",
            Self::AudioEvent => "audio.event",
            Self::VideoTimeline => "video.timeline",
            Self::ToolCall => "tool.call",
            Self::JsonSchema => "json.schema",
            Self::ReasoningEffort => "reasoning.effort",
            Self::PromptCache => "prompt.cache",
            Self::Streaming => "streaming",
            Self::Embedding => "embedding",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "text.generate" => Some(Self::TextGenerate),
            "vision.input" => Some(Self::VisionInput),
            "vision.describe" => Some(Self::VisionDescribe),
            "vision.ocr" => Some(Self::VisionOcr),
            "vision.detect" => Some(Self::VisionDetect),
            "vision.layout" => Some(Self::VisionLayout),
            "audio.input" => Some(Self::AudioInput),
            "audio.asr" => Some(Self::AudioAsr),
            "audio.event" => Some(Self::AudioEvent),
            "video.timeline" => Some(Self::VideoTimeline),
            "tool.call" => Some(Self::ToolCall),
            "json.schema" => Some(Self::JsonSchema),
            "reasoning.effort" => Some(Self::ReasoningEffort),
            "prompt.cache" => Some(Self::PromptCache),
            "streaming" => Some(Self::Streaming),
            "embedding" => Some(Self::Embedding),
            _ => None,
        }
    }
}

/// 能力来源
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilitySource {
    UserDeclared,
    Preset,
    Probe,
    RuntimeObserved,
}

impl CapabilitySource {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::UserDeclared => "user_declared",
            Self::Preset => "preset",
            Self::Probe => "probe",
            Self::RuntimeObserved => "runtime_observed",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "user_declared" => Some(Self::UserDeclared),
            "preset" => Some(Self::Preset),
            "probe" => Some(Self::Probe),
            "runtime_observed" => Some(Self::RuntimeObserved),
            _ => None,
        }
    }
}

/// 支持级别
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SupportLevel {
    Supported,
    Unsupported,
    Unknown,
}

impl SupportLevel {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Supported => "supported",
            Self::Unsupported => "unsupported",
            Self::Unknown => "unknown",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "supported" => Some(Self::Supported),
            "unsupported" => Some(Self::Unsupported),
            "unknown" => Some(Self::Unknown),
            _ => None,
        }
    }
}

/// 模型能力声明
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelCapability {
    pub model_id: Uuid,
    pub capability: Capability,
    pub support_level: SupportLevel,
    pub source: CapabilitySource,
    pub confidence: Option<f32>,
    pub checked_at_ms: i64,
    /// Monotonic revision incremented whenever the declaration is updated.
    /// Consumers can use this to invalidate cached capability probes.
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub stale: bool,
}

/// Provider 测速结果
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderTestRun {
    pub id: Uuid,
    pub provider_id: Uuid,
    pub model_id: Option<Uuid>,
    pub status: TestRunStatus,
    pub first_token_ms: Option<u64>,
    pub total_ms: Option<u64>,
    pub tokens_per_second: Option<f64>,
    pub input_tokens: Option<u32>,
    pub output_tokens: Option<u32>,
    pub output_sample: Option<String>,
    pub error_message: Option<String>,
    pub started_at_ms: i64,
    pub completed_at_ms: Option<i64>,
    #[serde(default)]
    pub test_kind: String,
    /// Redacted provider payload/response metadata only; secrets are never stored.
    #[serde(default)]
    pub raw_response_json: Option<String>,
    #[serde(default)]
    pub error_kind: Option<String>,
    #[serde(default)]
    pub config_fingerprint: Option<String>,
    #[serde(default)]
    pub stale: bool,
    #[serde(default)]
    pub cancel_requested: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelHealth {
    pub model_id: Uuid,
    pub score: f64,
    pub consecutive_failures: u32,
    pub circuit_state: String,
    pub stale: bool,
    pub last_error: Option<String>,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestRunStatus {
    Running,
    Success,
    Failed,
    Cancelled,
}

impl TestRunStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Success => "success",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "running" => Some(Self::Running),
            "success" => Some(Self::Success),
            "failed" => Some(Self::Failed),
            "cancelled" => Some(Self::Cancelled),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        builtin_brands, deterministic_brand_match, Capability, ModelProbeProfile,
    };

    #[test]
    fn builtin_brand_registry_covers_required_vendors() {
        let brands = builtin_brands();
        for required in [
            "openai",
            "anthropic",
            "google",
            "deepseek",
            "qwen",
            "kimi",
            "minimax",
            "zhipu",
            "mistral",
            "meta",
            "generic",
        ] {
            assert!(
                brands.iter().any(|(id, ..)| *id == required),
                "missing builtin brand: {required}"
            );
        }
        // 全部单色几何 SVG：继承 currentColor，深浅主题均可读
        for (id, _, _, svg) in &brands {
            assert!(
                svg.contains("currentColor"),
                "brand {id} icon must inherit currentColor"
            );
            assert!(!svg.contains("script"), "brand {id} icon must be static");
        }
    }

    #[test]
    fn deterministic_brand_match_hits_word_boundary_names() {
        // 回归主诉：deepseek 命名的 Provider 必须自动关联 deepseek 品牌
        assert_eq!(
            deterministic_brand_match("deepseek-v4-flash", "https://api.example.test/v1", &[]),
            Some("deepseek")
        );
        assert_eq!(deterministic_brand_match("DeepSeek", "", &[]), Some("deepseek"));
        // 品牌词 + 纯数字版本尾缀（Qwen3 / claude3）也算词边界命中
        assert_eq!(
            deterministic_brand_match("Qwen3 Max", "https://gateway.internal/v1", &[]),
            Some("qwen")
        );
        assert_eq!(deterministic_brand_match("claude3-haiku", "", &[]), Some("anthropic"));
        // 产品专名词映射到所属品牌（注册表无 gemini/claude/grok 条目）
        assert_eq!(deterministic_brand_match("gemini-2.5-pro", "", &[]), Some("google"));
        assert_eq!(deterministic_brand_match("Claude Proxy", "", &[]), Some("anthropic"));
        assert_eq!(deterministic_brand_match("grok-4", "", &[]), Some("xai"));
    }

    #[test]
    fn deterministic_brand_match_rejects_fuzzy_fragments() {
        // §7.2 不模糊猜测：碎片词、粘连词、相似域名一律不匹配
        assert_eq!(deterministic_brand_match("seek", "", &[]), None);
        assert_eq!(deterministic_brand_match("deep", "", &[]), None);
        assert_eq!(deterministic_brand_match("deep seek", "", &[]), None);
        assert_eq!(deterministic_brand_match("deepseeker", "", &[]), None);
        assert_eq!(deterministic_brand_match("MyDeepSeekProxy", "", &[]), None);
        assert_eq!(
            deterministic_brand_match("gateway", "https://notdeepseek.com/v1", &[]),
            None
        );
        assert_eq!(deterministic_brand_match("random", "https://api.example.com", &[]), None);
    }

    #[test]
    fn deterministic_brand_match_uses_official_domains() {
        assert_eq!(
            deterministic_brand_match("my gateway", "https://api.deepseek.com/v1", &[]),
            Some("deepseek")
        );
        // 无 scheme、带端口也能提取 host
        assert_eq!(
            deterministic_brand_match("gw", "api.moonshot.cn:443/v1", &[]),
            Some("moonshot")
        );
        assert_eq!(
            deterministic_brand_match("gw", "https://openrouter.ai/api/v1", &[]),
            Some("openrouter")
        );
    }

    #[test]
    fn deterministic_brand_match_resolves_ambiguity_by_layers() {
        // 名称层唯一命中优先于域名（用户意图第一）
        assert_eq!(
            deterministic_brand_match("Kimi", "https://api.moonshot.cn/v1", &[]),
            Some("kimi")
        );
        // 名称层歧义（kimi+moonshot）→ 域名层消歧
        assert_eq!(
            deterministic_brand_match("Moonshot Kimi", "https://api.moonshot.cn/v1", &[]),
            Some("moonshot")
        );
        // 名称与域名都无信号 → 模型标识层
        assert_eq!(
            deterministic_brand_match("my provider", "https://gw.internal/v1", &["deepseek-chat"]),
            Some("deepseek")
        );
        // 模型标识层歧义 → 保守留空
        assert_eq!(
            deterministic_brand_match(
                "my provider",
                "",
                &["deepseek-chat", "qwen-max"]
            ),
            None
        );
        // 全歧义且无消歧信号 → 留空
        assert_eq!(deterministic_brand_match("Moonshot Kimi", "", &[]), None);
    }

    #[test]
    fn probe_profiles_are_explicit_and_capability_mapped() {
        assert_eq!(ModelProbeProfile::all().len(), 6);
        assert_eq!(
            ModelProbeProfile::from_str("json_schema"),
            Some(ModelProbeProfile::JsonSchema)
        );
        assert_eq!(
            ModelProbeProfile::JsonSchema.capability(),
            Capability::JsonSchema
        );
        assert!(ModelProbeProfile::Vision.requires_media());
        assert!(!ModelProbeProfile::Streaming.requires_media());
    }
}
