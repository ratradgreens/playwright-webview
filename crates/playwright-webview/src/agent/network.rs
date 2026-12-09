//! Cookies and `APIRequestContext` (`context.request`, `page.request`).
//!
//! Cookies live in the webview's own store, which every page of the app shares; the backend reads and
//! writes it. `fetch` sends HTTP from the app process (not the page, so no CORS), with the store's
//! cookies for each URL it visits, and writes `Set-Cookie` answers back into the store, as Playwright's
//! request context does with its browser context.

use super::conn::{ConnHandle, Incoming};
use super::handlers::{ProtoError, Reply};
use super::ui::NetCookie;
use super::{Core, Shared};
use base64::Engine;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// A finished `fetch`: body and log, kept until the client disposes of the response.
pub struct Fetched {
    body: Vec<u8>,
    log: Vec<String>,
}

pub type FetchStore = HashMap<String, Fetched>;

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

/// The page whose backend reaches the cookie store (any page: they share it).
fn store_page(core: &Arc<Core>) -> Result<Arc<Shared>, ProtoError> {
    core.first_page().ok_or_else(|| ProtoError::new("cookies need a page: the app has no webview attached"))
}

fn deadline() -> Option<Instant> {
    Some(Instant::now() + Duration::from_secs(30))
}

fn backend_err(e: super::ui::CallError) -> ProtoError {
    match e {
        super::ui::CallError::Failed(m) => ProtoError::new(m),
        super::ui::CallError::Timeout => ProtoError::new("the webview's cookie store did not answer in 30 s"),
        super::ui::CallError::Gone => ProtoError::closed(),
    }
}

pub fn get_cookies(core: &Arc<Core>, urls: Vec<String>) -> Result<Vec<NetCookie>, ProtoError> {
    let p = store_page(core)?;
    p.ui.call(deadline(), move |b, reply| b.cookies(urls, reply)).map_err(backend_err)
}

fn add(core: &Arc<Core>, cookies: Vec<NetCookie>) -> Result<(), ProtoError> {
    if cookies.is_empty() {
        return Ok(());
    }
    let p = store_page(core)?;
    p.ui.call(deadline(), move |b, reply| b.add_cookies(cookies, reply)).map_err(backend_err)
}

fn delete(core: &Arc<Core>, cookies: Vec<NetCookie>) -> Result<(), ProtoError> {
    if cookies.is_empty() {
        return Ok(());
    }
    let p = store_page(core)?;
    p.ui.call(deadline(), move |b, reply| b.delete_cookies(cookies, reply)).map_err(backend_err)
}

fn cookie_json(c: &NetCookie) -> Value {
    json!({
        "name": c.name, "value": c.value, "domain": c.domain, "path": c.path, "expires": c.expires,
        "httpOnly": c.http_only, "secure": c.secure, "sameSite": c.same_site,
    })
}

/// `BrowserContext.cookies` / `APIRequestContext.cookies`.
pub fn cookies(core: &Arc<Core>, msg: &Incoming) -> Reply {
    let v: Value = serde_json::from_str(msg.params()).unwrap_or(Value::Null);
    let urls: Vec<String> =
        v["urls"].as_array().map(|a| a.iter().filter_map(|u| u.as_str().map(str::to_string)).collect()).unwrap_or_default();
    let list = get_cookies(core, urls)?;
    Ok(json!({ "cookies": list.iter().map(cookie_json).collect::<Vec<_>>() }).to_string())
}

/// `BrowserContext.addCookies`: Playwright's rules for `url` versus `domain` + `path`.
pub fn add_cookies(core: &Arc<Core>, msg: &Incoming) -> Reply {
    let v: Value = serde_json::from_str(msg.params()).unwrap_or(Value::Null);
    let mut list = Vec::new();
    for c in v["cookies"].as_array().cloned().unwrap_or_default() {
        list.push(normalize_set_cookie(&c).map_err(ProtoError::new)?);
    }
    add(core, list)?;
    Ok("{}".into())
}

