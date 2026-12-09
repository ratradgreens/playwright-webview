//! BrowserContext commands and context-wide state: init scripts for every page, `newPage`, bindings
//! (`exposeBinding` / `exposeFunction`) and the events pages post for them.

use super::conn::{ConnHandle, Incoming};
use super::handlers::{ProtoError, Reply};
use super::{Core, Shared, model, page};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct ContextState {
    /// Context init scripts and binding stubs, applied to every page and every new document.
    scripts: Vec<(u64, String)>,
    /// Binding calls waiting for the client: binding-call guid -> (page id, call id in the page).
    binding_calls: HashMap<String, (u64, u64)>,
}

impl ContextState {
    pub fn page_scripts(&self) -> Vec<(u64, String)> {
        self.scripts.clone()
    }

    pub fn remove_script(&mut self, id: u64) {
        self.scripts.retain(|(x, _)| *x != id);
    }
}

pub fn command(core: &Arc<Core>, conn: &ConnHandle, msg: &Incoming, m: &str) -> Reply {
    match m {
        "addInitScript" => {
            let v: Value = serde_json::from_str(msg.params()).unwrap_or(Value::Null);
            let src = v["source"].as_str().unwrap_or("").to_string();
            Ok(add_context_script(core, conn, src))
        }
        "exposeBinding" => expose_binding(core, conn, msg, None),
        "newPage" => new_page(core, msg),
        "createTempFiles" => page::create_temp_files(core, conn, msg),
        "close" => Ok("{}".into()),
        "setDefaultTimeoutNoReply" | "setDefaultNavigationTimeoutNoReply" => Ok("{}".into()),
        "updateSubscription" | "setWebSocketInterceptionPatterns" => Ok("{}".into()),
        "pause" | "enableRecorder" | "disableRecorder" => Ok("{}".into()),
        _ => Err(ProtoError::unsupported("BrowserContext", m)),
    }
}

