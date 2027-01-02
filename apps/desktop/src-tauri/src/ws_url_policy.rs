//! The single source of truth for "may this WebSocket URL be used?".
//!
//! Two callers need the same answer: the profile editor (which shows the user
//! a Chinese sentence when a backend is refused) and the bridge dialer (which
//! reports an internal English reason). They used to each carry their own copy
//! of the rules, so a change to one (a new scheme, a new token query key) was
//! not picked up by the other and a URL could be saved but then refused at
//! dial time.
//!
//! The verdict is deliberately shared, the wording is not: [`check_ws_url`]
//! returns the reasons as data, and each caller renders them in its own voice.

use url::Url;

/// The hosts a plaintext `ws://` upstream may address.
pub(crate) const LOOPBACK_HOSTS: [&str; 3] = ["127.0.0.1", "localhost", "::1"];

/// `acp_bridge` refuses to dial these query keys (EB T004/T005). A profile
/// carrying one is rejected rather than displayed without it.
pub(crate) const TOKEN_QUERY_KEYS: [&str; 3] = ["token", "access_token", "secret"];

/// One reason a WebSocket URL is refused. Shared so both callers report the
/// same set of problems for the same URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WsUrlViolation {
    /// The URL is not a URL at all. Carries the parser's own reason.
    Unparseable(String),
    /// The scheme is neither `ws` nor `wss`.
    UnsupportedScheme(String),
    /// The URL carries a username or a password.
    UserInfo,
    /// The URL carries a `#fragment`.
    Fragment,
    /// The URL has no host to connect to.
    MissingHost,
    /// The URL carries a token in a query parameter.
    TokenInQuery,
    /// A plaintext `ws://` URL aimed at a host that is not loopback.
    PlaintextRemote,
}

/// A URL that passed the policy, split into the parts the bridge dials with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WsUrlParts {
    /// `wss://` when TLS is required.
    pub(crate) tls: bool,
    /// Host as dialing and the TLS server name want it: no IPv6 brackets.
    pub(crate) connect_host: String,
    /// Host as the `Host:` header spells it: an IPv6 address keeps its brackets.
    pub(crate) header_host: String,
    pub(crate) port: u16,
    /// Path and query, always starting with `/`.
    pub(crate) path_and_query: String,
}

/// Why a query key must not be used to carry a credential. Broader than
/// [`TOKEN_QUERY_KEYS`]: `api_key`, `accessToken`, `ticket`, `auth`, `sig`, ...
/// must not be persisted in backends.json or sent on the wire either.
pub(crate) fn is_token_query_key(key: &str) -> bool {
    if TOKEN_QUERY_KEYS
        .iter()
        .any(|forbidden| key.eq_ignore_ascii_case(forbidden))
    {
        return true;
    }
    let compact: String = key
        .to_ascii_lowercase()
        .chars()
        .filter(|character| *character != '_' && *character != '-')
        .collect();
    const CONTAINS: [&str; 8] = [
        "token",
        "secret",
        "password",
        "passwd",
        "apikey",
        "accesskey",
        "authorization",
        "ticket",
    ];
    if CONTAINS.iter().any(|needle| compact.contains(needle)) || compact.contains("signature") {
        return true;
    }
    matches!(compact.as_str(), "key" | "auth" | "sig" | "credential")
}