/// A `SetNetworkCookie` as a store cookie.
pub fn normalize_set_cookie(c: &Value) -> Result<NetCookie, String> {
    let name = c["name"].as_str().unwrap_or("").to_string();
    let value = c["value"].as_str().unwrap_or("").to_string();
    let (mut domain, mut path, mut secure) =
        (c["domain"].as_str().map(str::to_string), c["path"].as_str().map(str::to_string), c["secure"].as_bool());
    if let Some(u) = c["url"].as_str() {
        if domain.is_some() || path.is_some() {
            return Err(format!("Cookie {name:?} should have either url or domain + path, not both"));
        }
        let url = Url::parse(u).ok_or_else(|| format!("Cookie {name:?} has an invalid url {u:?}"))?;
        if url.scheme != "http" && url.scheme != "https" {
            return Err(format!("Cookie {name:?}: blank page or data url {u:?} cannot have cookies"));
        }
        domain = Some(url.host.clone());
        path = Some(url.path[..url.path.rfind('/').map(|i| i + 1).unwrap_or(1)].to_string());
        secure = Some(secure.unwrap_or(url.scheme == "https"));
    }
    let (Some(domain), Some(path)) = (domain, path) else {
        return Err(format!("Cookie {name:?} should have a url or a domain + path pair"));
    };
    let same_site = match c["sameSite"].as_str() {
        Some("Strict") => "Strict",
        Some("None") => "None",
        _ => "Lax",
    };
    Ok(NetCookie {
        name,
        value,
        domain,
        path,
        expires: c["expires"].as_f64().filter(|e| *e > 0.0).unwrap_or(-1.0),
        http_only: c["httpOnly"].as_bool().unwrap_or(false),
        secure: secure.unwrap_or(false),
        same_site,
    })
}

/// `BrowserContext.clearCookies`: every cookie, or those matching the name, domain and path filters
/// (strings or regular expressions, evaluated with the page's own `RegExp`).
pub fn clear_cookies(core: &Arc<Core>, msg: &Incoming) -> Reply {
    let v: Value = serde_json::from_str(msg.params()).unwrap_or(Value::Null);
    let filtered = ["name", "nameRegexSource", "domain", "domainRegexSource", "path", "pathRegexSource"].iter().any(|k| !v[*k].is_null());
    let p = store_page(core)?;
    if !filtered {
        p.ui.call(deadline(), |b, reply| b.clear_cookies(reply)).map_err(backend_err)?;
        return Ok("{}".into());
    }
    let all = get_cookies(core, Vec::new())?;
    let list: Vec<Value> = all.iter().map(|c| json!({ "name": c.name, "domain": c.domain, "path": c.path })).collect();
    let args = json!({ "filter": v, "cookies": list }).to_string();
    let body = r#"const {filter:f,cookies}=JSON.parse(__pwwvArgs);
const m=(k,c)=>{if(f[k]!=null)return c[k]===f[k];if(f[k+'RegexSource']!=null)return new RegExp(f[k+'RegexSource'],f[k+'RegexFlags']||'').test(c[k]);return true};
return JSON.stringify(cookies.map((c,i)=>m('name',c)&&m('domain',c)&&m('path',c)?i:-1).filter(i=>i>=0));"#;
    let picked = p.ui.call(deadline(), move |b, reply| b.eval_main_args(body.to_string(), args, reply)).map_err(backend_err)?;
    let idx: Vec<usize> = serde_json::from_str(&picked).map_err(|e| ProtoError::new(format!("clearCookies: {e}")))?;
    delete(core, idx.into_iter().filter_map(|i| all.get(i).cloned()).collect())?;
    Ok("{}".into())
}

/// `APIRequestContext` commands.
pub fn api_request(core: &Arc<Core>, _conn: &ConnHandle, msg: &Incoming, m: &str) -> Reply {
    match m {
        "fetch" => fetch(core, msg),
        "fetchResponseBody" => {
            let v: Value = serde_json::from_str(msg.params()).unwrap_or(Value::Null);
            let uid = v["fetchUid"].as_str().unwrap_or("");
            match core.fetches.lock().unwrap().get(uid) {
                Some(f) => Ok(json!({ "binary": B64.encode(&f.body) }).to_string()),
                None => Ok("{}".into()),
            }
        }
        "fetchLog" => {
            let v: Value = serde_json::from_str(msg.params()).unwrap_or(Value::Null);
            let log = core.fetches.lock().unwrap().get(v["fetchUid"].as_str().unwrap_or("")).map(|f| f.log.clone()).unwrap_or_default();
            Ok(json!({ "log": log }).to_string())
        }
        "disposeAPIResponse" => {
            let v: Value = serde_json::from_str(msg.params()).unwrap_or(Value::Null);
            core.fetches.lock().unwrap().remove(v["fetchUid"].as_str().unwrap_or(""));
            Ok("{}".into())
        }
        "cookies" => cookies(core, msg),
        "addCookies" => add_cookies(core, msg),
        "clearCookies" => clear_cookies(core, msg),
        "dispose" => Ok("{}".into()),
        _ => Err(ProtoError::unsupported("APIRequestContext", m)),
    }
}

