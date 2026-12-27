//! 订阅/配置文件默认命名：品牌与日期时间只在这一处生成。
//!
//! 默认模板为 `{brand}-{date}-{time}`（例如 `Subgate-2026.12.26-21.30.45`），
//! 日期时间按 `Asia/Shanghai` 在每次请求时实时计算，不做持久化。

use chrono::{DateTime, FixedOffset, Utc};

pub const DEFAULT_TEMPLATE: &str = "{brand}-{date}-{time}";
pub const MAX_TEMPLATE_CHARS: usize = 200;
pub const FALLBACK_BRAND: &str = "Subgate";
pub const FALLBACK_STEM: &str = "subscription";

const BRAND_PLACEHOLDER: &str = "{brand}";
const DATE_PLACEHOLDER: &str = "{date}";
const TIME_PLACEHOLDER: &str = "{time}";
const DATE_FORMAT: &str = "%Y.%m.%d";
const TIME_FORMAT: &str = "%H.%M.%S";

pub fn now_shanghai() -> DateTime<FixedOffset> {
    let offset = FixedOffset::east_opt(8 * 3600).expect("UTC+8 offset is valid");
    Utc::now().with_timezone(&offset)
}

/// 去掉控制字符并裁剪长度；空值回落到默认模板。
pub fn sanitize_template(raw: &str) -> String {
    let cleaned: String = raw.chars().filter(|ch| !ch.is_control()).collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return DEFAULT_TEMPLATE.to_string();
    }
    trimmed.chars().take(MAX_TEMPLATE_CHARS).collect()
}

/// 校验后端保存的模板：只允许 `{brand}` / `{date}` / `{time}`。
pub fn validate_template(raw: &str) -> Result<String, String> {
    let cleaned: String = raw.chars().filter(|ch| !ch.is_control()).collect();
    let trimmed = cleaned.trim();
    if trimmed.chars().count() > MAX_TEMPLATE_CHARS {
        return Err(format!(
            "默认订阅命名不能超过 {MAX_TEMPLATE_CHARS} 个字符"
        ));
    }
    if trimmed.contains('/') || trimmed.contains('\\') {
        return Err("默认订阅命名不能包含路径分隔符".into());
    }
    let rest = trimmed
        .replace(BRAND_PLACEHOLDER, "")
        .replace(DATE_PLACEHOLDER, "")
        .replace(TIME_PLACEHOLDER, "");
    if rest.contains('{') || rest.contains('}') {
        return Err("默认订阅命名仅支持 {brand}、{date} 与 {time} 占位符".into());
    }
    Ok(sanitize_template(trimmed))
}

/// 按模板渲染默认名称：品牌留空时用 Subgate，模板留空时用默认模板。
pub fn render(template: &str, brand: &str, now: DateTime<FixedOffset>) -> String {
    let brand = brand.trim();
    let brand = if brand.is_empty() {
        FALLBACK_BRAND
    } else {
        brand
    };
    let template = if template.trim().is_empty() {
        DEFAULT_TEMPLATE
    } else {
        template
    };
    template
        .replace(BRAND_PLACEHOLDER, brand)
        .replace(DATE_PLACEHOLDER, &now.format(DATE_FORMAT).to_string())
        .replace(TIME_PLACEHOLDER, &now.format(TIME_FORMAT).to_string())
        .trim()
        .to_string()
}

