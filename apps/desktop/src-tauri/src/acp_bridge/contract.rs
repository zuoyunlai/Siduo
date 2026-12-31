//! Backend contract version, parsed from the manifest (backend-contract FR-024).
//!
//! `ui/src/backendContract.json` is the single source: the UI imports it, and
//! the bridge embeds it with `include_str!` so Rust and UI can never disagree
//! about the contract version. Tests and the handshake assertion reference
//! [`CONTRACT_VERSION`] instead of a hand-written literal.

use serde_json::Value;
use std::sync::OnceLock;

const BACKEND_CONTRACT_JSON: &str = include_str!("../../../../../ui/src/backendContract.json");

fn parse_manifest() -> Option<Value> {
    serde_json::from_str(BACKEND_CONTRACT_JSON).ok()
}

/// The manifest's `contractVersion`, or an empty string when the embedded
/// manifest cannot be parsed (a build-time regression the tests catch).
pub(crate) fn contract_version() -> &'static str {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION
        .get_or_init(|| {
            parse_manifest()
                .and_then(|manifest| {
                    manifest
                        .get("contractVersion")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .unwrap_or_default()
        })
        .as_str()
}

/// The manifest's deep capability IDs, in declaration order. Test-only: the
/// handshake itself is built in `payload_policy`, which parses the manifest
/// directly for its cached value.
#[cfg(test)]
pub(crate) fn deep_capability_ids() -> Vec<String> {
    parse_manifest()
        .and_then(|manifest| {
            manifest
                .get("deepCapabilities")
                .and_then(Value::as_array)
                .map(|entries| {
                    entries
                        .iter()
                        .filter_map(|entry| entry.get("id").and_then(Value::as_str))
                        .map(str::to_string)
                        .collect()
                })
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_manifest_single_source() {
        assert!(!contract_version().is_empty());
        assert_eq!(
            contract_version().split('.').count(),
            3,
            "contractVersion must be semver"
        );
        let deep = deep_capability_ids();
        assert!(!deep.is_empty());
        assert!(deep.contains(&"command-policy".to_string()));
    }
}