/// The webview's user agent, so requests look like the page's own.
fn user_agent(core: &Arc<Core>) -> Option<String> {
    if let Some(ua) = core.user_agent.lock().unwrap().clone() {
        return Some(ua);
    }
    let p = core.first_page()?;
    let ua =
        p.ui.call(Some(Instant::now() + Duration::from_secs(5)), |b, reply| b.eval_main("return navigator.userAgent;".into(), reply))
            .ok()?;
    let ua = serde_json::from_str::<String>(&ua).unwrap_or(ua);
    *core.user_agent.lock().unwrap() = Some(ua.clone());
    Some(ua)
}

fn now_secs() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn fetch(core: &Arc<Core>, msg: &Incoming) -> Reply {
    let v: Value = serde_json::from_str(msg.params()).unwrap_or(Value::Null);
    if v["ignoreHTTPSErrors"].as_bool() == Some(true) {
        return Err(ProtoError::unsupported("APIRequestContext", "fetch with ignoreHTTPSErrors"));
    }
    let mut url = v["url"].as_str().unwrap_or("").to_string();
    if Url::parse(&url).is_none() {
        return Err(ProtoError::new(format!("Invalid URL {url:?}: context.request needs an absolute http(s) URL")));
    }
    let query = match (v["encodedParams"].as_str(), v["params"].as_array()) {
        (Some(e), _) => e.to_string(),
        (None, Some(ps)) => ps
            .iter()
            .map(|p| format!("{}={}", form_encode(p["name"].as_str().unwrap_or("")), form_encode(p["value"].as_str().unwrap_or(""))))
            .collect::<Vec<_>>()
            .join("&"),
        _ => String::new(),
    };
    if !query.is_empty() {
        let (base, frag) = match url.find('#') {
            Some(i) => (url[..i].to_string(), url[i..].to_string()),
            None => (url.clone(), String::new()),
        };
        url = format!("{base}{}{query}{frag}", if base.contains('?') { "&" } else { "?" });
    }
    let mut method = v["method"].as_str().unwrap_or("GET").to_ascii_uppercase();
    let mut headers: Vec<(String, String)> = v["headers"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|h| (h["name"].as_str().unwrap_or("").to_ascii_lowercase(), h["value"].as_str().unwrap_or("").to_string()))
                .collect()
        })
        .unwrap_or_default();
    let has = |hs: &Vec<(String, String)>, n: &str| hs.iter().any(|(k, _)| k == n);
    let mut body: Option<Vec<u8>> = None;
    if let Some(b) = v["postData"].as_str() {
        body = Some(B64.decode(b).map_err(|e| ProtoError::new(format!("fetch: postData: {e}")))?);
    } else if let Some(j) = v["jsonData"].as_str() {
        body = Some(j.as_bytes().to_vec());
        if !has(&headers, "content-type") {
            headers.push(("content-type".into(), "application/json".into()));
        }
    } else if let Some(form) = v["formData"].as_array() {
        let s = form
            .iter()
            .map(|p| format!("{}={}", form_encode(p["name"].as_str().unwrap_or("")), form_encode(p["value"].as_str().unwrap_or(""))))
            .collect::<Vec<_>>()
            .join("&");
        body = Some(s.into_bytes());
        if !has(&headers, "content-type") {
            headers.push(("content-type".into(), "application/x-www-form-urlencoded".into()));
        }
    } else if let Some(parts) = v["multipartData"].as_array() {
        let boundary = format!("----playwrightwebview{:x}{:x}", core.next_id.fetch_add(1, Ordering::Relaxed), (now_secs() * 1000.0) as u64);
        body = Some(multipart(parts, &boundary)?);
        headers.retain(|(k, _)| k != "content-type");
        headers.push(("content-type".into(), format!("multipart/form-data; boundary={boundary}")));
    }
    if !has(&headers, "user-agent")
        && let Some(ua) = user_agent(core)
    {
        headers.push(("user-agent".into(), ua));
    }
    if !has(&headers, "accept") {
        headers.push(("accept".into(), "*/*".into()));
    }
    let own_cookie = has(&headers, "cookie");
    let max_redirects = v["maxRedirects"].as_u64().unwrap_or(20);
    let max_retries = v["maxRetries"].as_u64().unwrap_or(0);
    let timeout = msg.timeout_ms();
    let deadline = (timeout > 0.0).then(|| Instant::now() + Duration::from_millis(timeout as u64));
    let mut log = Vec::new();
    let mut redirects = 0u64;
    loop {
        let mut hs = headers.clone();
        if !own_cookie {
            let jar = get_cookies(core, vec![url.clone()]).unwrap_or_default();
            if !jar.is_empty() {
                hs.push(("cookie".into(), jar.iter().map(|c| format!("{}={}", c.name, c.value)).collect::<Vec<_>>().join("; ")));
            }
        }
        log.push(format!("→ {method} {url}"));
        for (k, v) in &hs {
            log.push(format!("  {k}: {v}"));
        }
        let mut attempt = 0;
        let res = loop {
            let left = deadline.map(|d| d.saturating_duration_since(Instant::now()));
            if left.is_some_and(|l| l.is_zero()) {
                return Err(ProtoError::timeout(timeout).with_log(log));
            }
            let mut b = with_tls(ureq::AgentBuilder::new().redirects(0), left);
            if let Some(left) = left {
                b = b.timeout(left);
            }
            let mut req = b.build().request(&method, &url);
            for (k, v) in &hs {
                req = req.set(k, v);
            }
            let r = match &body {
                Some(b) => req.send_bytes(b),
                None => req.call(),
            };
            match r {
                Ok(r) | Err(ureq::Error::Status(_, r)) => break r,
                Err(ureq::Error::Transport(t)) => {
                    if attempt < max_retries && matches!(t.kind(), ureq::ErrorKind::ConnectionFailed | ureq::ErrorKind::Io) {
                        attempt += 1;
                        log.push(format!("  retrying after: {t}"));
                        continue;
                    }
                    let timed_out = deadline.is_some_and(|d| Instant::now() >= d);
                    if timed_out {
                        return Err(ProtoError::timeout(timeout).with_log(log));
                    }
                    return Err(ProtoError::new(format!("apiRequestContext.fetch: {t}")).with_log(log));
                }
            }
        };
        let status = res.status();
        log.push(format!("← {status} {}", res.status_text()));
        // Set-Cookie answers go to the store, as if the page had made the request.
        let base = Url::parse(&url);
        if let Some(base) = &base {
            let (mut keep, mut drop_) = (Vec::new(), Vec::new());
            for h in res.all("set-cookie") {
                if let Some(c) = parse_set_cookie(h, base, now_secs()) {
                    if c.expires > 0.0 && c.expires <= now_secs() { drop_.push(c) } else { keep.push(c) }
                }
            }
            add(core, keep)?;
            delete(core, drop_)?;
        }
        let location = res.header("location").map(str::to_string);
        if (300..400).contains(&status)
            && let (Some(loc), Some(base)) = (location, &base)
            && max_redirects > 0
        {
            if redirects >= max_redirects {
                return Err(ProtoError::new("Max redirect count exceeded").with_log(log));
            }
            redirects += 1;
            url = base.join(&loc);
            if status == 303 && method != "HEAD" || (status == 301 || status == 302) && method == "POST" {
                method = "GET".into();
                body = None;
                headers.retain(|(k, _)| k != "content-type" && k != "content-length");
            }
            continue;
        }
        let final_url = url.clone();
        let status_text = res.status_text().to_string();
        let resp_headers: Vec<Value> =
            res.headers_names().iter().flat_map(|n| res.all(n).into_iter().map(move |v| json!({ "name": n, "value": v }))).collect();
        let mut data = Vec::new();
        let mut reader = res.into_reader().take(512 * 1024 * 1024);
        reader
            .read_to_end(&mut data)
            .map_err(|e| ProtoError::new(format!("apiRequestContext.fetch: reading the body: {e}")).with_log(log.clone()))?;
        if v["failOnStatusCode"].as_bool() == Some(true) && !(200..300).contains(&status) {
            return Err(ProtoError::new(format!("apiRequestContext.fetch: {status} {status_text}")).with_log(log));
        }
        let uid = format!("fetch@{}", core.next_id.fetch_add(1, Ordering::Relaxed));
        core.fetches.lock().unwrap().insert(uid.clone(), Fetched { body: data, log });
        return Ok(json!({ "response": {
            "fetchUid": uid, "url": final_url, "status": status, "statusText": status_text, "headers": resp_headers,
        }})
        .to_string());
    }
}

