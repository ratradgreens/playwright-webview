//! Frame, Page, handle and dialog commands.
//!
//! Server behaviour ported from Playwright's server (frames, auto-waiting, retries, timeouts).
//! Copyright (c) Microsoft Corporation, Apache-2.0. Modified by playwright-webview contributors:
//! rewritten in Rust around a single page and an in-page script that does the waiting.

use super::conn::{ConnHandle, Incoming, Metadata};
use super::handlers::{ProtoError, Reply};
use super::keys::{key_def, split_combo};
use super::ui::{CallError, InputEvent, KeyDef, MouseButton, modifiers};
use super::{Core, Shared, model};
use base64::Engine;
use playwright_webview_protocol as p;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// Per-command context.
struct Ctx<'a> {
    shared: &'a Arc<Shared>,
    conn: &'a ConnHandle,
    msg: &'a Incoming,
    deadline: Option<Instant>,
    timeout_ms: f64,
    /// The frame the command is for: 0 for the main frame, else a child frame's number.
    frame: u64,
}

impl<'a> Ctx<'a> {
    fn new(shared: &'a Arc<Shared>, conn: &'a ConnHandle, msg: &'a Incoming) -> Ctx<'a> {
        Ctx { shared, conn, msg, deadline: msg.deadline(), timeout_ms: msg.timeout_ms(), frame: model::frame_of(&msg.guid) }
    }

    /// The backend's key of this command's child frame; an error when it was detached.
    fn frame_key(&self) -> Result<String, ProtoError> {
        self.shared.state.lock().unwrap().frame(self.frame).map(|f| f.key.clone()).ok_or_else(|| ProtoError::new("Frame was detached"))
    }

    fn frame_guid(&self) -> String {
        self.shared.frame_guid_of(self.frame)
    }

    /// Guid of a handle in this command's frame: `element-handle@<page>:<id>` or `...@<page>.<frame>:<id>`.
    fn handle_guid(&self, kind: &str, id: impl std::fmt::Display) -> String {
        if self.frame == 0 { format!("{kind}@{}:{id}", self.shared.id) } else { format!("{kind}@{}.{}:{id}", self.shared.id, self.frame) }
    }

    /// Waits until this command's frame has a parsed document (or is gone).
    fn wait_document(&self) -> Result<(), ProtoError> {
        let n = self.frame;
        self.wait_until(move |st| st.closed || if n == 0 { st.dcl } else { st.frame(n).is_none_or(|f| f.dcl) })
    }

    fn params<T: DeserializeOwned>(&self) -> Result<T, ProtoError> {
        serde_json::from_str(self.msg.params()).map_err(|e| ProtoError::new(format!("invalid params: {e}")))
    }

    /// Milliseconds left for in-page waits. 0 means no timeout.
    fn remaining(&self) -> f64 {
        match self.deadline {
            None => 0.0,
            Some(d) => (d.saturating_duration_since(Instant::now()).as_millis() as f64).max(1.0),
        }
    }

    fn expired(&self) -> bool {
        self.deadline.is_some_and(|d| Instant::now() >= d)
    }

    fn timeout_error(&self) -> ProtoError {
        ProtoError::timeout(self.timeout_ms)
    }

    /// Calls the in-page script. Retries across navigations until the deadline.
    fn page(&self, method: &'static str, mut args: Value) -> Result<Value, ProtoError> {
        loop {
            if self.shared.state.lock().unwrap().closed {
                return Err(ProtoError::closed());
            }
            if self.expired() {
                return Err(self.timeout_error());
            }
            args["timeout"] = json!(self.remaining());
            let body = args.to_string();
            let grace = self.deadline.map(|d| d + Duration::from_millis(2000));
            let r = if self.frame == 0 {
                self.shared.ui.call(grace, move |b, reply| b.call(method, &body, reply))
            } else {
                let key = self.frame_key()?;
                self.shared.ui.call(grace, move |b, reply| b.frame_call(&key, method, &body, reply))
            };
            match r {
                Ok(s) => {
                    let v: Value = serde_json::from_str(&s).unwrap_or(Value::Null);
                    if let Some(err) = v.get("error") {
                        return Err(self.page_error(err, v.get("log")));
                    }
                    return Ok(v);
                }
                Err(CallError::Timeout) => return Err(self.timeout_error()),
                Err(CallError::Gone) => return Err(ProtoError::closed()),
                Err(CallError::Failed(e)) if is_navigation(&e) => {
                    // A child frame's next document says hello shortly after; give it a moment.
                    if self.frame != 0 {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    self.wait_document()?;
                }
                Err(CallError::Failed(e)) => return Err(ProtoError::new(e)),
            }
        }
    }

    /// Offset of this command's frame viewport within the page viewport.
    fn frame_offset(&self) -> Result<(f64, f64), ProtoError> {
        let (mut x, mut y) = (0.0, 0.0);
        let mut n = self.frame;
        while n != 0 {
            let (key, parent_n, parent_key) = {
                let st = self.shared.state.lock().unwrap();
                let f = st.frame(n).ok_or_else(|| ProtoError::new("Frame was detached"))?;
                let pk = if f.parent == 0 {
                    "m".to_string()
                } else {
                    st.frame(f.parent).map(|p| p.key.clone()).ok_or_else(|| ProtoError::new("Frame was detached"))?
                };
                (f.key.clone(), f.parent, pk)
            };
            let r = main_result(self, self.shared.ui.call(self.deadline, move |b, reply| b.frame_origin(&parent_key, &key, reply)))?;
            let v: Value = serde_json::from_str(&r).unwrap_or(Value::Null);
            let (Some(dx), Some(dy)) = (v["x"].as_f64(), v["y"].as_f64()) else {
                return Err(ProtoError::new("Frame was detached: its element is no longer in the document"));
            };
            x += dx;
            y += dy;
            n = parent_n;
        }
        Ok((x, y))
    }

    fn page_error(&self, err: &Value, log: Option<&Value>) -> ProtoError {
        let name = err.get("name").and_then(Value::as_str).unwrap_or("Error");
        let message = err.get("message").and_then(Value::as_str).unwrap_or("error").to_string();
        let log: Vec<String> =
            log.and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
        let mut e = if name == "TimeoutError" { self.timeout_error() } else { ProtoError::new(message) };
        e.log = log;
        e
    }

    /// Waits on page state with the command deadline.
    fn wait_until(&self, cond: impl Fn(&super::PageState) -> bool) -> Result<(), ProtoError> {
        let mut st = self.shared.state.lock().unwrap();
        loop {
            if cond(&st) {
                return Ok(());
            }
            match self.deadline {
                None => st = self.shared.cv.wait(st).unwrap(),
                Some(d) => {
                    let now = Instant::now();
                    if now >= d {
                        return Err(self.timeout_error());
                    }
                    st = self.shared.cv.wait_timeout(st, d - now).unwrap().0;
                }
            }
        }
    }

    fn send(&self, m: String) {
        self.conn.send(m.into_bytes());
    }
}

fn is_navigation(e: &str) -> bool {
    e.contains("context was destroyed") || e.contains("navigation")
}

fn target(selector: &str, strict: Option<bool>) -> Value {
    json!({ "selector": selector, "strict": strict.unwrap_or(false) })
}

fn handle_target(guid: &str) -> Value {
    json!({ "handle": model::local_id(guid) })
}

fn ok() -> Reply {
    Ok("{}".into())
}

fn value_reply(v: &Value) -> Reply {
    Ok(json!({ "value": v.get("value").cloned().unwrap_or(Value::Null) }).to_string())
}

// ---------------------------------------------------------------- Frame

pub fn frame(shared: &Arc<Shared>, conn: &ConnHandle, msg: &Incoming, m: &str) -> Reply {
    let c = Ctx::new(shared, conn, msg);
    match m {
        "goto" if c.frame != 0 => {
            let p: p::FrameGotoParams = c.params()?;
            child_goto(&c, &p.url, p.wait_until.as_deref())
        }
        "goto" => {
            let p: p::FrameGotoParams = c.params()?;
            let url = p.url.clone();
            navigate(&c, p.wait_until.as_deref(), &format!("navigating to \"{url}\""), move |b| b.navigate(&url))
        }
        "click" | "dblclick" | "tap" => {
            let p: p::FrameClickParams = c.params()?;
            let count = if m == "dblclick" { 2 } else { p.click_count.unwrap_or(1) as u32 };
            let opts = ClickOpts {
                button: button(p.button.as_deref()),
                count,
                delay: p.delay.unwrap_or(0.0),
                modifiers: mods(&p.modifiers),
                position: p.position.map(|p| (p.x, p.y)),
                force: p.force.unwrap_or(false),
                trial: p.trial.unwrap_or(false),
            };
            click(&c, target(&p.selector, p.strict), opts)
        }
        "hover" => {
            let p: p::FrameHoverParams = c.params()?;
            let pt = action_point(
                &c,
                target(&p.selector, p.strict),
                p.position.map(|p| (p.x, p.y)),
                p.force.unwrap_or(false),
                p.trial.unwrap_or(false),
            )?;
            if !p.trial.unwrap_or(false) {
                mouse_move(&c, pt.0, pt.1, 1);
                settle(&c);
            }
            ok()
        }
        "fill" => {
            let p: p::FrameFillParams = c.params()?;
            let mut t = target(&p.selector, p.strict);
            t["value"] = json!(p.value);
            t["force"] = json!(p.force.unwrap_or(false));
            c.page("fill", t)?;
            ok()
        }
        "focus" => {
            let p: p::FrameFocusParams = c.params()?;
            c.page("focus", target(&p.selector, p.strict))?;
            ok()
        }
        "press" => {
            let p: p::FramePressParams = c.params()?;
            c.page("focus", target(&p.selector, p.strict))?;
            press(&c, &p.key, p.delay.unwrap_or(0.0))?;
            ok()
        }
        "type" => {
            let p: p::FrameTypeParams = c.params()?;
            c.page("focus", target(&p.selector, p.strict))?;
            type_text(&c, &p.text, p.delay.unwrap_or(0.0))?;
            ok()
        }
        "check" | "uncheck" => {
            let p: p::FrameCheckParams = c.params()?;
            set_checked(
                &c,
                target(&p.selector, p.strict),
                m == "check",
                p.position.map(|p| (p.x, p.y)),
                p.force.unwrap_or(false),
                p.trial.unwrap_or(false),
            )
        }
        "setChecked" => {
            let v: Value = c.params()?;
            let sel = v["selector"].as_str().unwrap_or("");
            let pos = v.get("position").and_then(|p| Some((p.get("x")?.as_f64()?, p.get("y")?.as_f64()?)));
            set_checked(
                &c,
                target(sel, v["strict"].as_bool()),
                v["checked"].as_bool().unwrap_or(true),
                pos,
                v["force"].as_bool().unwrap_or(false),
                v["trial"].as_bool().unwrap_or(false),
            )
        }
        "selectOption" => {
            let v: Value = c.params()?;
            let mut t = target(v["selector"].as_str().unwrap_or(""), v["strict"].as_bool());
            t["options"] = v.get("options").cloned().unwrap_or(json!([]));
            t["force"] = v.get("force").cloned().unwrap_or(json!(false));
            if v.get("elements").is_some_and(|e| e.as_array().is_some_and(|a| !a.is_empty())) {
                return Err(ProtoError::unsupported("Frame", "selectOption with element handles"));
            }
            let r = c.page("selectOption", t)?;
            Ok(json!({ "values": r.get("values").cloned().unwrap_or(json!([])) }).to_string())
        }
        "setInputFiles" => {
            let v: Value = c.params()?;
            let mut t = target(v["selector"].as_str().unwrap_or(""), v["strict"].as_bool());
            t["payloads"] = input_files(&c.shared.core, &v)?;
            c.page("setInputFiles", t)?;
            ok()
        }
        "dispatchEvent" => {
            let v: Value = c.params()?;
            let mut t = target(v["selector"].as_str().unwrap_or(""), v["strict"].as_bool());
            t["type"] = v["type"].clone();
            t["eventInit"] = v.get("eventInit").and_then(|a| a.get("value")).cloned().unwrap_or(Value::Null);
            c.page("dispatchEvent", t)?;
            ok()
        }
        "dragAndDrop" => {
            let v: Value = c.params()?;
            let strict = v["strict"].as_bool();
            let force = v["force"].as_bool().unwrap_or(false);
            let pos = |k: &str| v.get(k).and_then(|p| Some((p.get("x")?.as_f64()?, p.get("y")?.as_f64()?)));
            let trial = v["trial"].as_bool().unwrap_or(false);
            let source = target(v["source"].as_str().unwrap_or(""), strict);
            let a = action_point(&c, source.clone(), pos("sourcePosition"), force, trial)?;
            if c.page("draggable", source.clone())?["draggable"].as_bool() == Some(true) {
                // WebKitGTK starts a native GTK drag for these, which synthesized input never ends.
                let dest = target(v["target"].as_str().unwrap_or(""), strict);
                let b = action_point(&c, dest.clone(), pos("targetPosition"), force, trial)?;
                if !trial {
                    c.page("html5Drag", json!({ "source": source, "target": dest, "from": [a.0, a.1], "to": [b.0, b.1] }))?;
                    settle(&c);
                }
                return ok();
            }
            if trial {
                return ok();
            }
            mouse_move(&c, a.0, a.1, 1);
            mouse_button(&c, true, MouseButton::Left, 1);
            let b = action_point(&c, target(v["target"].as_str().unwrap_or(""), strict), pos("targetPosition"), true, false)?;
            mouse_move(&c, b.0, b.1, v["steps"].as_u64().unwrap_or(5).max(1) as u32);
            mouse_button(&c, false, MouseButton::Left, 1);
            settle(&c);
            ok()
        }
        "textContent" | "innerText" | "innerHTML" | "getAttribute" | "inputValue" | "isVisible" | "isHidden" | "isEnabled"
        | "isDisabled" | "isEditable" | "isChecked" => {
            let v: Value = c.params()?;
            let mut t = target(v["selector"].as_str().unwrap_or(""), v["strict"].as_bool());
            t["op"] = json!(m);
            t["name"] = v.get("name").cloned().unwrap_or(Value::Null);
            let r = c.page("query", t)?;
            if m == "textContent" || m == "getAttribute" {
                return Ok(match r.get("value") {
                    Some(Value::Null) | None => "{}".into(),
                    Some(x) => json!({ "value": x }).to_string(),
                });
            }
            value_reply(&r)
        }
        "evalOnSelector" | "evalOnSelectorAll" => {
            let v: Value = c.params()?;
            let all = m == "evalOnSelectorAll";
            let selector = v["selector"].as_str().unwrap_or("");
            ensure_main(&c)?;
            let mut t = target(selector, v["strict"].as_bool());
            t["all"] = json!(all);
            let r = c.page("queryHandles", t)?;
            let ids: Vec<u64> = r["handles"].as_array().map(|a| a.iter().filter_map(Value::as_u64).collect()).unwrap_or_default();
            if !all && ids.is_empty() {
                return Err(ProtoError::new(format!("Failed to find element matching selector \"{selector}\"")));
            }
            let n = ids.len() as u64;
            let mut handles: Vec<Value> = ids.iter().map(|id| json!({ "guid": c.handle_guid("element-handle", id) })).collect();
            let mut arg_value = v.get("arg").and_then(|a| a.get("value")).cloned().unwrap_or(json!({"v":"undefined"}));
            handles.extend(v.get("arg").and_then(|a| a.get("handles")).and_then(Value::as_array).into_iter().flatten().cloned());
            shift_handle_indexes_by(&mut arg_value, n);
            let first = if all { json!({ "a": (0..n).map(|i| json!({ "h": i })).collect::<Vec<_>>() }) } else { json!({ "h": 0 }) };
            let arg = json!({ "value": { "a": [first, arg_value] }, "handles": handles });
            let expr = v["expression"].as_str().unwrap_or("");
            let is_fn = v["isFunction"].as_bool().unwrap_or_else(|| looks_like_function(expr));
            let wrapped = if is_fn { format!("(__pwwvP) => ({expr})(__pwwvP[0], __pwwvP[1])") } else { format!("(__pwwvP) => ({expr})") };
            let r = evaluate(&c, &wrapped, Some(true), &arg, None, true);
            // The ids were made for this call alone; release them in both worlds.
            if !ids.is_empty() {
                let refs: Vec<Value> = ids.iter().map(|id| json!({ "e": id.to_string() })).collect();
                let _ = eval_main_args(&c, DISPOSE_MAIN.into(), Value::Array(refs).to_string());
                let _ = c.page("disposeHandle", json!({ "handles": ids }));
            }
            Ok(json!({ "value": r? }).to_string())
        }
        "queryCount" => {
            let v: Value = c.params()?;
            let r = c.page("query", json!({ "selector": v["selector"], "op": "count" }))?;
            value_reply(&r)
        }
        "querySelector" | "querySelectorAll" => {
            let v: Value = c.params()?;
            let all = m == "querySelectorAll";
            ensure_main(&c)?;
            let mut t = target(v["selector"].as_str().unwrap_or(""), v["strict"].as_bool());
            t["all"] = json!(all);
            let r = c.page("queryHandles", t)?;
            let guids: Vec<String> = r["handles"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_u64)
                .map(|id| {
                    let guid = c.handle_guid("element-handle", id);
                    c.send(model::create(&c.frame_guid(), "ElementHandle", &guid, r#"{"preview":"JSHandle@node"}"#));
                    guid
                })
                .collect();
            Ok(if all {
                json!({ "elements": guids.iter().map(|g| json!({ "guid": g })).collect::<Vec<_>>() }).to_string()
            } else {
                match guids.first() {
                    Some(g) => json!({ "element": { "guid": g } }).to_string(),
                    None => "{}".into(),
                }
            })
        }
        "waitForSelector" => {
            let v: Value = c.params()?;
            let mut t = target(v["selector"].as_str().unwrap_or(""), v["strict"].as_bool());
            let state = v["state"].as_str().unwrap_or("visible");
            t["state"] = json!(state);
            t["returnHandle"] = json!(!v["omitReturnValue"].as_bool().unwrap_or(false) && (state == "visible" || state == "attached"));
            if t["returnHandle"] == json!(true) {
                ensure_main(&c)?;
            }
            let r = c.page("waitForSelector", t)?;
            if let Some(h) = r.get("handle").and_then(Value::as_u64) {
                let guid = c.handle_guid("element-handle", h);
                let preview = r.get("preview").and_then(Value::as_str).unwrap_or("JSHandle@node");
                c.send(model::create(&c.frame_guid(), "ElementHandle", &guid, &format!(r#"{{"preview":{}}}"#, model::js(preview))));
                return Ok(format!(r#"{{"element":{{"guid":"{guid}"}}}}"#));
            }
            ok()
        }
        "waitForTimeout" => {
            let p: p::FrameWaitForTimeoutParams = c.params()?;
            std::thread::sleep(Duration::from_millis(p.wait_timeout.max(0.0) as u64));
            ok()
        }
        "waitForFunction" => {
            let v: Value = c.params()?;
            wait_for_function(&c, &v)
        }
        "evaluateExpression" => {
            let p: p::FrameEvaluateExpressionParams = c.params()?;
            let r = evaluate(&c, &p.expression, p.is_function, &p.arg, None, true)?;
            Ok(json!({ "value": r }).to_string())
        }
        "evaluateExpressionHandle" => {
            let p: p::FrameEvaluateExpressionHandleParams = c.params()?;
            let r = evaluate(&c, &p.expression, p.is_function, &p.arg, None, false)?;
            Ok(json!({ "handle": { "guid": create_handle(&c, &r) } }).to_string())
        }
        "title" => {
            let r = c.page("title", json!({}))?;
            value_reply(&r)
        }
        "content" => {
            let r = c.page("content", json!({}))?;
            value_reply(&r)
        }
        "setContent" => {
            let v: Value = c.params()?;
            c.page("setContent", json!({ "html": v["html"] }))?;
            // document.open() erased the main-world hand-off listener as well.
            set_main_ready(&c, 0);
            ok()
        }
        "expect" => expect(&c),
        "highlight" => ok(),
        "addStyleTag" | "addScriptTag" => {
            let v: Value = c.params()?;
            let body = if m == "addStyleTag" {
                "const a=JSON.parse(__pwwvArgs),s=document.createElement('style');s.textContent=a.c;\
                 (document.head||document.documentElement).appendChild(s);return null;"
            } else {
                "const a=JSON.parse(__pwwvArgs),s=document.createElement('script');if(a.t)s.type=a.t;s.textContent=a.c;\
                 (document.head||document.documentElement).appendChild(s);return null;"
            };
            if v.get("url").is_some_and(|u| u.is_string()) {
                return Err(ProtoError::unsupported("Frame", &format!("{m} with url")));
            }
            eval_main_args(&c, body.into(), json!({ "c": v["content"], "t": v["type"] }).to_string())?;
            ensure_main(&c)?;
            let r = c.page("lastElement", json!({}))?;
            let h = r.get("handle").and_then(Value::as_u64).unwrap_or(0);
            let guid = c.handle_guid("element-handle", h);
            c.send(model::create(&c.frame_guid(), "ElementHandle", &guid, r#"{"preview":"JSHandle@node"}"#));
            Ok(format!(r#"{{"element":{{"guid":"{guid}"}}}}"#))
        }
        _ => Err(ProtoError::unsupported("Frame", m)),
    }
}

fn navigate(c: &Ctx, wait_until: Option<&str>, what: &str, go: impl FnOnce(&dyn super::ui::Backend) + Send + 'static) -> Reply {
    let before = c.shared.state.lock().unwrap().nav_seq;
    c.shared.ui.run(go);
    let wait = wait_until.unwrap_or("load").to_string();
    let log = vec![what.to_string(), format!("  waiting until \"{wait}\"")];
    c.wait_until(|st| st.nav_seq > before || st.closed).map_err(|e| e.with_log(log.clone()))?;
    if let Some(err) = c.shared.state.lock().unwrap().last_nav_error.clone() {
        return Err(ProtoError::new(err).with_log(log));
    }
    match wait.as_str() {
        "commit" => {}
        "domcontentloaded" => c.wait_until(|st| st.dcl || st.closed).map_err(|e| e.with_log(log.clone()))?,
        _ => c.wait_until(|st| st.load || st.closed).map_err(|e| e.with_log(log.clone()))?,
    }
    if wait == "networkidle" {
        std::thread::sleep(Duration::from_millis(500));
    }
    ok()
}

/// `frame.goto` in a child frame: sets its location and waits for the frame's next document.
fn child_goto(c: &Ctx, url: &str, wait_until: Option<&str>) -> Reply {
    let n = c.frame;
    let before = c.shared.state.lock().unwrap().frame(n).map(|f| f.nav_seq).ok_or_else(|| ProtoError::new("Frame was detached"))?;
    eval_main_args(c, "location.href=JSON.parse(__pwwvArgs);return null;".into(), Value::String(url.to_string()).to_string())?;
    let log = vec![format!("navigating frame to \"{url}\"")];
    c.wait_until(move |st| st.closed || st.frame(n).is_none_or(|f| f.nav_seq > before)).map_err(|e| e.with_log(log.clone()))?;
    match wait_until.unwrap_or("load") {
        "commit" => {}
        "domcontentloaded" => {
            c.wait_until(move |st| st.closed || st.frame(n).is_none_or(|f| f.dcl)).map_err(|e| e.with_log(log.clone()))?
        }
        _ => c.wait_until(move |st| st.closed || st.frame(n).is_none_or(|f| f.load)).map_err(|e| e.with_log(log.clone()))?,
    }
    if c.shared.state.lock().unwrap().frame(n).is_none() {
        return Err(ProtoError::new("Frame was detached during navigation").with_log(log));
    }
    ok()
}

struct ClickOpts {
    button: MouseButton,
    count: u32,
    delay: f64,
    modifiers: u32,
    position: Option<(f64, f64)>,
    force: bool,
    trial: bool,
}

fn button(b: Option<&str>) -> MouseButton {
    match b {
        Some("right") => MouseButton::Right,
        Some("middle") => MouseButton::Middle,
        _ => MouseButton::Left,
    }
}

fn mods(list: &Option<Vec<String>>) -> u32 {
    let mut m = 0;
    for x in list.iter().flatten() {
        m |= match x.as_str() {
            "Alt" => modifiers::ALT,
            "Control" => modifiers::CONTROL,
            "Meta" => modifiers::META,
            "Shift" => modifiers::SHIFT,
            "ControlOrMeta" => {
                if cfg!(target_os = "macos") {
                    modifiers::META
                } else {
                    modifiers::CONTROL
                }
            }
            _ => 0,
        };
    }
    m
}

fn action_point(c: &Ctx, mut t: Value, position: Option<(f64, f64)>, force: bool, trial: bool) -> Result<(f64, f64), ProtoError> {
    t["force"] = json!(force);
    t["trial"] = json!(trial);
    if let Some((x, y)) = position {
        t["position"] = json!({ "x": x, "y": y });
    }
    let r = c.page("actionPoint", t)?;
    let (ox, oy) = if c.frame == 0 { (0.0, 0.0) } else { c.frame_offset()? };
    Ok((r["x"].as_f64().unwrap_or(0.0) + ox, r["y"].as_f64().unwrap_or(0.0) + oy))
}

fn click(c: &Ctx, t: Value, o: ClickOpts) -> Reply {
    let (x, y) = action_point(c, t, o.position, o.force, o.trial)?;
    if o.trial {
        return ok();
    }
    with_modifiers(c, o.modifiers, |c| {
        mouse_move(c, x, y, 1);
        for i in 1..=o.count {
            mouse_button(c, true, o.button, i);
            if o.delay > 0.0 {
                std::thread::sleep(Duration::from_millis(o.delay as u64));
            }
            mouse_button(c, false, o.button, i);
        }
    });
    settle(c);
    ok()
}

/// Presses extra modifiers around an action, as Playwright does for click({ modifiers }).
fn with_modifiers(c: &Ctx, extra: u32, f: impl FnOnce(&Ctx)) {
    let have = c.shared.input.lock().unwrap().modifiers;
    let add = extra & !have;
    let names = [(modifiers::ALT, "Alt"), (modifiers::CONTROL, "Control"), (modifiers::META, "Meta"), (modifiers::SHIFT, "Shift")];
    for (bit, n) in names {
        if add & bit != 0 {
            key_event(c, true, &key_def(n, false).unwrap());
        }
    }
    f(c);
    for (bit, n) in names.iter().rev() {
        if add & bit != 0 {
            key_event(c, false, &key_def(n, false).unwrap());
        }
    }
}

/// Waits for queued input to reach the page (one animation frame in the page).
/// One call to an in-page handler of the target frame, bounded by `ms`; None when it fails.
fn quick(c: &Ctx, method: &'static str, args: Value, ms: u64) -> Option<Value> {
    let body = args.to_string();
    let deadline = Some(Instant::now() + Duration::from_millis(ms));
    let r = if c.frame == 0 {
        c.shared.ui.call(deadline, move |b, reply| b.call(method, &body, reply))
    } else {
        let key = c.frame_key().ok()?;
        c.shared.ui.call(deadline, move |b, reply| b.frame_call(&key, method, &body, reply))
    };
    r.ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()).filter(|v| v.get("error").is_none())
}

/// Trusted keyups the target frame's document has seen, read before sending keys.
fn key_count(c: &Ctx) -> Option<u64> {
    quick(c, "keyCount", json!({}), 1000).and_then(|v| v["count"].as_u64())
}

/// Waits until the `sent` keyups after `base` reached the document. Some webviews (WebKitGTK) hold key
/// events in the app process, one in flight at a time, while scripts go straight to the page; without
/// this a following command could run before the last keys were typed.
fn wait_keys(c: &Ctx, base: Option<u64>, sent: u64) {
    if let Some(base) = base
        && sent > 0
    {
        let _ = quick(c, "waitKeys", json!({ "until": base + sent, "timeout": 1000 }), 2000);
    }
}

fn settle(c: &Ctx) {
    let deadline = Some(Instant::now() + Duration::from_millis(1000));
    let _ = c.shared.ui.call(deadline, |b, reply| b.call("raf", "{}", reply));
    // Input reaches a child frame's document on its own schedule: wait for a frame there too.
    if c.frame != 0
        && let Ok(key) = c.frame_key()
    {
        let _ = c.shared.ui.call(deadline, move |b, reply| b.frame_call(&key, "raf", "{}", reply));
    }
}

fn mouse_move(c: &Ctx, x: f64, y: f64, steps: u32) {
    let (fx, fy, m) = {
        let s = c.shared.input.lock().unwrap();
        (s.x, s.y, s.modifiers)
    };
    let steps = steps.max(1);
    for i in 1..=steps {
        let t = i as f64 / steps as f64;
        let (px, py) = (fx + (x - fx) * t, fy + (y - fy) * t);
        c.shared.ui.run(move |b| b.input(InputEvent::MouseMove { x: px, y: py, modifiers: m }));
    }
    let mut s = c.shared.input.lock().unwrap();
    s.x = x;
    s.y = y;
}

fn mouse_button(c: &Ctx, down: bool, button: MouseButton, click_count: u32) {
    let (x, y, m) = {
        let mut s = c.shared.input.lock().unwrap();
        if down {
            s.buttons.push(button);
        } else {
            s.buttons.retain(|b| *b != button);
        }
        (s.x, s.y, s.modifiers)
    };
    c.shared.ui.run(move |b| {
        b.input(if down {
            InputEvent::MouseDown { x, y, button, click_count, modifiers: m }
        } else {
            InputEvent::MouseUp { x, y, button, click_count, modifiers: m }
        })
    });
}

fn key_event(c: &Ctx, down: bool, k: &KeyDef) {
    let m = {
        let mut s = c.shared.input.lock().unwrap();
        if k.modifier != 0 {
            if down {
                s.modifiers |= k.modifier;
            } else {
                s.modifiers &= !k.modifier;
            }
        }
        s.modifiers
    };
    let k = k.clone();
    c.shared.ui.run(move |b| {
        b.input(if down { InputEvent::KeyDown { key: k, modifiers: m } } else { InputEvent::KeyUp { key: k, modifiers: m } })
    });
}

fn resolve_key(c: &Ctx, name: &str) -> Result<KeyDef, ProtoError> {
    let shift = c.shared.input.lock().unwrap().modifiers & modifiers::SHIFT != 0;
    key_def(name, shift).ok_or_else(|| ProtoError::new(format!("Unknown key: \"{name}\"")))
}

fn press(c: &Ctx, combo: &str, delay: f64) -> Result<(), ProtoError> {
    let parts = split_combo(combo);
    let base = key_count(c);
    let mut defs = Vec::new();
    for (i, name) in parts.iter().enumerate() {
        let d = resolve_key(c, name)?;
        if i + 1 < parts.len() {
            key_event(c, true, &d);
        }
        defs.push(d);
    }
    let main = defs.last().cloned().ok_or_else(|| ProtoError::new("Empty key"))?;
    let main = resolve_key(c, parts.last().unwrap()).unwrap_or(main);
    key_event(c, true, &main);
    if delay > 0.0 {
        std::thread::sleep(Duration::from_millis(delay as u64));
    }
    key_event(c, false, &main);
    for d in defs[..defs.len() - 1].iter().rev() {
        key_event(c, false, d);
    }
    wait_keys(c, base, defs.len() as u64);
    settle(c);
    Ok(())
}

fn type_text(c: &Ctx, text: &str, delay: f64) -> Result<(), ProtoError> {
    let base = key_count(c);
    for ch in text.chars() {
        let name = match ch {
            '\n' | '\r' => "Enter".to_string(),
            c => c.to_string(),
        };
        let d = key_def(&name, false).unwrap_or(KeyDef { key: name.clone(), text: Some(name.clone()), modifier: 0 });
        key_event(c, true, &d);
        key_event(c, false, &d);
        if delay > 0.0 {
            std::thread::sleep(Duration::from_millis(delay as u64));
        }
    }
    wait_keys(c, base, text.chars().count() as u64);
    settle(c);
    Ok(())
}

fn set_checked(c: &Ctx, t: Value, want: bool, position: Option<(f64, f64)>, force: bool, trial: bool) -> Reply {
    let state = c.page("checkedState", t.clone())?;
    if state["checked"].as_bool() == Some(want) {
        return ok();
    }
    click(c, t.clone(), ClickOpts { button: MouseButton::Left, count: 1, delay: 0.0, modifiers: 0, position, force, trial })?;
    if trial {
        return ok();
    }
    let after = c.page("checkedState", t)?;
    if after["checked"].as_bool() != Some(want) {
        return Err(ProtoError::new("Clicking the checkbox did not change its state"));
    }
    ok()
}

fn input_files(core: &Core, v: &Value) -> Result<Value, ProtoError> {
    if let Some(p) = v.get("payloads").and_then(Value::as_array) {
        return Ok(Value::Array(p.clone()));
    }
    if v.get("directoryStream").is_some_and(|d| !d.is_null()) || v.get("localDirectory").is_some_and(|d| !d.is_null()) {
        return Err(ProtoError::unsupported("Frame", "setInputFiles with a directory"));
    }
    let mut paths: Vec<(std::path::PathBuf, bool)> = Vec::new();
    for p in v.get("localPaths").and_then(Value::as_array).into_iter().flatten() {
        paths.push((p.as_str().unwrap_or("").into(), false));
    }
    for s in v.get("streams").and_then(Value::as_array).into_iter().flatten() {
        let guid = s["guid"].as_str().unwrap_or("");
        let path = core.temp_files.lock().unwrap().remove(guid).ok_or_else(ProtoError::closed)?;
        paths.push((path, true));
    }
    let mut out = Vec::new();
    for (path, temp) in paths {
        let bytes = std::fs::read(&path).map_err(|e| ProtoError::new(format!("cannot read {}: {e}", path.display())))?;
        let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if temp {
            let _ = std::fs::remove_file(&path);
            if let Some(dir) = path.parent() {
                let _ = std::fs::remove_dir(dir);
            }
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_string();
        let mut f =
            json!({ "name": name, "mimeType": mime_type(&name), "buffer": base64::engine::general_purpose::STANDARD.encode(bytes) });
        if let Some(ms) = modified.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()) {
            f["lastModifiedMs"] = json!(ms.as_millis() as u64);
        }
        out.push(f);
    }
    Ok(Value::Array(out))
}

/// The MIME type browsers give common file extensions; empty when unknown, as in a browser.
fn mime_type(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "txt" => "text/plain",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "csv" => "text/csv",
        "js" | "mjs" => "text/javascript",
        "json" => "application/json",
        "xml" => "application/xml",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => "",
    }
}

fn expect(c: &Ctx) -> Reply {
    let v: Value = c.params()?;
    let mut args = v.clone();
    args["expectedValue"] = v.get("expectedValue").and_then(|a| a.get("value")).cloned().unwrap_or(Value::Null);
    let r = c.page("expect", args)?;
    let matched = r["matches"].as_bool().unwrap_or(false);
    let is_not = v["isNot"].as_bool().unwrap_or(false);
    if matched != is_not {
        return ok();
    }
    let mut details = json!({ "timedOut": r["timedOut"].as_bool().unwrap_or(true) });
    if let Some(rv) = r.get("received") {
        details["received"] = json!({ "value": rv });
    }
    if let Some(msg) = r.get("customErrorMessage") {
        details["customErrorMessage"] = msg.clone();
    }
    let log: Vec<String> = r["log"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    Err(ProtoError {
        name: "Error",
        message: r["error"].as_str().unwrap_or("Expect failed").to_string(),
        details: Some(details.to_string()),
        log,
    })
}

fn wait_for_function(c: &Ctx, v: &Value) -> Reply {
    let expr = v["expression"].as_str().unwrap_or("");
    let is_fn = v["isFunction"].as_bool();
    let arg = v.get("arg").cloned().unwrap_or(json!({"value":{"v":"undefined"},"handles":[]}));
    let polling = v["pollingInterval"].as_f64().unwrap_or(100.0).max(16.0);
    loop {
        let r = evaluate(c, expr, is_fn, &arg, None, false)?;
        if truthy(&r) {
            return Ok(json!({ "handle": { "guid": create_handle(c, &r) } }).to_string());
        }
        if c.expired() {
            return Err(c.timeout_error());
        }
        std::thread::sleep(Duration::from_millis(polling as u64));
    }
}

fn truthy(r: &Value) -> bool {
    let v = r.get("value").unwrap_or(r);
    if let Some(b) = v.get("b") {
        return b.as_bool().unwrap_or(false);
    }
    if let Some(n) = v.get("n") {
        return n.as_f64().is_some_and(|n| n != 0.0);
    }
    if let Some(s) = v.get("s") {
        return s.as_str().is_some_and(|s| !s.is_empty());
    }
    if let Some(x) = v.get("v") {
        return !matches!(x.as_str(), Some("null" | "undefined" | "NaN" | "-0"));
    }
    v.get("h").is_some() || v.get("o").is_some() || v.get("a").is_some() || v.get("d").is_some()
}

// ---------------------------------------------------------------- evaluate and handles

/// Evaluates in the page's main world. Returns the serialized value (by value), or
/// \`{"h":id,"preview":..,"element":bool,"value":..}\` when \`by_value\` is false.
fn evaluate(
    c: &Ctx,
    expression: &str,
    is_function: Option<bool>,
    arg: &Value,
    this_handle: Option<&str>,
    by_value: bool,
) -> Result<Value, ProtoError> {
    let handles: Vec<String> = arg
        .get("handles")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|h| h.get("guid").and_then(Value::as_str).map(str::to_string)).collect())
        .unwrap_or_default();
    let ids: Vec<Value> = handles.iter().map(|g| handle_ref(g)).collect();
    let value = arg.get("value").cloned().unwrap_or(json!({"v":"undefined"}));
    let is_fn = is_function.unwrap_or_else(|| looks_like_function(expression));
    let this = this_handle.map(handle_ref).unwrap_or(Value::Null);
    // The source depends only on the expression; values and handle ids travel in `__pwwvArgs`, so
    // the engine compiles each expression once instead of keeping a new function for every call.
    let f = if is_fn {
        format!(
            "async (__pwwvA)=>{{const __pwwvF=(\n{expression}\n);return typeof __pwwvF==='function'?await __pwwvF.apply(null,__pwwvA):__pwwvF}}"
        )
    } else {
        format!("async ()=>(0,eval)({})", model::js(expression))
    };
    let body = format!(
        "const __pwwvM=globalThis.__pwwvMain;if(!__pwwvM)return \"\\u0001pwwv:nomain\";\
         const __pwwvP=JSON.parse(__pwwvArgs);return await __pwwvM.run({f},__pwwvP.v,__pwwvP.i,__pwwvP.t,__pwwvP.b);"
    );
    let args = json!({ "v": value, "i": ids, "t": this, "b": by_value }).to_string();
    let mut s = eval_main_args(c, body.clone(), args.clone())?;
    if s == "\u{1}pwwv:nomain" {
        set_main_ready(c, 0);
        ensure_main(c)?;
        s = eval_main_args(c, body, args)?;
    }
    let v: Value = serde_json::from_str(&s).map_err(|e| ProtoError::new(format!("bad evaluate result: {e}")))?;
    if let Some(err) = v.get("error") {
        let message = err.get("message").and_then(Value::as_str).unwrap_or("Error").to_string();
        let name = err.get("name").and_then(Value::as_str).unwrap_or("Error").to_string();
        let stack = err.get("stack").and_then(Value::as_str).unwrap_or("").to_string();
        // JavaScriptCore stacks do not repeat the message, so it is prepended as V8 does.
        let head = format!("{name}: {message}");
        return Err(ProtoError::new(if stack.is_empty() || stack.starts_with(&head) {
            if stack.is_empty() { head } else { stack }
        } else {
            format!("{head}\n{stack}")
        }));
    }
    Ok(v)
}

fn looks_like_function(e: &str) -> bool {
    let t = e.trim_start();
    t.starts_with("function") || t.starts_with("async ") || t.starts_with('(') && t.contains("=>") || {
        let head: String = t.chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$').collect();
        !head.is_empty() && t[head.len()..].trim_start().starts_with("=>")
    }
}

/// Installs the main-world helper and its element hand-off listener before the isolated world shares
/// an element; an element registered before that would never reach the main world. Cached per document.
fn ensure_main(c: &Ctx) -> Result<(), ProtoError> {
    let seq = {
        let st = c.shared.state.lock().unwrap();
        let (ready, seq) = if c.frame == 0 {
            (st.main_ready, st.nav_seq)
        } else {
            let f = st.frame(c.frame).ok_or_else(|| ProtoError::new("Frame was detached"))?;
            (f.main_ready, f.nav_seq)
        };
        if ready == seq + 1 {
            return Ok(());
        }
        seq
    };
    eval_main(c, format!("if(!globalThis.__pwwvMain){{{MAIN_WORLD}\n}}globalThis.__pwwvMain.listen();return null;"))?;
    set_main_ready(c, seq + 1);
    Ok(())
}

/// Records whether the main-world helper is installed in the command's frame (see `ensure_main`).
fn set_main_ready(c: &Ctx, v: u64) {
    let mut st = c.shared.state.lock().unwrap();
    if c.frame == 0 {
        st.main_ready = v;
    } else if let Some(f) = st.frames.iter_mut().find(|f| f.n == c.frame) {
        f.main_ready = v;
    }
}

fn eval_main(c: &Ctx, body: String) -> Result<String, ProtoError> {
    eval_main_args(c, body, "null".into())
}

fn eval_main_args(c: &Ctx, body: String, args: String) -> Result<String, ProtoError> {
    let grace = c.deadline.map(|d| d + Duration::from_millis(2000));
    if c.frame != 0 {
        let key = c.frame_key()?;
        return main_result(c, c.shared.ui.call(grace, move |b, reply| b.frame_eval(&key, body, args, reply)));
    }
    main_result(c, c.shared.ui.call(grace, move |b, reply| b.eval_main_args(body, args, reply)))
}

fn main_result(c: &Ctx, r: Result<String, CallError>) -> Result<String, ProtoError> {
    match r {
        Ok(s) => Ok(s),
        Err(CallError::Timeout) => Err(c.timeout_error()),
        Err(CallError::Gone) => Err(ProtoError::closed()),
        Err(CallError::Failed(e)) if is_navigation(&e) => {
            Err(ProtoError::new("Execution context was destroyed, most likely because of a navigation"))
        }
        Err(CallError::Failed(e)) => Err(ProtoError::new(e)),
    }
}

/// Main-world reference for a handle guid: \`{"m":id}\` for JS handles, \`{"e":id}\` for element handles.
fn handle_ref(guid: &str) -> Value {
    let id = model::local_id(guid);
    if guid.starts_with("element-handle@") { json!({ "e": id }) } else { json!({ "m": id }) }
}

fn create_handle(c: &Ctx, r: &Value) -> String {
    let id = r.get("h").map(|h| h.to_string()).unwrap_or_else(|| "0".into());
    let preview = r.get("preview").and_then(Value::as_str).unwrap_or("JSHandle");
    let is_el = r.get("element").and_then(Value::as_bool).unwrap_or(false);
    let (ty, guid) = if is_el {
        let eid = r.get("eid").map(|h| h.to_string()).unwrap_or(id.clone());
        ("ElementHandle", c.handle_guid("element-handle", eid))
    } else {
        ("JSHandle", c.handle_guid("handle", id))
    };
    c.send(model::create(&c.frame_guid(), ty, &guid, &format!(r#"{{"preview":{}}}"#, model::js(preview))));
    guid
}

pub fn js_handle(shared: &Arc<Shared>, conn: &ConnHandle, msg: &Incoming, m: &str) -> Reply {
    let c = Ctx::new(shared, conn, msg);
    let guid = msg.guid.clone();
    let is_el = guid.starts_with("element-handle@");
    match m {
        "dispose" => {
            let r = handle_ref(&guid);
            let _ = eval_main_args(&c, DISPOSE_MAIN.into(), json!([r]).to_string());
            if is_el {
                let _ = c.page("disposeHandle", handle_target(&guid));
            }
            c.send(model::dispose(&guid));
            ok()
        }
        "jsonValue" => {
            let r = evaluate(&c, "(x) => x", Some(true), &json!({"value":{"h":0},"handles":[{"guid":guid}]}), None, true)?;
            Ok(json!({ "value": r }).to_string())
        }
        "evaluateExpression" | "evaluateExpressionHandle" => {
            let v: Value = c.params()?;
            let mut handles = vec![json!({ "guid": guid })];
            let mut arg_value = v.get("arg").and_then(|a| a.get("value")).cloned().unwrap_or(json!({"v":"undefined"}));
            for h in v.get("arg").and_then(|a| a.get("handles")).and_then(Value::as_array).into_iter().flatten() {
                handles.push(h.clone());
            }
            shift_handle_indexes(&mut arg_value);
            let arg = json!({ "value": { "a": [ { "h": 0 }, arg_value ] }, "handles": handles });
            let expr = v["expression"].as_str().unwrap_or("");
            let is_fn = v["isFunction"].as_bool().unwrap_or_else(|| looks_like_function(expr));
            let wrapped = if is_fn { format!("(__pwwvP) => ({expr})(__pwwvP[0], __pwwvP[1])") } else { format!("(__pwwvP) => ({expr})") };
            let by_value = m == "evaluateExpression";
            let r = evaluate(&c, &wrapped, Some(true), &arg, None, by_value)?;
            if by_value {
                Ok(json!({ "value": r }).to_string())
            } else {
                Ok(json!({ "handle": { "guid": create_handle(&c, &r) } }).to_string())
            }
        }
        "getPropertyList" => Ok(r#"{"properties":[]}"#.into()),
        "screenshot" if is_el => {
            let r = c.page("boundingBox", handle_target(&guid))?;
            let (ox, oy) = if c.frame == 0 { (0.0, 0.0) } else { c.frame_offset()? };
            let clip = [
                r["x"].as_f64().unwrap_or(0.0) + ox,
                r["y"].as_f64().unwrap_or(0.0) + oy,
                r["width"].as_f64().unwrap_or(0.0),
                r["height"].as_f64().unwrap_or(0.0),
            ];
            screenshot(&c, false, Some(clip))
        }
        "boundingBox" if is_el => {
            let r = c.page("boundingBox", handle_target(&guid))?;
            if r.get("x").is_none() {
                return ok();
            }
            let (ox, oy) = if c.frame == 0 { (0.0, 0.0) } else { c.frame_offset()? };
            let (x, y) = (r["x"].as_f64().unwrap_or(0.0) + ox, r["y"].as_f64().unwrap_or(0.0) + oy);
            Ok(json!({ "value": { "x": x, "y": y, "width": r["width"], "height": r["height"] } }).to_string())
        }
        "click" | "dblclick" | "hover" | "tap" if is_el => {
            let v: Value = c.params()?;
            let count = if m == "dblclick" { 2 } else { v["clickCount"].as_u64().unwrap_or(1) as u32 };
            let pos = v.get("position").and_then(|p| Some((p.get("x")?.as_f64()?, p.get("y")?.as_f64()?)));
            if m == "hover" {
                let pt = action_point(&c, handle_target(&guid), pos, v["force"].as_bool().unwrap_or(false), false)?;
                mouse_move(&c, pt.0, pt.1, 1);
                return ok();
            }
            click(
                &c,
                handle_target(&guid),
                ClickOpts {
                    button: button(v["button"].as_str()),
                    count,
                    delay: v["delay"].as_f64().unwrap_or(0.0),
                    modifiers: 0,
                    position: pos,
                    force: v["force"].as_bool().unwrap_or(false),
                    trial: v["trial"].as_bool().unwrap_or(false),
                },
            )
        }
        "fill" if is_el => {
            let v: Value = c.params()?;
            let mut t = handle_target(&guid);
            t["value"] = v["value"].clone();
            c.page("fill", t)?;
            ok()
        }
        "focus" | "scrollIntoViewIfNeeded" if is_el => {
            c.page("focus", {
                let mut t = handle_target(&guid);
                t["scrollOnly"] = json!(m != "focus");
                t
            })?;
            ok()
        }
        "textContent" | "innerText" | "innerHTML" | "getAttribute" | "inputValue" | "isVisible" | "isHidden" | "isEnabled"
        | "isDisabled" | "isEditable" | "isChecked"
            if is_el =>
        {
            let v: Value = c.params()?;
            let mut t = handle_target(&guid);
            t["op"] = json!(m);
            t["name"] = v.get("name").cloned().unwrap_or(Value::Null);
            let r = c.page("query", t)?;
            if (m == "textContent" || m == "getAttribute") && r.get("value").is_none_or(Value::is_null) {
                return ok();
            }
            value_reply(&r)
        }
        _ => Err(ProtoError::unsupported(if is_el { "ElementHandle" } else { "JSHandle" }, m)),
    }
}

/// Shifts every \`{"h":n}\` index in a serialized value by one (the handle itself takes index 0).
fn shift_handle_indexes(v: &mut Value) {
    shift_handle_indexes_by(v, 1)
}

fn shift_handle_indexes_by(v: &mut Value, by: u64) {
    match v {
        Value::Object(o) => {
            if let Some(Value::Number(n)) = o.get("h")
                && let Some(i) = n.as_u64()
            {
                o.insert("h".into(), json!(i + by));
                return;
            }
            for (_, x) in o.iter_mut() {
                shift_handle_indexes_by(x, by);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| shift_handle_indexes_by(x, by)),
        _ => {}
    }
}

// ---------------------------------------------------------------- Page

pub fn page(shared: &Arc<Shared>, conn: &ConnHandle, msg: &Incoming, m: &str) -> Reply {
    let c = Ctx::new(shared, conn, msg);
    match m {
        "screenshot" => {
            let v: Value = c.params()?;
            if v["type"].as_str().is_some_and(|t| t != "png") {
                return Err(ProtoError::new(format!(
                    "screenshot type \"{}\" is not supported on {} by playwright-webview; use png",
                    v["type"].as_str().unwrap_or(""),
                    super::handlers::platform()
                )));
            }
            let clip = v
                .get("clip")
                .and_then(|r| Some([r.get("x")?.as_f64()?, r.get("y")?.as_f64()?, r.get("width")?.as_f64()?, r.get("height")?.as_f64()?]));
            screenshot(&c, v["fullPage"].as_bool().unwrap_or(false), clip)
        }
        "reload" => {
            let v: Value = c.params()?;
            navigate(&c, v["waitUntil"].as_str(), "reloading", |b| b.reload())
        }
        "goBack" | "goForward" => {
            let v: Value = c.params()?;
            let delta = if m == "goBack" { -1 } else { 1 };
            let can = c.shared.ui.get(move |b| b.history(0) || true).unwrap_or(false);
            let _ = can;
            let before = c.shared.state.lock().unwrap().nav_seq;
            let moved = c.shared.ui.get(move |b| b.history(delta)).unwrap_or(false);
            if !moved {
                return ok();
            }
            c.wait_until(|st| st.nav_seq > before || st.closed)?;
            match v["waitUntil"].as_str().unwrap_or("load") {
                "commit" => {}
                "domcontentloaded" => c.wait_until(|st| st.dcl)?,
                _ => c.wait_until(|st| st.load)?,
            }
            ok()
        }
        "keyboardDown" | "keyboardUp" => {
            let v: Value = c.params()?;
            let d = resolve_key(&c, v["key"].as_str().unwrap_or(""))?;
            let up = m == "keyboardUp";
            let base = if up { key_count(&c) } else { None };
            key_event(&c, !up, &d);
            wait_keys(&c, base, 1);
            settle(&c);
            ok()
        }
        "keyboardPress" => {
            let v: Value = c.params()?;
            press(&c, v["key"].as_str().unwrap_or(""), v["delay"].as_f64().unwrap_or(0.0))?;
            ok()
        }
        "keyboardType" => {
            let v: Value = c.params()?;
            type_text(&c, v["text"].as_str().unwrap_or(""), v["delay"].as_f64().unwrap_or(0.0))?;
            ok()
        }
        "keyboardInsertText" => {
            let v: Value = c.params()?;
            c.page("insertText", json!({ "text": v["text"] }))?;
            ok()
        }
        "mouseMove" => {
            let v: Value = c.params()?;
            mouse_move(&c, v["x"].as_f64().unwrap_or(0.0), v["y"].as_f64().unwrap_or(0.0), v["steps"].as_u64().unwrap_or(1) as u32);
            settle(&c);
            ok()
        }
        "mouseDown" | "mouseUp" => {
            let v: Value = c.params()?;
            mouse_button(&c, m == "mouseDown", button(v["button"].as_str()), v["clickCount"].as_u64().unwrap_or(1) as u32);
            settle(&c);
            ok()
        }
        "mouseClick" => {
            let v: Value = c.params()?;
            let (x, y) = (v["x"].as_f64().unwrap_or(0.0), v["y"].as_f64().unwrap_or(0.0));
            let b = button(v["button"].as_str());
            let count = v["clickCount"].as_u64().unwrap_or(1) as u32;
            let delay = v["delay"].as_f64().unwrap_or(0.0);
            mouse_move(&c, x, y, 1);
            for i in 1..=count {
                mouse_button(&c, true, b, i);
                if delay > 0.0 {
                    std::thread::sleep(Duration::from_millis(delay as u64));
                }
                mouse_button(&c, false, b, i);
            }
            settle(&c);
            ok()
        }
        "mouseWheel" => {
            let v: Value = c.params()?;
            let (x, y, md) = {
                let s = c.shared.input.lock().unwrap();
                (s.x, s.y, s.modifiers)
            };
            let (dx, dy) = (v["deltaX"].as_f64().unwrap_or(0.0), v["deltaY"].as_f64().unwrap_or(0.0));
            c.shared.ui.run(move |b| b.input(InputEvent::Wheel { x, y, dx, dy, modifiers: md }));
            settle(&c);
            ok()
        }
        "setViewportSize" => {
            let v: Value = c.params()?;
            let w = v["viewportSize"]["width"].as_i64().unwrap_or(800) as i32;
            let h = v["viewportSize"]["height"].as_i64().unwrap_or(600) as i32;
            c.shared.ui.run(move |b| b.set_viewport(w, h));
            c.shared.state.lock().unwrap().viewport = (w, h);
            settle(&c);
            ok()
        }
        "close" => {
            c.shared.ui.run(|b| b.close());
            ok()
        }
        "addInitScript" => add_init_script(shared, conn, msg),
        "exposeBinding" => super::context::expose_binding(&c.shared.core, conn, msg, Some(c.shared)),
        "setNetworkInterceptionPatterns" => super::context::set_page_patterns(c.shared, msg),
        "bringToFront" => {
            c.shared.ui.run(|b| b.bring_to_front());
            ok()
        }
        "requestGC" | "updateSubscription" => ok(),
        "setDefaultTimeoutNoReply" | "setDefaultNavigationTimeoutNoReply" => ok(),
        _ => Err(ProtoError::unsupported("Page", m)),
    }
}

fn screenshot(c: &Ctx, full: bool, clip: Option<[f64; 4]>) -> Reply {
    let png = match c.shared.ui.call(c.deadline, move |b, reply| b.screenshot(full, clip, reply)) {
        Ok(p) => p,
        Err(CallError::Timeout) => return Err(c.timeout_error()),
        Err(CallError::Failed(e)) => return Err(ProtoError::new(e)),
        Err(CallError::Gone) => return Err(ProtoError::closed()),
    };
    let mut out = String::with_capacity(png.len() * 4 / 3 + 24);
    out.push_str(r#"{"binary":""#);
    base64::engine::general_purpose::STANDARD.encode_string(&png, &mut out);
    out.push_str("\"}");
    Ok(out)
}

pub fn add_init_script(shared: &Arc<Shared>, conn: &ConnHandle, msg: &Incoming) -> Reply {
    let v: Value = serde_json::from_str(msg.params()).unwrap_or(Value::Null);
    let src = v["source"].as_str().unwrap_or("").to_string();
    let id = shared.core.next_id.fetch_add(1, Ordering::Relaxed);
    shared.ui.run(move |b| b.add_init_script(id, &src));
    let guid = format!("disposable@{id}");
    conn.send(model::create(&msg.guid, "Disposable", &guid, "{}").into_bytes());
    Ok(format!(r#"{{"disposable":{{"guid":{}}}}}"#, model::js(&guid)))
}

pub fn dispose_init_script(core: &Arc<Core>, conn: &ConnHandle, msg: &Incoming) -> Reply {
    if let Some(id) = msg.guid.strip_prefix("disposable@").and_then(|s| s.parse::<u64>().ok()) {
        core.context.lock().unwrap().remove_script(id);
        for p in core.pages.lock().unwrap().iter() {
            p.ui.run(move |b| b.remove_init_script(id));
        }
    }
    conn.send(model::dispose(&msg.guid).into_bytes());
    ok()
}

/// BrowserContext.createTempFiles: a remote client uploads local files through one WritableStream
/// per file before calling setInputFiles with those streams.
pub fn create_temp_files(core: &Arc<Core>, conn: &ConnHandle, msg: &Incoming) -> Reply {
    let v: Value = serde_json::from_str(msg.params()).unwrap_or(Value::Null);
    if v.get("rootDirName").is_some_and(|r| !r.is_null()) {
        return Err(ProtoError::unsupported("BrowserContext", "createTempFiles for a directory"));
    }
    let dir = std::env::temp_dir().join(format!("pwwv-{}-{}", std::process::id(), core.next_id.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&dir).map_err(|e| ProtoError::new(format!("cannot create {}: {e}", dir.display())))?;
    let mut streams = Vec::new();
    for item in v["items"].as_array().into_iter().flatten() {
        let name = item["name"].as_str().unwrap_or("file");
        let name = std::path::Path::new(name).file_name().and_then(|n| n.to_str()).unwrap_or("file");
        let path = dir.join(name);
        let file = std::fs::File::create(&path).map_err(|e| ProtoError::new(format!("cannot create {}: {e}", path.display())))?;
        if let Some(ms) = item["lastModifiedMs"].as_f64() {
            let _ = file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms.max(0.0) as u64));
        }
        let guid = format!("writable-stream@{}", core.next_id.fetch_add(1, Ordering::Relaxed));
        conn.send(model::create(model::CONTEXT, "WritableStream", &guid, "{}").into_bytes());
        core.temp_files.lock().unwrap().insert(guid.clone(), path);
        streams.push(json!({ "guid": guid }));
    }
    Ok(json!({ "writableStreams": streams }).to_string())
}

pub fn writable_stream(core: &Arc<Core>, msg: &Incoming, m: &str) -> Reply {
    use std::io::Write;
    let path = core.temp_files.lock().unwrap().get(&msg.guid).cloned().ok_or_else(ProtoError::closed)?;
    match m {
        "write" => {
            let v: Value = serde_json::from_str(msg.params()).unwrap_or(Value::Null);
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(v["binary"].as_str().unwrap_or(""))
                .map_err(|e| ProtoError::new(format!("bad stream chunk: {e}")))?;
            let mut f = std::fs::OpenOptions::new().append(true).open(&path).map_err(|e| ProtoError::new(e.to_string()))?;
            f.write_all(&bytes).map_err(|e| ProtoError::new(e.to_string()))?;
            Ok(String::new())
        }
        "close" => Ok(String::new()),
        _ => Err(ProtoError::unsupported("WritableStream", m)),
    }
}

pub fn dialog(shared: &Arc<Shared>, msg: &Incoming, m: &str) -> Reply {
    let v: Value = serde_json::from_str(msg.params()).unwrap_or(Value::Null);
    let accept = m == "accept";
    let text = v["promptText"].as_str().map(str::to_string);
    match m {
        "accept" | "dismiss" => {
            shared.ui.run(move |b| b.answer_dialog(accept, text));
            shared.state.lock().unwrap().dialogs.pop_front();
            Ok("{}".into())
        }
        _ => Err(ProtoError::unsupported("Dialog", m)),
    }
}

/// Evaluates a function in a page's main world for the agent itself (binding results, routes), with a
/// serialized argument. Returns the serialized result.
pub fn eval_internal(
    shared: &Arc<Shared>,
    conn: &ConnHandle,
    function: &str,
    arg_value: Value,
    timeout_ms: f64,
) -> Result<Value, ProtoError> {
    let msg = Incoming {
        id: None,
        guid: String::new(),
        method: String::new(),
        params: None,
        metadata: Some(Metadata { timeout: Some(timeout_ms) }),
    };
    let c = Ctx::new(shared, conn, &msg);
    evaluate(&c, function, Some(true), &json!({ "value": arg_value, "handles": [] }), None, true)
}

/// Main-world helper: evaluation, value serialization (Playwright's SerializedValue format) and
/// JS handles. Kept small because it is sent with each evaluate call until installed.
const MAIN_WORLD: &str = include_str!("main_world.js");
/// Releases main-world references; `__pwwvArgs` is a JSON array of `{"e":id}` / `{"m":id}`.
const DISPOSE_MAIN: &str = "const M=globalThis.__pwwvMain;if(M)for(const r of JSON.parse(__pwwvArgs))M.dispose(r);return null;";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_functions() {
        assert!(looks_like_function("() => 1"));
        assert!(looks_like_function("async () => 1"));
        assert!(looks_like_function("x => x"));
        assert!(looks_like_function("function f() {}"));
        assert!(!looks_like_function("1 + 2"));
        assert!(!looks_like_function("document.title"));
    }

    #[test]
    fn truthiness() {
        assert!(truthy(&json!({"b": true})));
        assert!(!truthy(&json!({"v": "null"})));
        assert!(truthy(&json!({"value": {"n": 2}})));
        assert!(!truthy(&json!({"s": ""})));
    }

    #[test]
    fn shifts_handles() {
        let mut v = json!({"a": [{"h": 0}, {"o": [{"k": "x", "v": {"h": 1}}]}]});
        shift_handle_indexes(&mut v);
        assert_eq!(v, json!({"a": [{"h": 1}, {"o": [{"k": "x", "v": {"h": 2}}]}]}));
    }

    #[test]
    fn modifiers_parse() {
        assert_eq!(mods(&Some(vec!["Shift".into(), "Alt".into()])), modifiers::SHIFT | modifiers::ALT);
        assert_eq!(mods(&None), 0);
    }
}
