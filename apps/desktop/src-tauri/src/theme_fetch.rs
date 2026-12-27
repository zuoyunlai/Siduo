//! Fetches a theme JSON from a user-provided link (audit C16).
//!
//! The page-side `fetch` is blocked by the production CSP (`connect-src`
//! allows only self and api.github.com), so "import from link" silently
//! failed in release builds. The Rust side performs the download instead:
//! HTTPS (or loopback HTTP for development), a hard size cap and a timeout.

const MAX_THEME_BYTES: usize = 1024 * 1024;
const FETCH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);
const MAX_THEME_REDIRECTS: usize = 4;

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

/// NFR-005: a redirect target must stay on https and must not land on a
/// loopback or private address. The initial URL may be loopback http for
/// development; redirects may not use that allowance.
fn redirect_target(current: &url::Url, location: &str) -> Result<url::Url, String> {
    let next = current
        .join(location)
        .map_err(|error| format!("主题链接重定向地址无效：{error}"))?;
    if next.scheme() != "https" {
        return Err("主题链接重定向只允许 https".to_string());
    }
    if next.username() != "" || next.password().is_some() {
        return Err("主题链接重定向不能包含用户名或密码".to_string());
    }
    let host = next
        .host_str()
        .ok_or_else(|| "主题链接重定向地址缺少主机名".to_string())?
        .trim_start_matches('[')
        .trim_end_matches(']');
    if crate::skill_collection::is_blocked_host(host) {
        return Err("主题链接不允许跳转到本机或内网地址".to_string());
    }
    Ok(next)
}

#[tauri::command]
pub async fn fetch_theme_url(url: String) -> Result<String, String> {
    let mut current = validate_theme_url(&url)?;
    for hop in 0..=MAX_THEME_REDIRECTS {
        let mut builder = reqwest::Client::builder()
            .timeout(FETCH_TIMEOUT)
            // Redirects are followed by hand so every hop can be validated.
            .redirect(reqwest::redirect::Policy::none());
        if hop > 0 {
            // Resolve the redirect target and pin the lookup result so a name
            // cannot answer publicly here and privately when requested.
            if let Some(addr) = crate::skill_collection::ensure_public_host(&current).await? {
                let host = current
                    .host_str()
                    .ok_or_else(|| "主题链接重定向地址缺少主机名".to_string())?
                    .trim_start_matches('[')
                    .trim_end_matches(']');
                builder = builder.resolve(host, addr);
            }
        }
        let client = builder.build().map_err(|error| error.to_string())?;
        let response = client
            .get(current.clone())
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|error| format!("无法读取主题链接：{error}"))?;
        if response.status().is_redirection() {
            if hop == MAX_THEME_REDIRECTS {
                return Err("主题链接重定向次数过多".to_string());
            }
            let location = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|value| value.to_str().ok())
                .ok_or_else(|| "主题链接重定向缺少地址".to_string())?;
            current = redirect_target(response.url(), location)?;
            continue;
        }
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
        return String::from_utf8(bytes.to_vec()).map_err(|_| "主题内容不是 UTF-8".to_string());
    }
    Err("主题链接重定向次数过多".to_string())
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
        assert_eq!(validate_theme_url("not a url").unwrap_err(), "主题链接无效");
        assert_eq!(
            validate_theme_url(&format!("https://example.com/{}", "x".repeat(2_100))).unwrap_err(),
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
    /// `SIDUO_THEME_LIVE_URL=https://<host>/r/themes/<slug>`.
    #[test]
    #[ignore = "network test; set SIDUO_THEME_LIVE_URL"]
    fn fetches_a_live_registry_document() {
        let Ok(url) = std::env::var("SIDUO_THEME_LIVE_URL") else {
            return;
        };
        let body = tauri::async_runtime::block_on(fetch_theme_url(url)).expect("fetch theme");
        let parsed: serde_json::Value = serde_json::from_str(&body).expect("json");
        assert!(parsed.get("cssVars").is_some(), "{body}");
    }

    /// NFR-005: a redirect hop must stay on https, and must not land on a
    /// loopback or private address even when the original link was a
    /// loopback http dev URL.
    #[test]
    fn redirect_hops_must_stay_on_public_https() {
        let current = url::Url::parse("https://www.ztheme.com.cn/r/themes/ocean").unwrap();

        assert_eq!(
            redirect_target(&current, "/r/themes/forest")
                .unwrap()
                .as_str(),
            "https://www.ztheme.com.cn/r/themes/forest"
        );
        assert_eq!(
            redirect_target(&current, "https://cdn.example.com/theme.json")
                .unwrap()
                .as_str(),
            "https://cdn.example.com/theme.json"
        );

        // Downgrade to plain http is refused even for a loopback host.
        assert_eq!(
            redirect_target(&current, "http://www.ztheme.com.cn/r/themes/ocean").unwrap_err(),
            "主题链接重定向只允许 https"
        );

        // An https link that jumps to a loopback or private address is refused.
        assert_eq!(
            redirect_target(&current, "https://127.0.0.1:3001/theme.json").unwrap_err(),
            "主题链接不允许跳转到本机或内网地址"
        );
        assert_eq!(
            redirect_target(&current, "https://localhost/theme.json").unwrap_err(),
            "主题链接不允许跳转到本机或内网地址"
        );
        assert_eq!(
            redirect_target(&current, "https://192.168.1.10/theme.json").unwrap_err(),
            "主题链接不允许跳转到本机或内网地址"
        );
    }

    /// NFR-005: the initial link keeps the development loopback http
    /// allowance; only redirect hops lose it.
    #[test]
    fn initial_loopback_http_link_is_still_accepted() {
        assert!(validate_theme_url("http://127.0.0.1:3001/r/themes/ocean").is_ok());
        assert!(validate_theme_url("http://localhost:3001/r/themes/ocean").is_ok());
        assert!(validate_theme_url("https://www.ztheme.com.cn/r/themes/ocean").is_ok());
    }
}
