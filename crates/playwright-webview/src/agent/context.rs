//! BrowserContext commands and context-wide state: init scripts for every page, `newPage`, bindings
//! (`exposeBinding` / `exposeFunction`), routes, and the events pages post for them. Cookies and
//! `context.request` are in `network.rs`.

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
    /// Interception patterns set on the context, and on single pages.
    context_patterns: Vec<Value>,
    page_patterns: HashMap<u64, Vec<Value>>,
    /// Route script installed in each page (page id -> init script id).
    route_scripts: HashMap<u64, u64>,
    /// Routes waiting for the client: route guid -> (page id, request id in the page, request guid).
    routes: HashMap<String, (u64, u64, String)>,
}

impl ContextState {
    pub fn page_scripts(&self) -> Vec<(u64, String)> {
        self.scripts.clone()
    }

    pub fn context_patterns_empty(&self) -> bool {
        self.context_patterns.is_empty()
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
        "setNetworkInterceptionPatterns" => {
            let v: Value = serde_json::from_str(msg.params()).unwrap_or(Value::Null);
            core.context.lock().unwrap().context_patterns = v["patterns"].as_array().cloned().unwrap_or_default();
            let pages = core.pages.lock().unwrap().clone();
            for p in pages {
                apply_routes(&p, true);
            }
            Ok("{}".into())
        }
        "newPage" => new_page(core, msg),
        "cookies" => super::network::cookies(core, msg),
        "addCookies" => super::network::add_cookies(core, msg),
        "clearCookies" => super::network::clear_cookies(core, msg),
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
    let st = page
        .cv
        .wait_timeout_while(st, settle.saturating_duration_since(Instant::now()), |s| !(s.closed || (s.nav_seq > 0 && s.load)))
        .unwrap()
        .0;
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
        if ok {
            "c.res(v)"
        } else {
            "const e=new Error(v&&v.message||String(v));if(v&&v.name)e.name=v.name;if(v&&v.stack)e.stack=v.stack;c.rej(e)"
        }
    );
    // The page may have navigated away; then there is nobody left to answer.
    let _ = page::eval_internal(&p, conn, &f, value, 10_000.0);
    conn.send(model::dispose(&msg.guid).into_bytes());
    Ok("{}".into())
}

/// `Page.setNetworkInterceptionPatterns`.
pub fn set_page_patterns(p: &Arc<Shared>, msg: &Incoming) -> Reply {
    let v: Value = serde_json::from_str(msg.params()).unwrap_or(Value::Null);
    p.core.context.lock().unwrap().page_patterns.insert(p.id, v["patterns"].as_array().cloned().unwrap_or_default());
    apply_routes(p, true);
    Ok("{}".into())
}

/// Installs (or replaces) the route script of a page for its current patterns, and updates the
/// loaded document (not from the UI thread). Called when patterns change and when a page is added.
pub fn apply_routes(p: &Arc<Shared>, update_document: bool) {
    let (patterns, old) = {
        let mut ctx = p.core.context.lock().unwrap();
        let mut all = ctx.context_patterns.clone();
        all.extend(ctx.page_patterns.get(&p.id).cloned().unwrap_or_default());
        let old = ctx.route_scripts.remove(&p.id);
        (all, old)
    };
    if patterns.is_empty() && old.is_none() {
        return;
    }
    let script = format!("{ROUTE_SHIM}\nglobalThis[Symbol.for('pwwv.route')].set({});", Value::Array(patterns));
    let id = p.core.next_id.fetch_add(1, Ordering::Relaxed);
    p.core.context.lock().unwrap().route_scripts.insert(p.id, id);
    let src = script.clone();
    p.ui.run(move |b| {
        if let Some(old) = old {
            b.remove_init_script(old);
        }
        b.add_init_script(id, &src);
    });
    if update_document {
        let body = format!("{script}\nreturn null;");
        let _ = p.ui.call(Some(Instant::now() + Duration::from_secs(5)), move |b, reply| b.eval_main(body, reply));
    }
}

