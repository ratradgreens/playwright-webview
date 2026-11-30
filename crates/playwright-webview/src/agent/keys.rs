//! Playwright key names to platform-neutral key definitions.

use super::ui::{KeyDef, modifiers};

/// Splits `"Control+Shift+A"` into its parts. A trailing `+` is the plus key.
pub fn split_combo(combo: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = combo.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '+' && !cur.is_empty() {
            parts.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
        i += 1;
    }
    if !cur.is_empty() {
        parts.push(cur);
    }
    parts
}

/// Resolves a single Playwright key name. Returns None for unknown names.
pub fn key_def(name: &str, shift: bool) -> Option<KeyDef> {
    let (key, text, modifier): (&str, Option<&str>, u32) = match name {
        "Shift" | "ShiftLeft" | "ShiftRight" => ("Shift", None, modifiers::SHIFT),
        "Control" | "ControlLeft" | "ControlRight" => ("Control", None, modifiers::CONTROL),
        "Alt" | "AltLeft" | "AltRight" => ("Alt", None, modifiers::ALT),
        "Meta" | "MetaLeft" | "MetaRight" => ("Meta", None, modifiers::META),
        "ControlOrMeta" => {
            if cfg!(target_os = "macos") {
                ("Meta", None, modifiers::META)
            } else {
                ("Control", None, modifiers::CONTROL)
            }
        }
        "Enter" | "NumpadEnter" => ("Enter", Some("\r"), 0),
        "Tab" => ("Tab", None, 0),
        "Backspace" => ("Backspace", None, 0),
        "Delete" => ("Delete", None, 0),
        "Escape" => ("Escape", None, 0),
        "ArrowLeft" => ("ArrowLeft", None, 0),
        "ArrowRight" => ("ArrowRight", None, 0),
        "ArrowUp" => ("ArrowUp", None, 0),
        "ArrowDown" => ("ArrowDown", None, 0),
        "Home" => ("Home", None, 0),
        "End" => ("End", None, 0),
        "PageUp" => ("PageUp", None, 0),
        "PageDown" => ("PageDown", None, 0),
        "Insert" => ("Insert", None, 0),
        "CapsLock" => ("CapsLock", None, 0),
        "Space" => (" ", Some(" "), 0),
        n if n.len() >= 2 && n.starts_with('F') && n[1..].parse::<u8>().is_ok_and(|x| (1..=24).contains(&x)) => {
            return Some(KeyDef { key: n.to_string(), text: None, modifier: 0 });
        }
        n if n.starts_with("Key") && n.len() == 4 => {
            let c = n.chars().nth(3)?.to_ascii_lowercase();
            return Some(char_def(c, shift));
        }
        n if n.starts_with("Digit") && n.len() == 6 => {
            return Some(char_def(n.chars().nth(5)?, shift));
        }
        n => {
            let mut it = n.chars();
            let c = it.next()?;
            if it.next().is_some() {
                return None;
            }
            return Some(char_def(c, shift));
        }
    };
    Some(KeyDef { key: key.to_string(), text: text.map(str::to_string), modifier })
}

fn char_def(c: char, shift: bool) -> KeyDef {
    let c = if shift && c.is_ascii_lowercase() { c.to_ascii_uppercase() } else { c };
    KeyDef { key: c.to_string(), text: Some(c.to_string()), modifier: 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combos() {
        assert_eq!(split_combo("Control+Shift+A"), vec!["Control", "Shift", "A"]);
        assert_eq!(split_combo("Shift++"), vec!["Shift", "+"]);
        assert_eq!(split_combo("+"), vec!["+"]);
        assert_eq!(split_combo("Enter"), vec!["Enter"]);
    }

    #[test]
    fn defs() {
        assert_eq!(key_def("Shift", false).unwrap().modifier, modifiers::SHIFT);
        assert_eq!(key_def("a", true).unwrap().text.as_deref(), Some("A"));
        assert_eq!(key_def("KeyB", false).unwrap().key, "b");
        assert_eq!(key_def("F5", false).unwrap().key, "F5");
        assert!(key_def("NotAKey", false).is_none());
        assert_eq!(key_def("Enter", false).unwrap().text.as_deref(), Some("\r"));
    }
}