/// 截取可用于 HTTP 头/文件名的 ASCII 片段；无可用字符时返回 None。
pub fn file_stem(name: &str) -> Option<String> {
    let ascii: String = name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.' {
                ch
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = ascii.trim_matches(|ch| ch == '-' || ch == '.');
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// 文件名优先级：自定义名 → 默认名 → `subscription`，再补扩展名。
pub fn profile_filename(name: &str, fallback: &str, ext: &str) -> String {
    let stem = file_stem(name)
        .or_else(|| file_stem(fallback))
        .unwrap_or_else(|| FALLBACK_STEM.to_string());
    format!("{stem}.{}", ext.trim_start_matches('.'))
}

const BASE64_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn encode_base64_standard(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = if chunk.len() > 1 { chunk[1] as usize } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as usize } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(BASE64_ALPHABET[(n >> 18) & 0x3f] as char);
        out.push(BASE64_ALPHABET[(n >> 12) & 0x3f] as char);
        if chunk.len() > 1 {
            out.push(BASE64_ALPHABET[(n >> 6) & 0x3f] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(BASE64_ALPHABET[n & 0x3f] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// 清理订阅展示名称（保留中文与空格等可读字符，去掉控制字符与路径分隔符）。
pub fn sanitize_display_name(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .filter(|ch| !ch.is_control() && *ch != '/' && *ch != '\\' && *ch != '"')
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// 订阅展示名优先级：自定义名（如聚合分组名）→ 默认名 → `subscription`，不拼文件扩展名。
pub fn subscription_name(name: &str, fallback: &str) -> String {
    sanitize_display_name(name)
        .or_else(|| sanitize_display_name(fallback))
        .unwrap_or_else(|| FALLBACK_STEM.to_string())
}

/// `profile-title` 响应头值：采用 `base64:<UTF-8>` 格式，主流代理客户端原生支持中文且无后缀。
pub fn profile_title_header(name: &str) -> String {
    let clean = sanitize_display_name(name).unwrap_or_else(|| FALLBACK_STEM.to_string());
    format!("base64:{}", encode_base64_standard(clean.as_bytes()))
}

fn build_content_disposition(disposition: &str, name: &str) -> String {
    let ascii = file_stem(name).unwrap_or_else(|| FALLBACK_STEM.to_string());
    if name.is_ascii() && ascii == name {
        return format!("{disposition}; filename=\"{ascii}\"");
    }
    let encoded = percent_encoding::utf8_percent_encode(name, percent_encoding::NON_ALPHANUMERIC).to_string();
    format!("{disposition}; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")
}

/// `content-disposition` 下载取值：纯安全 ASCII 名直接用 `filename`，含中文或空格时附加 RFC 5987 的 `filename*`。
pub fn content_disposition(name: &str) -> String {
    build_content_disposition("attachment", name)
}

/// `content-disposition` 在线查看取值：用于浏览器直接预览订阅内容而非触发下载。
pub fn content_disposition_inline(name: &str) -> String {
    build_content_disposition("inline", name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn fixed_now() -> DateTime<FixedOffset> {
        let offset = FixedOffset::east_opt(8 * 3600).unwrap();
        offset.with_ymd_and_hms(2026, 12, 26, 21, 30, 45).unwrap()
    }

    #[test]
    fn renders_brand_date_and_time_with_live_values() {
        assert_eq!(
            render(DEFAULT_TEMPLATE, "Subgate", fixed_now()),
            "Subgate-2026.12.26-21.30.45"
        );
        assert_eq!(
            render("{date}", "", fixed_now()),
            "2026.12.26"
        );
        assert_eq!(render("  ", "  ", fixed_now()), "Subgate-2026.12.26-21.30.45");
        let rendered = render(DEFAULT_TEMPLATE, "Subgate", now_shanghai());
        assert!(rendered.starts_with("Subgate-"));
        assert!(rendered.matches('.').count() >= 4);
    }

    #[test]
    fn template_sanitize_and_validate() {
        assert_eq!(sanitize_template(" \n "), DEFAULT_TEMPLATE);
        assert_eq!(sanitize_template(" {brand}"), "{brand}");
        assert!(validate_template("{brand}-{date}-{time}").is_ok());
        assert_eq!(validate_template(" ").unwrap(), DEFAULT_TEMPLATE);
        assert!(validate_template("{brand}/{date}").is_err());
        assert!(validate_template("{brand}-{unknown}").is_err());
        assert!(validate_template(&"a".repeat(MAX_TEMPLATE_CHARS + 10)).is_err());
    }

    #[test]
    fn file_names_prefer_custom_then_default() {
        assert_eq!(profile_filename("My-Sub", "Subgate-2026.12.26-21.30.45", "yaml"), "My-Sub.yaml");
        assert_eq!(profile_filename("国内聚合", "Subgate-2026.12.26-21.30.45", "json"), "Subgate-2026.12.26-21.30.45.json");
        assert_eq!(profile_filename("", "", "txt"), "subscription.txt");
        assert_eq!(file_stem("  "), None);
    }

    #[test]
    fn content_disposition_keeps_ascii_and_encodes_unicode() {
        assert_eq!(content_disposition("My-Sub.yaml"), "attachment; filename=\"My-Sub.yaml\"");
        let value = content_disposition("我的面板-2026.12.26-21.30.45.yaml");
        assert!(value.contains("filename=\"2026.12.26-21.30.45.yaml\""));
        assert!(value.contains("filename*=UTF-8''"));
        let zh = content_disposition("国内聚合");
        assert_eq!(
            zh,
            "attachment; filename=\"subscription\"; filename*=UTF-8''%E5%9B%BD%E5%86%85%E8%81%9A%E5%90%88"
        );
        let spaced = content_disposition("My Sub");
        assert_eq!(
            spaced,
            "attachment; filename=\"My-Sub\"; filename*=UTF-8''My%20Sub"
        );
    }

    #[test]
    fn subscription_name_preserves_chinese_without_extension() {
        assert_eq!(subscription_name("国内聚合", "Subgate-2026.12.26-21.30.45"), "国内聚合");
        assert_eq!(subscription_name("My-Sub", "Subgate-2026.12.26-21.30.45"), "My-Sub");
        assert_eq!(subscription_name("  ", "Subgate-2026.12.26-21.30.45"), "Subgate-2026.12.26-21.30.45");
        assert_eq!(subscription_name("", ""), "subscription");
        assert_eq!(profile_title_header("国内聚合"), "base64:5Zu95YaF6IGa5ZCI");
        assert_eq!(profile_title_header("My-Sub"), "base64:TXktU3Vi");
        assert_eq!(
            content_disposition_inline("国内聚合"),
            "inline; filename=\"subscription\"; filename*=UTF-8''%E5%9B%BD%E5%86%85%E8%81%9A%E5%90%88"
        );
        assert_eq!(content_disposition_inline("My-Sub"), "inline; filename=\"My-Sub\"");
    }
}