fn multipart(parts: &[Value], boundary: &str) -> Result<Vec<u8>, ProtoError> {
    let mut out = Vec::new();
    for p in parts {
        let name = p["name"].as_str().unwrap_or("");
        out.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        if let Some(f) = p.get("file").filter(|f| f.is_object()) {
            let fname = f["name"].as_str().unwrap_or("file");
            let mime = f["mimeType"].as_str().unwrap_or("application/octet-stream");
            out.extend_from_slice(
                format!(
                    "Content-Disposition: form-data; name=\"{}\"; filename=\"{}\"\r\nContent-Type: {mime}\r\n\r\n",
                    quote(name),
                    quote(fname)
                )
                .as_bytes(),
            );
            out.extend(B64.decode(f["buffer"].as_str().unwrap_or("")).map_err(|e| ProtoError::new(format!("fetch: multipart file: {e}")))?);
        } else {
            out.extend_from_slice(format!("Content-Disposition: form-data; name=\"{}\"\r\n\r\n", quote(name)).as_bytes());
            out.extend_from_slice(p["value"].as_str().unwrap_or("").as_bytes());
        }
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    Ok(out)
}

fn quote(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "%22").replace('\r', "%0D").replace('\n', "%0A")
}

/// `application/x-www-form-urlencoded` encoding, like `URLSearchParams`.
fn form_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The parts of an absolute URL the cookie and redirect rules need.
#[derive(Debug, Clone, PartialEq)]
pub struct Url {
    pub scheme: String,
    /// Lowercase host, without port or brackets' contents changed.
    pub host: String,
    /// `scheme://host[:port]`
    pub origin: String,
    /// Path without query or fragment; at least `/`.
    pub path: String,
}