/// Main-world interception of `fetch` and `XMLHttpRequest` for page routes, used where the webview has
/// no request-interception API (WebKitGTK). A matching request is posted as `{e:"route"}` and waits for
/// `done(id, decision)`: `{a:"continue", url?, method?, headers?, postData?}`, `{a:"fulfill", status,
/// headers, body, b64}` or `{a:"abort"}`. Navigations, subresources and service workers are not seen.
const ROUTE_SHIM: &str = r#"(()=>{const G=globalThis,K=Symbol.for('pwwv.post'),R=Symbol.for('pwwv.route');if(G[R])return;
const st={seq:0,cbs:new Map(),res:[]};Object.defineProperty(G,R,{value:st});
const esc=new Set(['$','^','+','.','*','(',')','|','\\','?','{','}','[',']']);
const glob=g=>{const t=['^'];let ing=false;for(let i=0;i<g.length;++i){const c=g[i];if(c==='\\'&&i+1<g.length){const ch=g[++i];t.push(esc.has(ch)?'\\'+ch:ch);continue}
if(c==='*'){const before=g[i-1];let n=1;while(g[i+1]==='*'){n++;i++}if(n>1){const after=g[i+1];if(after==='/'){t.push(before==='/'?'((.+/)|)':'(.*/)');++i}else t.push('(.*)')}else t.push('([^/]*)');continue}
if(c==='{'){ing=true;t.push('(')}else if(c==='}'){ing=false;t.push(')')}else if(c===','){t.push(ing?'|':'\\,')}else t.push(esc.has(c)?'\\'+c:c)}t.push('$');return t.join('')};
st.set=ps=>{st.res=(ps||[]).map(p=>{try{return p.glob!=null?new RegExp(glob(p.glob)):p.regexSource!=null?new RegExp(p.regexSource,(p.regexFlags||'').replace('g','')):/.*/}catch(e){return /.*/}})};
const match=u=>st.res.some(r=>r.test(u));
st.done=(id,d)=>{const c=st.cbs.get(id);if(c){st.cbs.delete(id);c(d)}};
const ask=(r)=>new Promise(res=>{const post=G[K];if(!post)return res({a:'continue'});const id=++st.seq;st.cbs.set(id,res);post(Object.assign({e:'route',id},r))});
const bytes=b=>Uint8Array.from(atob(b),c=>c.charCodeAt(0));
const text=d=>d.b64?new TextDecoder().decode(bytes(d.body||'')):(d.body||'');
const of=G.fetch;
if(of)G.fetch=function(input,init){let req;try{req=new Request(input,init)}catch(e){return of.apply(this,arguments)}
if(!st.res.length||!match(req.url))return of.apply(this,arguments);
return(async()=>{const m=req.method;const body=m==='GET'||m==='HEAD'?null:await req.clone().text();
const d=await ask({url:req.url,method:m,headers:[...req.headers].map(([name,value])=>({name,value})),postData:body,type:'fetch'});
if(d.a==='abort')throw new TypeError('Failed to fetch');
if(d.a==='fulfill')return new Response(d.b64?bytes(d.body||''):(d.body||''),{status:d.status||200,headers:(d.headers||[]).map(h=>[h.name,h.value])});
const h=d.headers?new Headers(d.headers.map(x=>[x.name,x.value])):req.headers;
return of.call(G,d.url||req.url,{method:d.method||m,headers:h,body:d.postData!=null?d.postData:body,credentials:req.credentials,mode:req.mode,cache:req.cache,redirect:req.redirect,referrer:req.referrer,signal:init&&init.signal})})()};
const X=G.XMLHttpRequest;if(X){const P=X.prototype,oOpen=P.open,oSend=P.send,oSet=P.setRequestHeader;
P.open=function(m,u,a){let url=u;try{url=new URL(u,location.href).href}catch(e){}this.__pwwv={m:String(m).toUpperCase(),u:url,h:[],a:arguments.length<3||!!a};return oOpen.apply(this,arguments)};
P.setRequestHeader=function(n,v){if(this.__pwwv)this.__pwwv.h.push({name:n,value:String(v)});return oSet.apply(this,arguments)};
P.send=function(body){const p=this.__pwwv;if(!p||!p.a||!st.res.length||!match(p.u))return oSend.apply(this,arguments);const x=this;
ask({url:p.u,method:p.m,headers:p.h,postData:body==null?null:typeof body==='string'?body:String(body),type:'xhr'}).then(d=>{
if(d.a==='continue'||!d.a){if(d.url||d.method||d.headers){oOpen.call(x,d.method||p.m,d.url||p.u,true);for(const h of(d.headers||p.h))oSet.call(x,h.name,h.value)}oSend.call(x,d.postData!=null?d.postData:body);return}
const def=(k,v)=>Object.defineProperty(x,k,{configurable:true,get:()=>v});
const fire=t=>x.dispatchEvent(new ProgressEvent(t));
if(d.a==='abort'){def('readyState',4);def('status',0);fire('readystatechange');fire('error');fire('loadend');return}
const t=text(d);const hs=(d.headers||[]);const get=n=>{const f=hs.filter(h=>h.name.toLowerCase()===String(n).toLowerCase());return f.length?f.map(h=>h.value).join(', '):null};
let resp=t;if(x.responseType==='json'){try{resp=JSON.parse(t)}catch(e){resp=null}}else if(x.responseType==='arraybuffer'){resp=(d.b64?bytes(d.body||''):new TextEncoder().encode(t)).buffer}else if(x.responseType==='blob'){resp=new Blob([t],{type:get('content-type')||''})}
def('readyState',4);def('status',d.status||200);def('statusText','');def('responseURL',p.u);def('responseText',t);def('response',resp);
x.getResponseHeader=get;x.getAllResponseHeaders=()=>hs.map(h=>h.name.toLowerCase()+': '+h.value).join('\r\n')+(hs.length?'\r\n':'');
fire('readystatechange');fire('load');fire('loadend')})}}})();"#;

