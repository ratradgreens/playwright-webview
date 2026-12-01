//! Shared by the Chromium backends (WebView2, Android WebView): input through the Chrome DevTools Protocol
//! (`Input.dispatchMouseEvent`, `Input.dispatchKeyEvent`) and screenshots (`Page.captureScreenshot`).

use crate::agent::ui::{InputEvent, KeyDef, MouseButton, Reply};
use base64::Engine;
use playwright_webview_bridge::BridgeError;
use playwright_webview_bridge::cdp::{Bridge, Transport};
use serde_json::{Value, json};
use std::cell::Cell;

/// Captures the viewport, the full page, or a viewport-relative clip as PNG.
pub(super) fn screenshot<T: Transport>(
    bridge: &Bridge<T>,
    full_page: bool,
    clip: Option<[f64; 4]>,
    reply: Reply<Vec<u8>>,
    bridge_err: fn(BridgeError) -> String,
) {
    let capture = {
        let bridge = bridge.clone();
        move |params: Value, reply: Reply<Vec<u8>>| {
            bridge.cdp("Page.captureScreenshot", &params.to_string(), move |r| {
                reply(r.map_err(bridge_err).and_then(|v| {
                    let data = v["data"].as_str().ok_or("no screenshot data")?;
                    base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| e.to_string())
                }))
            })
        }
    };
    if !full_page && clip.is_none() {
        return capture(json!({ "format": "png" }), reply);
    }
    // Full-page captures need the content size; clips are relative to the viewport, CDP's to the document.
    bridge.cdp("Page.getLayoutMetrics", "{}", move |r| {
        let m = match r {
            Ok(m) => m,
            Err(e) => return reply(Err(bridge_err(e))),
        };
        let num = |v: &Value| v.as_f64().unwrap_or(0.0);
        let params = if full_page {
            let size = if m["cssContentSize"].is_object() { &m["cssContentSize"] } else { &m["contentSize"] };
            json!({ "format": "png", "captureBeyondViewport": true,
                    "clip": { "x": 0, "y": 0, "width": num(&size["width"]), "height": num(&size["height"]), "scale": 1 } })
        } else {
            let [x, y, w, h] = clip.unwrap_or_default();
            let vp = if m["cssLayoutViewport"].is_object() { &m["cssLayoutViewport"] } else { &m["layoutViewport"] };
            json!({ "format": "png",
                    "clip": { "x": x + num(&vp["pageX"]), "y": y + num(&vp["pageY"]), "width": w, "height": h, "scale": 1 } })
        };
        capture(params, reply)
    });
}

/// The DevTools command and parameters for one input event. `buttons` tracks the held mouse buttons.
pub(super) fn command(ev: InputEvent, buttons: &Cell<u32>) -> (&'static str, Value) {
    match ev {
        InputEvent::MouseMove { x, y, modifiers } => {
            let b = buttons.get();
            (
                "Input.dispatchMouseEvent",
                json!({ "type": "mouseMoved", "x": x, "y": y, "modifiers": modifiers, "buttons": b, "button": held_button(b) }),
            )
        }
        InputEvent::MouseDown { x, y, button, click_count, modifiers } => {
            buttons.set(buttons.get() | button_mask(button));
            (
                "Input.dispatchMouseEvent",
                json!({ "type": "mousePressed", "x": x, "y": y, "button": button_name(button),
                "buttons": buttons.get(), "clickCount": click_count, "modifiers": modifiers }),
            )
        }
        InputEvent::MouseUp { x, y, button, click_count, modifiers } => {
            buttons.set(buttons.get() & !button_mask(button));
            (
                "Input.dispatchMouseEvent",
                json!({ "type": "mouseReleased", "x": x, "y": y, "button": button_name(button),
                "buttons": buttons.get(), "clickCount": click_count, "modifiers": modifiers }),
            )
        }
        InputEvent::Wheel { x, y, dx, dy, modifiers } => (
            "Input.dispatchMouseEvent",
            json!({ "type": "mouseWheel", "x": x, "y": y, "deltaX": dx, "deltaY": dy, "modifiers": modifiers }),
        ),
        InputEvent::KeyDown { key, modifiers } => ("Input.dispatchKeyEvent", key_event(&key, modifiers, true)),
        InputEvent::KeyUp { key, modifiers } => ("Input.dispatchKeyEvent", key_event(&key, modifiers, false)),
    }
}

