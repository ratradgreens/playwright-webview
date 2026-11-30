//! Playwright wire-protocol types for [playwright-webview](https://github.com/ratradgreens/playwright-webview).
//!
//! The types in [`generated`] are produced by `scripts/gen-protocol.sh` from the Playwright protocol
//! definitions pinned in `third_party/playwright/spec`. They are committed so that building this crate
//! needs no YAML parser and no network.
//!
//! Only the interfaces playwright-webview serves are generated. Optional fields are `Option`,
//! enums are `String`, and recursive values (`SerializedValue`) are `serde_json::Value`.
#![forbid(unsafe_code)]

pub mod generated;
pub use generated::*;

/// Looks up an interface by name.
pub fn interface(name: &str) -> Option<&'static InterfaceInfo> {
    INTERFACES.iter().find(|i| i.name == name)
}

/// Returns true when `method` is a command of `iface` or of an interface it extends.
pub fn has_command(iface: &str, method: &str) -> bool {
    let mut cur = interface(iface);
    while let Some(i) = cur {
        if i.commands.contains(&method) {
            return true;
        }
        cur = i.extends.and_then(interface);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_pinned() {
        assert!(PLAYWRIGHT_VERSION.starts_with(PLAYWRIGHT_MAJOR_MINOR));
    }

    #[test]
    fn element_handle_inherits_js_handle() {
        assert!(has_command("ElementHandle", "evaluateExpression"));
        assert!(has_command("Frame", "click"));
        assert!(!has_command("Frame", "noSuchMethod"));
    }

    #[test]
    fn click_params_parse() {
        let p: FrameClickParams =
            serde_json::from_str(r#"{"selector":"internal:role=button","strict":true}"#).unwrap();
        assert_eq!(p.selector, "internal:role=button");
        assert_eq!(p.strict, Some(true));
    }
}
