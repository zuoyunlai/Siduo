//! Fetches a theme JSON from a user-provided link (audit C16).
//!
//! The page-side `fetch` is blocked by the production CSP (`connect-src`
//! allows only self and api.github.com), so "import from link" silently
//! failed in release builds. The Rust side performs the download instead:
//! HTTPS (or loopback HTTP for development), a hard size cap and a timeout.

const MAX_THEME_BYTES: usize = 1024 * 1024;
const FETCH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

fn validate_theme_url(value: &str) -> Result<url::Url, String> {
    let trimmed = value.trim();
    if trimmed.len() > 2_000 {
        return Err("主题链接过长".to_string());
    }
    let parsed = url::Url::parse(trimmed).map_err(|_| "主题链接无效".to_string())?;
    let localhost = matches!(parsed.host_str(), Some(host) if host.eq_ignore_ascii_case("127.0.0.1") || host.eq_ignore_ascii_case("localhost"));
    match parsed.scheme() {
        "https" => {}
        "http" if localhost => {}
        _ => return Err("主题链接只支持 https".to_string()),
    }
    Ok(parsed)
}

#[tauri::command]
pub async fn fetch_theme_url(url: String) -> Result<String, String> {
    let url = validate_theme_url(&url)?;
    let client = reqwest::Client::builder()
        .timeout(FETCH_TIMEOUT)
        .redirect(reqwest::redirect::Policy::limited(4))
        .build()
        .map_err(|error| error.to_string())?;
    let response = client
        .get(url)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|error| format!("无法读取主题链接：{error}"))?;
    if !response.status().is_success() {
        return Err(format!("主题链接返回 {}", response.status()));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|error| format!("无法读取主题内容：{error}"))?;
    if bytes.len() > MAX_THEME_BYTES {
        return Err("主题文件超过大小上限".to_string());
    }
    String::from_utf8(bytes.to_vec()).map_err(|_| "主题内容不是 UTF-8".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_https_and_loopback_http_only() {
        assert!(validate_theme_url("https://www.ztheme.com.cn/r/themes/ocean").is_ok());
        assert!(validate_theme_url("http://127.0.0.1:3001/r/themes/ocean").is_ok());
        assert!(validate_theme_url("http://localhost:3001/r/themes/ocean").is_ok());
        assert_eq!(
            validate_theme_url("http://www.ztheme.com.cn/r/themes/ocean").unwrap_err(),
            "主题链接只支持 https"
        );
        assert_eq!(
            validate_theme_url("ftp://www.ztheme.com.cn/x").unwrap_err(),
            "主题链接只支持 https"
        );
        assert_eq!(
            validate_theme_url("not a url").unwrap_err(),
            "主题链接无效"
        );
        assert_eq!(
            validate_theme_url(&format!("https://example.com/{}", "x".repeat(2_100)))
                .unwrap_err(),
            "主题链接过长"
        );
    }

/// The UI invokes this command with `{ url }`; Tauri only converts
    /// snake_case ↔ camelCase, so a renamed parameter fails at argument
    /// binding and the theme import silently stops working.
    #[test]
    fn the_command_parameter_matches_the_ui_payload_key() {
        let source = include_str!("theme_fetch.rs");
        let marker = "fn fetch_theme_url(";
        let start = source.find(marker).expect("command signature");
        let rest = &source[start + marker.len()..];
        let end = rest.find(')').expect("parameter list");
        let name = rest[..end].split(':').next().unwrap_or("").trim();
        assert_eq!(name, "url", "the UI invokes this command with {{ url }}");
    }

    /// Live check against a real registry: run with
    /// `ZODER_THEME_LIVE_URL=https://<host>/r/themes/<slug>`.
    #[test]
    #[ignore = "network test; set ZODER_THEME_LIVE_URL"]
    fn fetches_a_live_registry_document() {
        let Ok(url) = std::env::var("ZODER_THEME_LIVE_URL") else {
            return;
        };
        let body = tauri::async_runtime::block_on(fetch_theme_url(url))
            .expect("fetch theme");
        let parsed: serde_json::Value = serde_json::from_str(&body).expect("json");
        assert!(parsed.get("cssVars").is_some(), "{body}");
    }
}