fn button_name(b: MouseButton) -> &'static str {
    match b {
        MouseButton::Left => "left",
        MouseButton::Middle => "middle",
        MouseButton::Right => "right",
    }
}

fn button_mask(b: MouseButton) -> u32 {
    match b {
        MouseButton::Left => 1,
        MouseButton::Right => 2,
        MouseButton::Middle => 4,
    }
}

fn held_button(buttons: u32) -> &'static str {
    if buttons & 1 != 0 {
        "left"
    } else if buttons & 2 != 0 {
        "right"
    } else if buttons & 4 != 0 {
        "middle"
    } else {
        "none"
    }
}

/// `Input.dispatchKeyEvent` parameters. Chromium runs editing commands (Backspace, arrows, Ctrl+A)
/// from the Windows virtual-key code, so every key gets one.
fn key_event(k: &KeyDef, modifiers: u32, down: bool) -> Value {
    let (vk, code, location) = key_codes(&k.key);
    let mut p = json!({ "key": k.key, "code": code, "windowsVirtualKeyCode": vk, "nativeVirtualKeyCode": vk, "modifiers": modifiers, "location": location });
    if down {
        let text = k.text.as_deref().map(|t| if t == "\n" { "\r" } else { t });
        p["type"] = json!(if text.is_some() { "keyDown" } else { "rawKeyDown" });
        if let Some(t) = text {
            p["text"] = json!(t);
            p["unmodifiedText"] = json!(t);
        }
    } else {
        p["type"] = json!("keyUp");
    }
    p
}

/// Windows virtual-key code, DOM `code` and location for a DOM `key` value.
fn key_codes(key: &str) -> (u32, String, u32) {
    let named = |vk: u32, code: &str| (vk, code.to_string(), 0);
    match key {
        "Enter" => named(0x0D, "Enter"),
        "Tab" => named(0x09, "Tab"),
        "Backspace" => named(0x08, "Backspace"),
        "Escape" => named(0x1B, "Escape"),
        "Delete" => named(0x2E, "Delete"),
        "Insert" => named(0x2D, "Insert"),
        "Home" => named(0x24, "Home"),
        "End" => named(0x23, "End"),
        "PageUp" => named(0x21, "PageUp"),
        "PageDown" => named(0x22, "PageDown"),
        "ArrowLeft" => named(0x25, "ArrowLeft"),
        "ArrowUp" => named(0x26, "ArrowUp"),
        "ArrowRight" => named(0x27, "ArrowRight"),
        "ArrowDown" => named(0x28, "ArrowDown"),
        " " => named(0x20, "Space"),
        "Shift" => (0x10, "ShiftLeft".into(), 1),
        "Control" => (0x11, "ControlLeft".into(), 1),
        "Alt" => (0x12, "AltLeft".into(), 1),
        "Meta" => (0x5B, "MetaLeft".into(), 1),
        "CapsLock" => named(0x14, "CapsLock"),
        _ => {
            if let Some(n) = key.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=24).contains(n)) {
                return (0x6F + n, key.to_string(), 0);
            }
            let mut chars = key.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if c.is_ascii_alphabetic() => (c.to_ascii_uppercase() as u32, format!("Key{}", c.to_ascii_uppercase()), 0),
                (Some(c), None) if c.is_ascii_digit() => (c as u32, format!("Digit{c}"), 0),
                (Some(c), None) => (punct_vk(c), String::new(), 0),
                _ => (0, String::new(), 0),
            }
        }
    }
}

/// US-layout OEM virtual-key codes for punctuation; 0 for other characters (text still arrives).
fn punct_vk(c: char) -> u32 {
    match c {
        ';' | ':' => 0xBA,
        '=' | '+' => 0xBB,
        ',' | '<' => 0xBC,
        '-' | '_' => 0xBD,
        '.' | '>' => 0xBE,
        '/' | '?' => 0xBF,
        '`' | '~' => 0xC0,
        '[' | '{' => 0xDB,
        '\\' | '|' => 0xDC,
        ']' | '}' => 0xDD,
        '\'' | '"' => 0xDE,
        _ => 0,
    }
}