impl Url {
    pub fn parse(s: &str) -> Option<Url> {
        let (scheme, rest) = s.split_once("://")?;
        let scheme = scheme.to_ascii_lowercase();
        if scheme.is_empty() || !scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) {
            return None;
        }
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let authority = &rest[..end];
        let hostport = authority.rsplit_once('@').map(|(_, h)| h).unwrap_or(authority);
        let host = if hostport.starts_with('[') {
            hostport[..hostport.find(']')? + 1].to_string()
        } else {
            hostport.split(':').next().unwrap_or("").to_string()
        }
        .to_ascii_lowercase();
        if host.is_empty() {
            return None;
        }
        let tail = &rest[end..];
        let path_end = tail.find(['?', '#']).unwrap_or(tail.len());
        let path = if tail[..path_end].is_empty() { "/".to_string() } else { tail[..path_end].to_string() };
        Some(Url { origin: format!("{scheme}://{}", hostport.to_ascii_lowercase()), scheme, host, path })
    }

    /// Resolves a `Location` value against this URL.
    pub fn join(&self, loc: &str) -> String {
        if Url::parse(loc).is_some() {
            loc.to_string()
        } else if let Some(r) = loc.strip_prefix("//") {
            format!("{}://{r}", self.scheme)
        } else if loc.starts_with('/') {
            format!("{}{loc}", self.origin)
        } else if loc.starts_with('?') {
            format!("{}{}{loc}", self.origin, self.path)
        } else {
            format!("{}{}{loc}", self.origin, &self.path[..self.path.rfind('/').map(|i| i + 1).unwrap_or(1)])
        }
    }
}