/// Adds a document-start script to every page (now and future) and returns the Disposable reply.
fn add_context_script(core: &Arc<Core>, conn: &ConnHandle, src: String) -> String {
    let id = core.next_id.fetch_add(1, Ordering::Relaxed);
    core.context.lock().unwrap().scripts.push((id, src.clone()));
    for p in core.pages.lock().unwrap().iter() {
        let src = src.clone();
        p.ui.run(move |b| b.add_init_script(id, &src));
    }
    let guid = format!("disposable@{id}");
    conn.send(model::create(model::CONTEXT, "Disposable", &guid, "{}").into_bytes());
    format!(r#"{{"disposable":{{"guid":{}}}}}"#, model::js(&guid))
}

fn new_page(core: &Arc<Core>, msg: &Incoming) -> Reply {
    let Some(create) = core.new_page.lock().unwrap().clone() else {
        return Err(ProtoError::new(format!(
            "BrowserContext.newPage is not supported by this app: it sets no new-page handler (Agent::on_new_page). ({})",
            super::handlers::platform()
        )));
    };
    let id = create().map_err(|e| ProtoError::new(format!("the app could not create a page: {e}")))?;
    let deadline = Instant::now() + Duration::from_millis(if msg.timeout_ms() > 0.0 { msg.timeout_ms() as u64 } else { 30_000 });
    // The page is announced by add_page; wait until the client has it.
    let page = {
        let mut pages = core.pages.lock().unwrap();
        loop {
            match pages.iter().find(|p| p.id == id) {
                Some(p) if p.state.lock().unwrap().announced => break p.clone(),
                Some(_) => {}
                None => return Err(ProtoError::new("BrowserContext.newPage: the new page was closed before it opened")),
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(ProtoError::timeout(msg.timeout_ms()));
            }
            pages = core.pages_cv.wait_timeout(pages, deadline - now).unwrap().0;
        }
    };
    // Like Playwright, answer once the first document (usually about:blank) has loaded, so a goto right
    // after cannot be overtaken by that initial load. A webview that never loads anything is released
    // after a short wait.
    let settle = (Instant::now() + Duration::from_secs(5)).min(deadline);
    let st = page.state.lock().unwrap();
    let st = page.cv.wait_timeout_while(st, settle.saturating_duration_since(Instant::now()), |s| !(s.closed || (s.nav_seq > 0 && s.load))).unwrap().0;
    let closed = st.closed;
    drop(st);
    if closed {
        return Err(ProtoError::new("BrowserContext.newPage: the new page was closed before it opened"));
    }
    Ok(format!(r#"{{"page":{{"guid":"{}"}}}}"#, page.page_guid))
}

/// Main-world document-start stub that defines `window[name]`. Calls post `{e:"binding"}` through the
/// page hooks and wait for `__pwwvBind.done(id, ok, value)`.
fn binding_stub(name: &str) -> String {
    BINDING_STUB.replace("__NAME__", &model::js(name))
}

const BINDING_STUB: &str = r#"(()=>{const name=__NAME__;const G=globalThis,S=Symbol.for('pwwv.bind'),K=Symbol.for('pwwv.post');
if(!G[S])Object.defineProperty(G,S,{value:{seq:0,cbs:new Map()}});const st=G[S];
if(G[name]&&G[name].__pwwvBinding)return;
const ser=(v,seen)=>{if(v===null)return{v:'null'};if(v===undefined)return{v:'undefined'};const t=typeof v;
if(t==='number'){if(Number.isNaN(v))return{v:'NaN'};if(v===Infinity)return{v:'Infinity'};if(v===-Infinity)return{v:'-Infinity'};if(Object.is(v,-0))return{v:'-0'};return{n:v}}
if(t==='string')return{s:v};if(t==='boolean')return{b:v};if(t==='bigint')return{bi:String(v)};if(t!=='object')return{v:'undefined'};
if(seen.has(v))return{v:'undefined'};seen.add(v);
if(v instanceof Date)return{d:v.toJSON()};if(v instanceof RegExp)return{r:{p:v.source,f:v.flags}};
if(v instanceof Error)return{e:{m:v.message,n:v.name,s:v.stack||''}};
if(Array.isArray(v))return{a:v.map(x=>ser(x,seen))};
const o=[];for(const k of Object.keys(v)){try{o.push({k,v:ser(v[k],seen)})}catch(e){}}return{o}};
const f=function(...args){const post=G[K];if(!post)return Promise.reject(new Error('playwright-webview binding is not ready'));
const id=++st.seq;return new Promise((res,rej)=>{st.cbs.set(id,{res,rej});post({e:'binding',name,id,args:args.map(a=>ser(a,new Set()))})})};
Object.defineProperty(f,'__pwwvBinding',{value:true});
Object.defineProperty(G,name,{value:f,configurable:true,writable:true,enumerable:false});})();"#;

/// `exposeBinding` on the context (`only` = None) or on one page.
pub fn expose_binding(core: &Arc<Core>, conn: &ConnHandle, msg: &Incoming, only: Option<&Arc<Shared>>) -> Reply {
    let v: Value = serde_json::from_str(msg.params()).unwrap_or(Value::Null);
    let name = v["name"].as_str().unwrap_or("").to_string();
    if name.is_empty() {
        return Err(ProtoError::new("exposeBinding: name is empty"));
    }
    let stub = binding_stub(&name);
    let reply = match only {
        None => add_context_script(core, conn, stub.clone()),
        Some(p) => {
            let id = core.next_id.fetch_add(1, Ordering::Relaxed);
            let src = stub.clone();
            p.ui.run(move |b| b.add_init_script(id, &src));
            let guid = format!("disposable@{id}");
            conn.send(model::create(&p.page_guid, "Disposable", &guid, "{}").into_bytes());
            format!(r#"{{"disposable":{{"guid":{}}}}}"#, model::js(&guid))
        }
    };
    // Documents already loaded get the binding now.
    let pages: Vec<Arc<Shared>> = match only {
        None => core.pages.lock().unwrap().clone(),
        Some(p) => vec![p.clone()],
    };
    for p in pages {
        let body = format!("{stub}\nreturn null;");
        let _ = p.ui.call(Some(Instant::now() + Duration::from_secs(5)), move |b, reply| b.eval_main(body, reply));
    }
    Ok(reply)
}

pub fn binding_call(core: &Arc<Core>, conn: &ConnHandle, msg: &Incoming, m: &str) -> Reply {
    let Some((page_id, call_id)) = core.context.lock().unwrap().binding_calls.remove(&msg.guid) else {
        return Ok("{}".into());
    };
    let p = core.page(page_id).ok_or_else(ProtoError::closed)?;
    let v: Value = serde_json::from_str(msg.params()).unwrap_or(Value::Null);
    let (ok, value) = match m {
        "resolve" => (true, v["result"]["value"].clone()),
        "reject" => {
            let e = &v["error"]["error"];
            let err = json!({ "e": {
                "m": e["message"].as_str().unwrap_or("Error"),
                "n": e["name"].as_str().unwrap_or("Error"),
                "s": e["stack"].as_str().unwrap_or(""),
            }});
            (false, err)
        }
        _ => return Err(ProtoError::unsupported("BindingCall", m)),
    };
    let f = format!(
        "(v)=>{{const s=globalThis[Symbol.for('pwwv.bind')];const c=s&&s.cbs.get({call_id});if(!c)return;s.cbs.delete({call_id});{}}}",
        if ok { "c.res(v)" } else { "const e=new Error(v&&v.message||String(v));if(v&&v.name)e.name=v.name;if(v&&v.stack)e.stack=v.stack;c.rej(e)" }
    );
    // The page may have navigated away; then there is nobody left to answer.
    let _ = page::eval_internal(&p, conn, &f, value, 10_000.0);
    conn.send(model::dispose(&msg.guid).into_bytes());
    Ok("{}".into())
}

pub fn route_command(_core: &Arc<Core>, _conn: &ConnHandle, _msg: &Incoming, m: &str) -> Reply {
    Err(ProtoError::unsupported("Route", m))
}

pub fn request_command(_core: &Arc<Core>, _conn: &ConnHandle, _msg: &Incoming, m: &str) -> Reply {
    Err(ProtoError::unsupported("Request", m))
}

pub fn api_request(_core: &Arc<Core>, _conn: &ConnHandle, _msg: &Incoming, m: &str) -> Reply {
    match m {
        "dispose" => Ok("{}".into()),
        _ => Err(ProtoError::unsupported("APIRequestContext", m)),
    }
}

/// Converts an event posted by a page (console, page error, binding call) into protocol messages.
/// Runs on the UI thread with the page's state lock held.
pub fn page_event(p: &Shared, json: &str) -> Option<Vec<String>> {
    let v: Value = serde_json::from_str(json).ok()?;
    match v.get("e")?.as_str()? {
        "binding" => {
            let core = &p.core;
            let n = core.next_id.fetch_add(1, Ordering::Relaxed);
            let guid = format!("binding-call@{}:{n}", p.id);
            let call_id = v["id"].as_u64()?;
            core.context.lock().unwrap().binding_calls.insert(guid.clone(), (p.id, call_id));
            let init = json!({
                "frame": { "guid": p.frame_guid },
                "name": v["name"],
                "args": v["args"].as_array().cloned().unwrap_or_default(),
            });
            Some(vec![
                model::create(&p.page_guid, "BindingCall", &guid, &init.to_string()),
                model::event(&p.page_guid, "bindingCall", &format!(r#"{{"binding":{{"guid":"{guid}"}}}}"#)),
            ])
        }
        _ => model::page_value_to_protocol(&p.page_guid, &v, &p.core.next_id),
    }
}
