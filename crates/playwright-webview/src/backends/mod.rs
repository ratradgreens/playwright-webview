//! Platform backends. Each one implements [`crate::agent::ui::Backend`] and [`crate::Attachable`].

/// Main-world document-start script: reports DOMContentLoaded, console calls and page errors.
/// `__POST__` is replaced with an expression for an object with `postMessage(string)`.
#[allow(dead_code)]
const PAGE_HOOKS: &str = r#"(()=>{const P=__POST__;if(!P||globalThis.__pwwvHooks)return;globalThis.__pwwvHooks=1;const s=v=>{try{P.postMessage(JSON.stringify(v))}catch(e){}};try{Object.defineProperty(globalThis,Symbol.for('pwwv.post'),{value:s})}catch(e){}document.addEventListener('DOMContentLoaded',()=>s({e:'dcl'}),{once:true});const f=a=>{try{return typeof a==='string'?a:a instanceof Error?String(a):typeof a==='object'&&a!==null?(a instanceof Node?'JSHandle@node':JSON.stringify(a)):String(a)}catch(e){return String(a)}};const C=console;for(const t of['log','debug','info','error','warn','dir','dirxml','table','trace','clear','count','assert','timeEnd'])if(typeof C[t]==='function'){const o=C[t];C[t]=function(...a){if(t!=='assert'||!a[0]){const r=t==='assert'?a.slice(1):a;const st=(new Error().stack||'').split('\n')[1]||'';const m=/(\S+):(\d+):(\d+)/.exec(st)||[];s({e:'console',type:t==='warn'?'warning':t==='dir'||t==='dirxml'?t:t==='timeEnd'?'timeEnd':t,text:r.map(f).join(' '),args:r.map(f),url:m[1]||location.href,line:+(m[2]||0),column:+(m[3]||0)})}return o.apply(this,a)}}addEventListener('error',e=>{const x=e.error;s({e:'pageerror',name:x&&x.name||'Error',message:x&&x.message||e.message,stack:x&&x.stack||'',url:e.filename||location.href,line:e.lineno||0,column:e.colno||0})});addEventListener('unhandledrejection',e=>{const x=e.reason;s({e:'pageerror',name:x&&x.name||'Error',message:x&&x.message||String(x),stack:x&&x.stack||''})})})();"#;

#[cfg(any(all(target_os = "linux", feature = "webkitgtk"), all(target_os = "android", feature = "android")))]
mod frames;

#[cfg(all(target_os = "linux", feature = "webkitgtk"))]
pub mod webkitgtk;

#[cfg(any(all(target_os = "windows", feature = "webview2"), all(target_os = "android", feature = "android")))]
mod cdp;

#[cfg(all(target_os = "windows", feature = "webview2"))]
pub mod webview2;

#[cfg(all(target_os = "android", feature = "android"))]
pub mod android;

#[cfg(all(target_os = "macos", feature = "wkwebview"))]
pub mod wkwebview;

// For the Attachable impls below (on macOS, wry's impl is in wkwebview.rs).
#[cfg(any(all(feature = "wry", not(target_os = "macos")), all(feature = "webview2", target_os = "windows")))]
use crate::agent::Core;
#[cfg(any(all(feature = "wry", not(target_os = "macos")), all(feature = "webview2", target_os = "windows")))]
use std::sync::Arc;

#[cfg(all(feature = "wry", target_os = "linux"))]
impl crate::Attachable for wry::WebView {
    fn __attach(&self, core: &Arc<Core>) -> Result<u64, crate::Error> {
        use wry::WebViewExtUnix;
        webkitgtk::attach(core, &self.webview())
    }
}

#[cfg(all(feature = "wry", target_os = "windows"))]
impl crate::Attachable for wry::WebView {
    fn __attach(&self, core: &Arc<Core>) -> Result<u64, crate::Error> {
        use wry::WebViewExtWindows;
        webview2::attach(core, &self.controller())
    }
}

#[cfg(all(feature = "webview2", target_os = "windows"))]
impl crate::Attachable for webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller {
    fn __attach(&self, core: &Arc<Core>) -> Result<u64, crate::Error> {
        webview2::attach(core, self)
    }
}

#[cfg(all(feature = "wry", not(any(target_os = "linux", target_os = "windows", target_os = "macos"))))]
impl crate::Attachable for wry::WebView {
    fn __attach(&self, _core: &Arc<Core>) -> Result<u64, crate::Error> {
        Err(crate::Error::Unsupported("this platform's wry backend is not supported yet; see docs/platform-support.md"))
    }
}