/// Parses one `Set-Cookie` value (RFC 6265 section 5.2) received from `url`. Returns None for cookies a
/// browser rejects (no name and value pair, or a Domain the host does not match).
pub fn parse_set_cookie(header: &str, url: &Url, now: f64) -> Option<NetCookie> {
    let mut parts = header.split(';');
    let pair = parts.next()?;
    let (name, value) = match pair.split_once('=') {
        Some((n, v)) => (n.trim(), v.trim()),
        None => ("", pair.trim()),
    };
    if name.is_empty() && value.is_empty() {
        return None;
    }
    let default_path = match url.path.rfind('/') {
        Some(0) | None => "/".to_string(),
        Some(i) => url.path[..i].to_string(),
    };
    let mut c = NetCookie {
        name: name.to_string(),
        value: value.to_string(),
        domain: url.host.clone(),
        path: default_path.clone(),
        expires: -1.0,
        http_only: false,
        secure: false,
        same_site: "Lax",
    };
    let mut max_age: Option<f64> = None;
    let mut expires: Option<f64> = None;
    for attr in parts {
        let (k, v) = match attr.split_once('=') {
            Some((k, v)) => (k.trim().to_ascii_lowercase(), v.trim()),
            None => (attr.trim().to_ascii_lowercase(), ""),
        };
        match k.as_str() {
            "expires" => expires = parse_http_date(v).or(expires),
            "max-age" => {
                if let Ok(n) = v.parse::<i64>() {
                    max_age = Some(if n <= 0 { 1.0 } else { now + n as f64 });
                }
            }
            "domain" if !v.is_empty() => {
                let d = v.trim_start_matches('.').to_ascii_lowercase();
                if url.host != d && !url.host.ends_with(&format!(".{d}")) {
                    return None;
                }
                c.domain = format!(".{d}");
            }
            "path" => c.path = if v.starts_with('/') { v.to_string() } else { default_path.clone() },
            "secure" => c.secure = true,
            "httponly" => c.http_only = true,
            "samesite" => {
                c.same_site = match v.to_ascii_lowercase().as_str() {
                    "strict" => "Strict",
                    "none" => "None",
                    _ => "Lax",
                }
            }
            _ => {}
        }
    }
    if let Some(e) = max_age.or(expires) {
        c.expires = e;
    }
    Some(c)
}

/// Parses the date formats servers send in `Expires` (RFC 6265 section 5.1.1): day of month, month
/// name, year and `hh:mm:ss` in any order, separated by delimiters. Returns Unix seconds.
pub fn parse_http_date(s: &str) -> Option<f64> {
    let (mut time, mut day, mut month, mut year) = (None, None, None, None);
    for tok in s.split(|c: char| !(c.is_ascii_alphanumeric() || c == ':')).filter(|t| !t.is_empty()) {
        if time.is_none() && tok.contains(':') {
            let n: Vec<u32> = tok.split(':').filter_map(|x| x.parse().ok()).collect();
            if n.len() == 3 {
                time = Some((n[0], n[1], n[2]));
                continue;
            }
        }
        if let Ok(n) = tok.parse::<i64>() {
            if day.is_none() && tok.len() <= 2 {
                day = Some(n);
            } else if year.is_none() && (tok.len() == 2 || tok.len() == 4) {
                year = Some(if n < 70 {
                    n + 2000
                } else if n < 100 {
                    n + 1900
                } else {
                    n
                });
            }
            continue;
        }
        if month.is_none() && tok.len() >= 3 {
            const M: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
            let t = tok[..3].to_ascii_lowercase();
            month = M.iter().position(|m| *m == t).map(|i| i as i64 + 1);
        }
    }
    let ((h, mi, se), d, m, y) = (time?, day?, month?, year?);
    if !(1..=31).contains(&d) || y < 1601 || h > 23 || mi > 59 || se > 59 {
        return None;
    }
    // Days from civil (Howard Hinnant).
    let (y2, m2) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * m2 + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some((days * 86_400 + h as i64 * 3600 + mi as i64 * 60 + se as i64) as f64)
}

/// The OS's TLS connector on Windows and macOS, made once.
#[cfg(any(windows, target_os = "macos", target_os = "ios"))]
fn with_tls(b: ureq::AgentBuilder, _left: Option<Duration>) -> ureq::AgentBuilder {
    static TLS: std::sync::OnceLock<Option<Arc<native_tls::TlsConnector>>> = std::sync::OnceLock::new();
    match TLS.get_or_init(|| native_tls::TlsConnector::new().ok().map(Arc::new)) {
        Some(tls) => b.tls_connector(tls.clone()),
        None => b,
    }
}

/// GIO's TLS on Linux, with the request's time left (see tls_gio.rs).
#[cfg(all(target_os = "linux", feature = "webkitgtk"))]
fn with_tls(b: ureq::AgentBuilder, left: Option<Duration>) -> ureq::AgentBuilder {
    b.tls_connector(super::tls_gio::GioTls::new(left))
}