pub fn route_command(core: &Arc<Core>, conn: &ConnHandle, msg: &Incoming, m: &str) -> Reply {
    let Some((page_id, call_id, request)) = core.context.lock().unwrap().routes.remove(&msg.guid) else {
        return Err(ProtoError::new("Route is already handled!"));
    };
    let v: Value = serde_json::from_str(msg.params()).unwrap_or(Value::Null);
    let decode = |b: &Value| -> Option<String> {
        use base64::Engine;
        let bytes = base64::engine::general_purpose::STANDARD.decode(b.as_str()?).ok()?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    };
    let decision = match m {
        "continue" | "fallback" => {
            let mut d = json!({ "a": "continue" });
            for k in ["url", "method", "headers"] {
                if !v[k].is_null() {
                    d[k] = v[k].clone();
                }
            }
            if let Some(body) = decode(&v["postData"]) {
                d["postData"] = json!(body);
            }
            d
        }
        "fulfill" => {
            if v["fetchResponseUid"].is_string() {
                return Err(ProtoError::unsupported("Route", "fulfill with an API response"));
            }
            json!({
                "a": "fulfill",
                "status": v["status"].as_i64().unwrap_or(200),
                "headers": v["headers"].clone(),
                "body": v["body"].as_str().unwrap_or(""),
                "b64": v["isBase64"].as_bool().unwrap_or(false),
            })
        }
        "abort" => json!({ "a": "abort" }),
        "redirectNavigationRequest" => return Err(ProtoError::unsupported("Route", m)),
        _ => return Err(ProtoError::unsupported("Route", m)),
    };
    if let Some(p) = core.page(page_id) {
        let f = format!("()=>{{const s=globalThis[Symbol.for('pwwv.route')];if(s)s.done({call_id},{decision})}}");
        let _ = page::eval_internal(&p, conn, &f, json!({ "v": "undefined" }), 10_000.0);
    }
    conn.send(model::dispose(&request).into_bytes());
    Ok("{}".into())
}

pub fn request_command(_core: &Arc<Core>, _conn: &ConnHandle, _msg: &Incoming, m: &str) -> Reply {
    match m {
        // Responses of routed requests are not reported; the client treats a missing one as "none".
        "response" => Ok("{}".into()),
        _ => Err(ProtoError::unsupported("Request", m)),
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
        "route" => {
            use base64::Engine;
            let core = &p.core;
            let n = core.next_id.fetch_add(1, Ordering::Relaxed);
            let request = format!("request@{}:{n}", p.id);
            let route = format!("route@{}:{n}", p.id);
            let call_id = v["id"].as_u64()?;
            core.context.lock().unwrap().routes.insert(route.clone(), (p.id, call_id, request.clone()));
            let mut init = json!({
                "frame": { "guid": p.frame_guid },
                "url": v["url"],
                "resourceType": v["type"].as_str().unwrap_or("fetch"),
                "method": v["method"].as_str().unwrap_or("GET"),
                "headers": v["headers"].as_array().cloned().unwrap_or_default(),
                "isNavigationRequest": false,
            });
            if let Some(body) = v["postData"].as_str() {
                init["postData"] = json!(base64::engine::general_purpose::STANDARD.encode(body));
            }
            Some(vec![
                model::create(model::CONTEXT, "Request", &request, &init.to_string()),
                model::create(&request, "Route", &route, &format!(r#"{{"request":{{"guid":"{request}"}}}}"#)),
                model::event(&p.page_guid, "route", &format!(r#"{{"route":{{"guid":"{route}"}}}}"#)),
            ])
        }
        _ => model::page_value_to_protocol(&p.page_guid, &v, &p.core.next_id),
    }
}