/// Checks a WebSocket URL against the policy every caller shares.
///
/// On success it returns the parts the bridge dials with. On failure it
/// returns every reason the URL was refused, in the order the rules are
/// checked: the dialer reports the first, the editor lists them all.
pub(crate) fn check_ws_url(url: &str) -> Result<WsUrlParts, Vec<WsUrlViolation>> {
    let Ok(parsed) = Url::parse(url) else {
        let reason = Url::parse(url)
            .err()
            .map(|error| error.to_string())
            .unwrap_or_else(|| "invalid URL".to_string());
        return Err(vec![WsUrlViolation::Unparseable(reason)]);
    };

    let mut violations = Vec::new();
    // Only `ws` and `wss` may be used; anything else is refused before the
    // plaintext rule is considered, so an `http://` URL is reported as an
    // unsupported scheme and not also as a plaintext remote.
    let scheme = parsed.scheme();
    let tls = match scheme {
        "ws" => false,
        "wss" => true,
        other => {
            violations.push(WsUrlViolation::UnsupportedScheme(other.to_string()));
            false
        }
    };
    if !parsed.username().is_empty() || parsed.password().is_some() {
        violations.push(WsUrlViolation::UserInfo);
    }
    if parsed.fragment().is_some() {
        violations.push(WsUrlViolation::Fragment);
    }
    // Parsed hosts are lowercase already; the bracket trimming is what turns an
    // IPv6 literal back into the `::1` the loopback policy and dialing expect.
    let header_host = parsed
        .host_str()
        .filter(|host| !host.is_empty())
        .unwrap_or_default()
        .to_string();
    let connect_host = header_host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_string();
    if connect_host.is_empty() {
        violations.push(WsUrlViolation::MissingHost);
    }
    if parsed
        .query_pairs()
        .any(|(key, _)| is_token_query_key(&key))
    {
        violations.push(WsUrlViolation::TokenInQuery);
    }
    if scheme == "ws"
        && !connect_host.is_empty()
        && !LOOPBACK_HOSTS.contains(&connect_host.as_str())
    {
        violations.push(WsUrlViolation::PlaintextRemote);
    }
    if !violations.is_empty() {
        return Err(violations);
    }

    let port = parsed
        .port_or_known_default()
        .ok_or_else(|| vec![WsUrlViolation::MissingHost])?;
    let path = match parsed.path() {
        "" | "/" => "/acp",
        path => path,
    };
    let path_and_query = match parsed.query() {
        Some(query) => format!("{path}?{query}"),
        None => path.to_string(),
    };
    Ok(WsUrlParts {
        tls,
        connect_host,
        header_host,
        port,
        path_and_query,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_every_shape_the_policy_covers() {
        let cases = [
            ("not a url", "unparseable"),
            ("http://agent.example.com/acp", "scheme"),
            ("wss://user:pass@agent.example.com/acp", "userinfo"),
            ("wss://agent.example.com/acp#ticket", "fragment"),
            ("wss://agent.example.com/acp?token=abc", "token-query"),
            ("ws://agent.example.com/acp", "plaintext-remote"),
        ];
        for (url, label) in cases {
            let violations = check_ws_url(url).err().unwrap_or_default();
            assert!(!violations.is_empty(), "{label} ({url}) was accepted");
        }
    }

    #[test]
    fn accepts_the_urls_the_product_intends() {
        for url in [
            "wss://agent.example.com/acp",
            "wss://agent.example.com/acp?mode=fast",
            "ws://127.0.0.1:8123/acp",
            "ws://localhost:8123/acp",
            "ws://[::1]:8123/acp",
        ] {
            assert!(check_ws_url(url).is_ok(), "{url} was refused");
        }
    }

    #[test]
    fn splits_the_parts_the_bridge_dials_with() {
        let parts = check_ws_url("wss://example.com:8443/x?y=1").unwrap();
        assert!(parts.tls);
        assert_eq!(parts.connect_host, "example.com");
        assert_eq!(parts.header_host, "example.com");
        assert_eq!(parts.port, 8443);
        assert_eq!(parts.path_and_query, "/x?y=1");

        let v6 = check_ws_url("ws://[::1]:9000").unwrap();
        assert!(!v6.tls);
        assert_eq!(v6.connect_host, "::1");
        assert_eq!(v6.header_host, "[::1]");
        assert_eq!(v6.port, 9000);
    }

    #[test]
    fn an_unsupported_scheme_is_not_also_reported_as_plaintext() {
        let violations = check_ws_url("http://agent.example.com/acp").err().unwrap();
        assert!(
            !violations.contains(&WsUrlViolation::PlaintextRemote),
            "{violations:?}"
        );
    }
}