/// Linux without a webview backend has no pages to make requests for: plain HTTP only.
#[cfg(all(target_os = "linux", not(feature = "webkitgtk")))]
fn with_tls(b: ureq::AgentBuilder, _left: Option<Duration>) -> ureq::AgentBuilder {
    b
}

/// ureq's own rustls elsewhere (Android).
#[cfg(not(any(windows, target_os = "macos", target_os = "ios", target_os = "linux")))]
fn with_tls(b: ureq::AgentBuilder, _left: Option<Duration>) -> ureq::AgentBuilder {
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_dates() {
        assert_eq!(parse_http_date("Wed, 21 Oct 2015 07:28:00 GMT"), Some(1_445_412_480.0));
        assert_eq!(parse_http_date("Wednesday, 21-Oct-15 07:28:00 GMT"), Some(1_445_412_480.0));
        assert_eq!(parse_http_date("Thu, 01 Jan 1970 00:00:00 GMT"), Some(0.0));
        assert_eq!(parse_http_date("nonsense"), None);
    }

    #[test]
    fn urls() {
        let u = Url::parse("https://User@Example.com:8443/a/b/c?x=1#f").unwrap();
        assert_eq!(
            (u.scheme.as_str(), u.host.as_str(), u.origin.as_str(), u.path.as_str()),
            ("https", "example.com", "https://example.com:8443", "/a/b/c")
        );
        assert_eq!(u.join("/z"), "https://example.com:8443/z");
        assert_eq!(u.join("d"), "https://example.com:8443/a/b/d");
        assert_eq!(u.join("//other.org/p"), "https://other.org/p");
        assert_eq!(u.join("http://x.y/"), "http://x.y/");
        assert_eq!(Url::parse("http://h").unwrap().path, "/");
        assert!(Url::parse("not a url").is_none());
    }

    #[test]
    fn set_cookie() {
        let u = Url::parse("https://www.example.com/app/page").unwrap();
        let c = parse_set_cookie("sid=abc; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age=60", &u, 1000.0).unwrap();
        assert_eq!(
            c,
            NetCookie {
                name: "sid".into(),
                value: "abc".into(),
                domain: "www.example.com".into(),
                path: "/".into(),
                expires: 1060.0,
                http_only: true,
                secure: true,
                same_site: "Strict"
            }
        );
        let c = parse_set_cookie("a=1; Domain=.example.com", &u, 0.0).unwrap();
        assert_eq!((c.domain.as_str(), c.path.as_str(), c.expires), (".example.com", "/app", -1.0));
        assert!(parse_set_cookie("a=1; Domain=other.com", &u, 0.0).is_none());
        let c = parse_set_cookie("gone=; Expires=Thu, 01 Jan 1970 00:00:00 GMT", &u, 50.0).unwrap();
        assert_eq!(c.expires, 0.0);
        let c = parse_set_cookie("old=1; Max-Age=0", &u, 50.0).unwrap();
        assert_eq!(c.expires, 1.0);
    }

    #[test]
    fn set_network_cookie() {
        let c = normalize_set_cookie(&json!({ "name": "a", "value": "b", "url": "https://x.org/p/q" })).unwrap();
        assert_eq!((c.domain.as_str(), c.path.as_str(), c.secure, c.same_site, c.expires), ("x.org", "/p/", true, "Lax", -1.0));
        let c =
            normalize_set_cookie(&json!({ "name": "a", "value": "b", "domain": ".x.org", "path": "/", "expires": 5, "sameSite": "None" }))
                .unwrap();
        assert_eq!((c.domain.as_str(), c.expires, c.same_site), (".x.org", 5.0, "None"));
        assert!(normalize_set_cookie(&json!({ "name": "a", "value": "b" })).is_err());
    }

    #[test]
    fn encodings() {
        assert_eq!(form_encode("a b&c=d/é"), "a+b%26c%3Dd%2F%C3%A9");
        let body = multipart(&[json!({ "name": "f", "value": "v" })], "B").unwrap();
        assert_eq!(String::from_utf8(body).unwrap(), "--B\r\nContent-Disposition: form-data; name=\"f\"\r\n\r\nv\r\n--B--\r\n");
    }
}
