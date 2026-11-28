//! 前置 / 后置脚本执行器。
//!
//! 脚本运行在 sidecar 内嵌的 QuickJS 中，不进 UI 的 iframe 沙箱。
//! 脚本只能触碰本次请求的 url / headers / body、变量，以及响应快照；
//! 没有 require 的真实模块加载、fetch、fs，也没有进程能力。
//!
//! 实现分两层：
//!   * Rust 侧只做「数据面」——读写请求/响应/变量，导出 __wpa* 底层函数；
//!   * JS 侧（COMMON_PREFIX）做「API 面」——把底层函数包成 Apifox/Postman 风格的
//!     pm.request.headers.add/get/all、pm.test、pm.expect、require('crypto-js') 等。
//! 这样加一个兼容 API 只需要改一段 JS，不用重新设计 FFI。

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use hmac::{Hmac, Mac};
use md5::Md5;
use rquickjs::convert::Coerced;
use rquickjs::function::{Opt, Rest};
use rquickjs::{Context, Ctx, FromJs, Function, Object, Runtime, Value};
use serde_json::{json, Map, Value as Json};
use sha2::{Digest, Sha256};

type StdString = std::string::String;

#[derive(Clone, Debug, Default)]
pub struct ScriptVars {
    pub globals: HashMap<StdString, StdString>,
    pub environment: HashMap<StdString, StdString>,
    pub file: HashMap<StdString, StdString>,
    /// 本次请求内有效的临时变量，不回写 UI。
    pub runtime: HashMap<StdString, StdString>,
}

impl ScriptVars {
    pub fn from_json(v: &Json) -> Self {
        let read = |key: &str| -> HashMap<StdString, StdString> {
            v.get(key)
                .and_then(Json::as_object)
                .map(|m| {
                    m.iter()
                        .map(|(k, val)| (k.clone(), json_as_text(val)))
                        .collect()
                })
                .unwrap_or_default()
        };
        Self {
            globals: read("globals"),
            environment: read("environment"),
            file: read("file"),
            runtime: HashMap::new(),
        }
    }

    pub fn to_json(&self) -> Json {
        json!({
            "globals": map_json(&self.globals),
            "environment": map_json(&self.environment),
        })
    }

    fn get(&self, key: &str) -> Option<StdString> {
        self.runtime
            .get(key)
            .or_else(|| self.globals.get(key))
            .or_else(|| self.environment.get(key))
            .or_else(|| self.file.get(key))
            .cloned()
    }
}

#[derive(Clone, Debug, Default)]
pub struct ScriptRequest {
    pub method: StdString,
    pub url: StdString,
    pub headers: Vec<(StdString, StdString)>,
    pub body: StdString,
}

#[derive(Clone, Debug, Default)]
pub struct ScriptReport {
    pub vars: ScriptVars,
    pub logs: Vec<StdString>,
    pub tests: Vec<Json>,
    pub error: Option<StdString>,
}

impl ScriptReport {
    pub fn to_json(&self) -> Json {
        json!({
            "vars": self.vars.to_json(),
            "logs": self.logs,
            "tests": self.tests,
            "error": self.error,
        })
    }
}

fn json_as_text(v: &Json) -> StdString {
    match v {
        Json::Null => StdString::new(),
        Json::String(s) => s.clone(),
        Json::Bool(b) => b.to_string(),
        Json::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

fn map_json(m: &HashMap<StdString, StdString>) -> Json {
    let mut out = Map::new();
    for (k, v) in m {
        out.insert(k.clone(), Json::String(v.clone()));
    }
    Json::Object(out)
}

fn kv_json(pairs: &[(StdString, StdString)]) -> StdString {
    let mut out = Map::new();
    for (k, v) in pairs {
        out.insert(k.clone(), Json::String(v.clone()));
    }
    Json::Object(out).to_string()
}

fn snapshot(report: &Rc<RefCell<ScriptReport>>) -> ScriptReport {
    report.borrow().clone()
}

fn value_text<'a>(ctx: &Ctx<'a>, v: Value<'a>) -> StdString {
    match Coerced::<StdString>::from_js(ctx, v) {
        Ok(s) => s.0,
        Err(_) => StdString::new(),
    }
}

fn hash_hex(kind: &str, input: &str, key: &str) -> StdString {
    match kind {
        "md5" => hex::encode(Md5::digest(input.as_bytes())),
        "sha1" => hex::encode(sha1::Sha1::digest(input.as_bytes())),
        "sha256" => hex::encode(Sha256::digest(input.as_bytes())),
        "hmac-md5" => {
            let mut mac = Hmac::<Md5>::new_from_slice(key.as_bytes()).expect("hmac key");
            mac.update(input.as_bytes());
            hex::encode(mac.finalize().into_bytes())
        }
        "hmac-sha256" => {
            let mut mac = Hmac::<Sha256>::new_from_slice(key.as_bytes()).expect("hmac key");
            mac.update(input.as_bytes());
            hex::encode(mac.finalize().into_bytes())
        }
        _ => StdString::new(),
    }
}

/// CryptoJS 的最小兼容层：底层返回十六进制字符串，JS 侧再包一层
/// 让 CryptoJS.MD5(x).toString() 这种常见写法天然可用。
fn install_crypto(ctx: &Ctx<'_>) -> rquickjs::Result<()> {
    let crypto = Object::new(ctx.clone())?;
    for (name, kind) in [
        ("__MD5", "md5"),
        ("__SHA1", "sha1"),
        ("__SHA256", "sha256"),
        ("__HmacMD5", "hmac-md5"),
        ("__HmacSHA256", "hmac-sha256"),
    ] {
        let k: &'static str = match kind {
            "md5" => "md5",
            "sha1" => "sha1",
            "sha256" => "sha256",
            "hmac-md5" => "hmac-md5",
            _ => "hmac-sha256",
        };
        let f = Function::new(
            ctx.clone(),
            move |text: Coerced<StdString>, key: Opt<Coerced<StdString>>| {
                hash_hex(k, &text.0, key.0.map(|x| x.0).unwrap_or_default().as_str())
            },
        )?;
        crypto.set(name, f)?;
    }
    let enc = Object::new(ctx.clone())?;
    let hex = Object::new(ctx.clone())?;
    hex.set(
        "stringify",
        Function::new(ctx.clone(), |text: Coerced<StdString>| {
            hex::encode(text.0.as_bytes())
        })?,
    )?;
    let b64 = Object::new(ctx.clone())?;
    b64.set(
        "stringify",
        Function::new(ctx.clone(), |text: Coerced<StdString>| {
            base64::Engine::encode(&base64::engine::general_purpose::STANDARD, text.0.as_bytes())
        })?,
    )?;
    b64.set(
        "parse",
        Function::new(ctx.clone(), |text: Coerced<StdString>| {
            match base64::Engine::decode(
                &base64::engine::general_purpose::STANDARD,
                text.0.as_bytes(),
            ) {
                Ok(b) => StdString::from_utf8_lossy(&b).into_owned(),
                Err(_) => StdString::new(),
            }
        })?,
    )?;
    enc.set("Hex", hex)?;
    enc.set("Base64", b64)?;
    crypto.set("enc", enc)?;
    ctx.globals().set("CryptoJS", crypto)?;

    // atob / btoa：QuickJS 标准库没有，脚本里很常见
    ctx.globals().set(
        "atob",
        Function::new(ctx.clone(), |text: Coerced<StdString>| {
            match base64::Engine::decode(
                &base64::engine::general_purpose::STANDARD,
                text.0.as_bytes(),
            ) {
                Ok(b) => StdString::from_utf8_lossy(&b).into_owned(),
                Err(_) => StdString::new(),
            }
        })?,
    )?;
    ctx.globals().set(
        "btoa",
        Function::new(ctx.clone(), |text: Coerced<StdString>| {
            base64::Engine::encode(&base64::engine::general_purpose::STANDARD, text.0.as_bytes())
        })?,
    )?;
    Ok(())
}

fn install_console(ctx: &Ctx<'_>, report: Rc<RefCell<ScriptReport>>) -> rquickjs::Result<()> {
    let console = Object::new(ctx.clone())?;
    for name in ["log", "info", "warn", "error", "debug"] {
        let r = report.clone();
        let is_err = name == "error" || name == "warn";
        console.set(
            name,
            Function::new(ctx.clone(), move |args: Rest<Coerced<StdString>>| {
                let mut parts: Vec<StdString> = args.0.into_iter().map(|x| x.0).collect();
                if is_err {
                    parts.insert(0, format!("[{name}]"));
                }
                r.borrow_mut().logs.push(parts.join(" "));
            })?,
        )?;
    }
    ctx.globals().set("console", console)?;
    Ok(())
}

fn install_client(ctx: &Ctx<'_>, report: Rc<RefCell<ScriptReport>>) -> rquickjs::Result<()> {
    let client = Object::new(ctx.clone())?;
    {
        let r = report.clone();
        client.set(
            "test",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'_>, name: Coerced<StdString>, f: Function<'_>| {
                    let passed = match f.call::<(), ()>(()) {
                        Ok(_) => true,
                        Err(_) => {
                            let _ = ctx.catch();
                            false
                        }
                    };
                    r.borrow_mut()
                        .tests
                        .push(json!({ "name": name.0, "passed": passed }));
                },
            )?,
        )?;
    }
    {
        let r = report.clone();
        client.set(
            "assert",
            Function::new(
                ctx.clone(),
                move |cond: Coerced<bool>, message: Opt<Coerced<StdString>>| {
                    let truthy = cond.0;
                    r.borrow_mut().tests.push(json!({
                        "name": message.0.map(|m| m.0).unwrap_or_else(|| "assert".into()),
                        "passed": truthy,
                    }));
                },
            )?,
        )?;
    }
    ctx.globals().set("client", client)?;
    Ok(())
}

/// 变量作用域对象：__set/__get/__unset/__clear/__json，外层 JS 再包 toObject/replaceIn。
fn install_scope<'a>(
    ctx: &Ctx<'a>,
    parent: &Object<'a>,
    scope: &'static str,
    report: Rc<RefCell<ScriptReport>>,
) -> rquickjs::Result<()> {
    let obj = Object::new(ctx.clone())?;
    {
        let r = report.clone();
        obj.set(
            "__set",
            Function::new(
                ctx.clone(),
                move |name: Coerced<StdString>, value: Coerced<StdString>| {
                    let mut guard = r.borrow_mut();
                    if scope == "globals" {
                        guard.vars.globals.insert(name.0, value.0);
                    } else {
                        guard.vars.environment.insert(name.0, value.0);
                    }
                },
            )?,
        )?;
    }
    {
        let r = report.clone();
        obj.set(
            "__get",
            Function::new(ctx.clone(), move |name: Coerced<StdString>| {
                let guard = r.borrow();
                let m = if scope == "globals" {
                    &guard.vars.globals
                } else {
                    &guard.vars.environment
                };
                m.get(&name.0).cloned().unwrap_or_default()
            })?,
        )?;
    }
    {
        let r = report.clone();
        obj.set(
            "__unset",
            Function::new(ctx.clone(), move |name: Coerced<StdString>| {
                let mut guard = r.borrow_mut();
                let m = if scope == "globals" {
                    &mut guard.vars.globals
                } else {
                    &mut guard.vars.environment
                };
                m.remove(&name.0);
            })?,
        )?;
    }
    {
        let r = report.clone();
        obj.set(
            "__clear",
            Function::new(ctx.clone(), move || {
                let mut guard = r.borrow_mut();
                let m = if scope == "globals" {
                    &mut guard.vars.globals
                } else {
                    &mut guard.vars.environment
                };
                m.clear();
            })?,
        )?;
    }
    {
        let r = report.clone();
        obj.set(
            "__json",
            Function::new(ctx.clone(), move || {
                let guard = r.borrow();
                let m = if scope == "globals" {
                    &guard.vars.globals
                } else {
                    &guard.vars.environment
                };
                map_json(m).to_string()
            })?,
        )?;
    }
    parent.set(scope, obj)?;
    Ok(())
}

fn install_pm(
    ctx: &Ctx<'_>,
    report: Rc<RefCell<ScriptReport>>,
    request: Option<Rc<RefCell<ScriptRequest>>>,
    headers: Option<Rc<RefCell<Vec<(StdString, StdString)>>>>,
    response: Option<Rc<RefCell<Json>>>,
) -> rquickjs::Result<()> {
    let pm = Object::new(ctx.clone())?;

    install_scope(ctx, &pm, "globals", report.clone())?;
    install_scope(ctx, &pm, "environment", report.clone())?;

    // pm.variables：本次请求内的运行时变量，优先级最高，不回写
    {
        let vars = Object::new(ctx.clone())?;
        let r = report.clone();
        vars.set(
            "__get",
            Function::new(ctx.clone(), move |name: Coerced<StdString>| {
                r.borrow().vars.get(&name.0).unwrap_or_default()
            })?,
        )?;
        let r = report.clone();
        vars.set(
            "__set",
            Function::new(
                ctx.clone(),
                move |name: Coerced<StdString>, value: Coerced<StdString>| {
                    r.borrow_mut().vars.runtime.insert(name.0, value.0);
                },
            )?,
        )?;
        let r = report.clone();
        vars.set(
            "__unset",
            Function::new(ctx.clone(), move |name: Coerced<StdString>| {
                r.borrow_mut().vars.runtime.remove(&name.0);
            })?,
        )?;
        pm.set("variables", vars)?;
    }

    if let Some(req) = request {
        let obj = Object::new(ctx.clone())?;
        let rs = req.clone();
        obj.set("getUrl", Function::new(ctx.clone(), move || rs.borrow().url.clone())?)?;
        let rs = req.clone();
        obj.set(
            "setUrl",
            Function::new(ctx.clone(), move |v: Coerced<StdString>| {
                rs.borrow_mut().url = v.0;
            })?,
        )?;
        let rs = req.clone();
        obj.set("getMethod", Function::new(ctx.clone(), move || rs.borrow().method.clone())?)?;
        let rs = req.clone();
        obj.set(
            "setMethod",
            Function::new(ctx.clone(), move |v: Coerced<StdString>| {
                rs.borrow_mut().method = v.0.to_uppercase();
            })?,
        )?;
        let rs = req.clone();
        obj.set("getBody", Function::new(ctx.clone(), move || rs.borrow().body.clone())?)?;
        let rs = req.clone();
        obj.set(
            "setBody",
            Function::new(ctx.clone(), move |v: Coerced<StdString>| {
                rs.borrow_mut().body = v.0;
            })?,
        )?;

        let hs = headers.expect("headers state");
        let h = Object::new(ctx.clone())?;
        {
            let s = hs.clone();
            h.set(
                "__get",
                Function::new(ctx.clone(), move |name: Coerced<StdString>| {
                    let guard = s.borrow();
                    for (k, v) in guard.iter() {
                        if k.eq_ignore_ascii_case(&name.0) {
                            return v.clone();
                        }
                    }
                    StdString::new()
                })?,
            )?;
        }
        {
            let s = hs.clone();
            h.set(
                "__has",
                Function::new(ctx.clone(), move |name: Coerced<StdString>| {
                    s.borrow().iter().any(|(k, _)| k.eq_ignore_ascii_case(&name.0))
                })?,
            )?;
        }
        {
            let s = hs.clone();
            h.set(
                "__upsert",
                Function::new(
                    ctx.clone(),
                    move |name: Coerced<StdString>, value: Coerced<StdString>| {
                        let mut guard = s.borrow_mut();
                        if let Some(item) =
                            guard.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(&name.0))
                        {
                            item.1 = value.0;
                        } else {
                            guard.push((name.0, value.0));
                        }
                    },
                )?,
            )?;
        }
        {
            let s = hs.clone();
            h.set(
                "__add",
                Function::new(
                    ctx.clone(),
                    move |name: Coerced<StdString>, value: Coerced<StdString>| {
                        s.borrow_mut().push((name.0, value.0));
                    },
                )?,
            )?;
        }
        {
            let s = hs.clone();
            h.set(
                "__remove",
                Function::new(ctx.clone(), move |name: Coerced<StdString>| {
                    s.borrow_mut().retain(|(k, _)| !k.eq_ignore_ascii_case(&name.0));
                })?,
            )?;
        }
        {
            let s = hs.clone();
            h.set(
                "__json",
                Function::new(ctx.clone(), move || kv_json(&s.borrow())),
            )?;
        }
        obj.set("headers", h)?;
        pm.set("request", obj)?;
    }

    if let Some(resp) = response {
        let obj = Object::new(ctx.clone())?;
        {
            let r = resp.borrow();
            obj.set("code", r.get("status").and_then(Json::as_u64).unwrap_or(0) as f64)?;
            obj.set("status", r.get("statusText").and_then(Json::as_str).unwrap_or(""))?;
            obj.set("text", r.get("body").and_then(Json::as_str).unwrap_or(""))?;
            obj.set("time", r.get("timeMs").and_then(Json::as_u64).unwrap_or(0) as f64)?;
            obj.set("size", r.get("size").and_then(Json::as_u64).unwrap_or(0) as f64)?;
        }
        let r2 = resp.clone();
        obj.set(
            "jsonText",
            Function::new(ctx.clone(), move || {
                r2.borrow()
                    .get("body")
                    .and_then(Json::as_str)
                    .unwrap_or("")
                    .to_string()
            })?,
        )?;
        let rh = Object::new(ctx.clone())?;
        {
            let r = resp.clone();
            rh.set(
                "__get",
                Function::new(ctx.clone(), move |name: Coerced<StdString>| {
                    let guard = r.borrow();
                    guard
                        .get("headers")
                        .and_then(Json::as_object)
                        .and_then(|m| {
                            m.iter()
                                .find(|(k, _)| k.eq_ignore_ascii_case(&name.0))
                                .and_then(|(_, v)| v.as_str().map(|s| s.to_string()))
                        })
                        .unwrap_or_default()
                })?,
            )?;
        }
        {
            let r = resp.clone();
            rh.set(
                "__has",
                Function::new(ctx.clone(), move |name: Coerced<StdString>| {
                    r.borrow()
                        .get("headers")
                        .and_then(Json::as_object)
                        .map(|m| m.keys().any(|k| k.eq_ignore_ascii_case(&name.0)))
                        .unwrap_or(false)
                })?,
            )?;
        }
        {
            let r = resp.clone();
            rh.set(
                "__json",
                Function::new(ctx.clone(), move || {
                    let guard = r.borrow();
                    guard
                        .get("headers")
                        .cloned()
                        .unwrap_or_else(|| Json::Object(Map::new()))
                        .to_string()
                })?,
            )?;
        }
        obj.set("headers", rh)?;
        pm.set("response", obj)?;
    }

    ctx.globals().set("pm", pm)?;
    Ok(())
}

/// 所有脚本都先注入的兼容层（API 面都在这里，尽量别下沉到 Rust）。
pub const COMMON_PREFIX: &str = r#"
/* ---- CryptoJS：把底层十六进制函数包成 Apifox/Postman 习惯的样子 ---- */
if (typeof CryptoJS !== 'undefined') {
  ['MD5','SHA1','SHA256','HmacMD5','HmacSHA256'].forEach(function (n) {
    var raw = CryptoJS['__' + n];
    if (raw) CryptoJS[n] = function () { return raw.apply(null, arguments); };
  });
}

/* ---- require：只认 crypto-js，其余给明确报错 ---- */
if (typeof require === 'undefined') {
  var require = function (name) {
    var n = String(name || '').toLowerCase();
    if (n === 'crypto-js' || n.indexOf('crypto-js/') === 0) return CryptoJS;
    throw new Error("脚本里不支持 require('" + name + "')：当前运行时只提供 CryptoJS、JSON、Math、Date");
  };
}

/* ---- 通用小工具 ---- */
function __wpaKv(a, b) {
  if (a && typeof a === 'object') {
    var k = (a.key !== undefined) ? a.key : a.name;
    var v = (a.value !== undefined) ? a.value : '';
    return { key: String(k), value: String(v) };
  }
  return { key: String(a), value: (b === undefined ? '' : String(b)) };
}
function __wpaParse(text) {
  try { return JSON.parse(text || '{}'); } catch (e) { return {}; }
}
function __wpaHeaderApi(native) {
  var api = {};
  api.get = function (name) { return native.__get(String(name)); };
  api.has = function (name) { return !!native.__has(String(name)); };
  api.add = function (a, b) { var kv = __wpaKv(a, b); native.__add(kv.key, kv.value); return api; };
  api.append = api.add;
  api.upsert = function (a, b) { var kv = __wpaKv(a, b); native.__upsert(kv.key, kv.value); return api; };
  api.set = api.upsert;
  api.remove = function (name) { native.__remove(String(name)); return api; };
  api.toObject = function () { return __wpaParse(native.__json()); };
  api.all = function () {
    var o = api.toObject(), out = [];
    for (var k in o) out.push({ key: k, value: o[k] });
    return out;
  };
  api.keys = function () { var o = api.toObject(); return Object.keys(o); };
  api.values = function () { var o = api.toObject(); return Object.keys(o).map(function (k) { return o[k]; }); };
  api.count = function () { return Object.keys(api.toObject()).length; };
  api.each = function (fn) { api.all().forEach(function (h) { fn(h); }); };
  return api;
}
function __wpaScopeApi(native) {
  var api = {};
  api.set = function (name, value) { native.__set(String(name), String(value)); return api; };
  api.get = function (name) {
    var v = native.__get(String(name));
    return (v === '' || v === undefined) ? undefined : v;
  };
  api.unset = function (name) { native.__unset(String(name)); return api; };
  api.clear = function () { native.__clear(); return api; };
  api.toObject = function () { return __wpaParse(native.__json()); };
  api.has = function (name) { return api.toObject().hasOwnProperty(String(name)); };
  api.replaceIn = function (text) {
    var all = Object.assign({}, api.toObject());
    if (pm.variables && pm.variables.toObject) Object.assign(all, pm.variables.toObject());
    return String(text === undefined ? '' : text).replace(/\{\{\s*([^{}]+?)\s*\}\}/g, function (m, k) {
      return all[k] !== undefined ? all[k] : m;
    });
  };
  return api;
}

/* ---- pm.request.headers / pm.response.headers ---- */
if (typeof pm !== 'undefined') {
  if (pm.request && pm.request.headers) {
    pm.request.headers = __wpaHeaderApi(pm.request.headers);
    /* Apifox 里 pm.request.body 是对象：body.raw 才是正文文本。
     * 同时保留字符串语义（toString/valueOf），"a" + pm.request.body 也不会出错。 */
    var __wpaBody = {
      mode: 'raw',
      get raw() { return pm.request.getBody(); },
      set raw(v) { pm.request.setBody(String(v)); },
      toString: function () { return pm.request.getBody(); },
      valueOf: function () { return pm.request.getBody(); }
    };
    Object.defineProperty(pm.request, 'url', {
      configurable: true,
      get: function () { return pm.request.getUrl(); },
      set: function (v) { pm.request.setUrl(String(v)); }
    });
    Object.defineProperty(pm.request, 'method', {
      configurable: true,
      get: function () { return pm.request.getMethod(); },
      set: function (v) { pm.request.setMethod(String(v)); }
    });
    Object.defineProperty(pm.request, 'body', {
      configurable: true,
      get: function () { return __wpaBody; },
      set: function (v) {
        if (v === null || v === undefined) { pm.request.setBody(''); return; }
        if (typeof v === 'string') { pm.request.setBody(v); return; }
        if (v.raw !== undefined) { pm.request.setBody(String(v.raw)); return; }
        pm.request.setBody(String(v));
      }
    });
  }
  if (pm.response) {
    if (pm.response.headers) pm.response.headers = __wpaHeaderApi(pm.response.headers);
    pm.response.json = function () { return JSON.parse(pm.response.jsonText()); };
  }

  /* ---- 变量作用域 ---- */
  if (pm.globals) pm.globals = __wpaScopeApi(pm.globals);
  if (pm.environment) pm.environment = __wpaScopeApi(pm.environment);
  if (pm.variables) {
    var __varsNative = pm.variables;
    pm.variables = __wpaScopeApi(__varsNative);
    pm.variables.toObject = function () { return {}; };
    pm.variables.replaceIn = function (text) {
      var all = {};
      if (pm.globals) Object.assign(all, pm.globals.toObject());
      if (pm.environment) Object.assign(all, pm.environment.toObject());
      return String(text === undefined ? '' : text).replace(/\{\{\s*([^{}]+?)\s*\}\}/g, function (m, k) {
        return all[k] !== undefined ? all[k] : m;
      });
    };
  }

  /* ---- pm.test / pm.expect（chai 精简版）---- */
  pm.test = function (name, fn) { client.test(name, fn); };

  pm.expect = function (actual) {
    var negate = false, deep = false;
    var api = {};
    function fail(msg) { throw new Error((negate ? 'Not expected: ' : 'Expected: ') + msg); }
    function check(cond, msg) { if (negate ? cond : !cond) fail(msg); }
    function show(v) { try { return JSON.stringify(v); } catch (e) { return String(v); } }
    Object.defineProperty(api, 'not', { get: function () { negate = !negate; return api; } });
    Object.defineProperty(api, 'deep', { get: function () { deep = true; return api; } });
    ['to','be','been','is','that','which','and','has','have','with','at','of','same','but','does','still','also'].forEach(function (k) {
      Object.defineProperty(api, k, { get: function () { return api; } });
    });
    api.equal = api.equals = api.eq = function (v) {
      check(deep ? show(actual) === show(v) : actual === v, show(actual) + ' to equal ' + show(v));
      return api;
    };
    api.eql = function (v) {
      check(show(actual) === show(v), show(actual) + ' to deeply equal ' + show(v));
      return api;
    };
    api.include = api.contains = api.includes = function (v) {
      var ok = typeof actual === 'string' ? actual.indexOf(v) >= 0
        : Array.isArray(actual) ? actual.some(function (x) { return x === v || show(x) === show(v); })
        : !!actual && Object.prototype.hasOwnProperty.call(actual, v);
      check(ok, show(actual) + ' to include ' + show(v));
      return api;
    };
    api.above = api.gt = api.greaterThan = function (n) { check(actual > n, actual + ' to be above ' + n); return api; };
    api.below = api.lt = api.lessThan = function (n) { check(actual < n, actual + ' to be below ' + n); return api; };
    api.least = api.gte = function (n) { check(actual >= n, actual + ' to be at least ' + n); return api; };
    api.most = api.lte = function (n) { check(actual <= n, actual + ' to be at most ' + n); return api; };
    api.within = function (a, b) { check(actual >= a && actual <= b, actual + ' to be within ' + a + '..' + b); return api; };
    api.match = function (re) { check(new RegExp(re).test(String(actual)), show(actual) + ' to match ' + re); return api; };
    api.property = function (name, val) {
      var has = actual !== null && actual !== undefined && Object.prototype.hasOwnProperty.call(actual, name);
      check(has && (val === undefined || show(actual[name]) === show(val)), show(actual) + ' to have property ' + name);
      return api;
    };
    api.lengthOf = api.length = function (n) { check(actual != null && actual.length === n, show(actual) + ' to have length ' + n); return api; };
    api.a = api.an = function (type) {
      var t = String(type).toLowerCase(), ok;
      if (t === 'array') ok = Array.isArray(actual);
      else if (t === 'null') ok = actual === null;
      else if (t === 'object') ok = actual !== null && typeof actual === 'object' && !Array.isArray(actual);
      else ok = typeof actual === t;
      check(ok, show(actual) + ' to be a ' + type);
      return api;
    };
    api.instanceOf = function (ctor) { check(actual instanceof ctor, show(actual) + ' to be an instance'); return api; };
    api.oneOf = function (list) { check(list.indexOf(actual) >= 0, show(actual) + ' to be one of ' + show(list)); return api; };
    api.closeTo = function (n, d) { check(Math.abs(actual - n) <= d, actual + ' to be close to ' + n); return api; };
    ['ok','true','false','null','undefined','NaN','empty','exist'].forEach(function (flag) {
      Object.defineProperty(api, flag, {
        get: function () {
          var ok;
          if (flag === 'ok') ok = !!actual;
          else if (flag === 'true') ok = actual === true;
          else if (flag === 'false') ok = actual === false;
          else if (flag === 'null') ok = actual === null;
          else if (flag === 'undefined') ok = actual === undefined;
          else if (flag === 'NaN') ok = typeof actual === 'number' && isNaN(actual);
          else if (flag === 'exist') ok = actual !== null && actual !== undefined;
          else ok = actual == null ? true : (actual.length !== undefined ? actual.length === 0 : Object.keys(actual).length === 0);
          check(ok, show(actual) + ' to be ' + flag);
          return api;
        }
      });
    });
    return api;
  };

  pm.info = pm.info || { eventName: (pm.request && !pm.response) ? 'prerequest' : 'test', requestName: '', iteration: 0 };

  pm.sendRequest = function () {
    throw new Error('脚本里暂不支持 pm.sendRequest（需要子请求能力，当前版本未开放）');
  };
}

/* ---- 错误捕获：前端 try/catch 的出口 ---- */
function __wpaCaptureError(e) {
  try {
    var name = (e && e.name) ? String(e.name) : '';
    var msg;
    if (e && e.message !== undefined) msg = String(e.message);
    else msg = String(e);
    var stack = '';
    try { stack = (e && e.stack) ? String(e.stack) : ''; } catch (_) {}
    var line = 0;
    try { if (e && typeof e.lineNumber === 'number') line = e.lineNumber; } catch (_) {}
    __wpaErrorMessage = (name ? name + ': ' : '') + msg;
    __wpaErrorLine = line;
    __wpaErrorStack = stack;
  } catch (_) {
    __wpaErrorMessage = '脚本执行失败（无法读取错误信息）';
  }
}
var __wpaErrorMessage = '';
var __wpaErrorLine = 0;
var __wpaErrorStack = '';
"#;

/// 把用户脚本包在 try/catch 里执行：行号不变，出错能拿到 message / stack / 行号。
fn eval_script(ctx: &Ctx<'_>, phase_prefix: &str, script: &str, report: &Rc<RefCell<ScriptReport>>) {
    // 兼容层 + 阶段前缀单独求值：前缀自身的问题不能混进用户脚本的诊断
    let mut prefix_errs: Vec<StdString> = Vec::new();
    for part in [COMMON_PREFIX, phase_prefix] {
        if part.trim().is_empty() {
            continue;
        }
        if ctx.eval::<Value, _>(part).is_err() {
            let v = ctx.catch();
            let msg = value_text(ctx, v);
            prefix_errs.push(if msg.is_empty() { "插件脚本层初始化失败".into() } else { msg });
        }
    }
    if !prefix_errs.is_empty() {
        report.borrow_mut().error = Some(format!(
            "插件脚本层初始化失败：{}",
            prefix_errs.join("；")
        ));
        return;
    }

    // try{ 紧贴脚本第一行、收尾另起一行：用户脚本的行号保持 1:1
    let wrapped = format!("try{{{}\n}}catch(__wpaE){{ __wpaCaptureError(__wpaE); }}", script);
    if ctx.eval::<Value, _>(wrapped.as_str()).is_err() {
        // 语法错误等「连 try 都没进去」的情况
        let v = ctx.catch();
        let msg = value_text(ctx, v);
        report.borrow_mut().error = Some(if msg.is_empty() {
            "脚本语法错误，无法执行".into()
        } else {
            format!("脚本语法错误：{msg}")
        });
        return;
    }

    let msg = read_global_text(ctx, "__wpaErrorMessage");
    if msg.is_empty() {
        return;
    }
    let stack = read_global_text(ctx, "__wpaErrorStack");
    let line_hint = read_global_number(ctx, "__wpaErrorLine") as usize;
    let line = if line_hint > 0 {
        line_hint
    } else {
        parse_line_from_stack(&stack)
    };
    let mut out = msg;
    if let Some(src) = script_line(script, line) {
        out.push_str(&format!("\n  第 {line} 行：{src}"));
    }
    let brief = brief_stack(&stack);
    if !brief.is_empty() {
        out.push('\n');
        out.push_str(&brief);
    }
    report.borrow_mut().error = Some(out);
}

fn read_global_text(ctx: &Ctx<'_>, name: &str) -> StdString {
    ctx.globals()
        .get::<_, Coerced<StdString>>(name)
        .map(|c| c.0)
        .unwrap_or_default()
}

fn read_global_number(ctx: &Ctx<'_>, name: &str) -> f64 {
    ctx.globals().get::<_, f64>(name).unwrap_or(0.0)
}

fn script_line(script: &str, line: usize) -> Option<StdString> {
    if line == 0 {
        return None;
    }
    script
        .lines()
        .nth(line - 1)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// QuickJS 的 stack 形如 "    at <eval> (eval_script:2:9)"（文件:行:列），
/// 取第一帧的行号；也兼容只有 "file:line" 的形式。
fn parse_line_from_stack(stack: &str) -> usize {
    let num = |s: &str| -> Option<usize> {
        let t: StdString = s.chars().take_while(|c| c.is_ascii_digit()).collect();
        if t.is_empty() { None } else { t.parse().ok() }
    };
    for raw in stack.lines() {
        let line = raw.trim();
        if !line.starts_with("at ") {
            continue;
        }
        // 优先看括号里的 "file:line:col"
        let inner = match (line.find('('), line.rfind(')')) {
            (Some(a), Some(b)) if b > a => &line[a + 1..b],
            _ => line,
        };
        let parts: Vec<&str> = inner.split(':').collect();
        if parts.len() >= 2 {
            if let Some(n) = num(parts[parts.len() - 2]) {
                return n;
            }
        }
        if let Some(last) = parts.last() {
            if let Some(n) = num(last) {
                return n;
            }
        }
    }
    0
}

fn brief_stack(stack: &str) -> StdString {
    stack
        .lines()
        .filter(|l| l.trim_start().starts_with("at "))
        .take(3)
        .map(|l| format!("  {}", l.trim()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// 把 getUrl/setUrl 之类的底层函数包装成属性访问的部分（其余在 COMMON_PREFIX）。
pub fn script_prefix(has_request: bool) -> &'static str {
    if has_request {
        ""
    } else {
        ""
    }
}

/// 运行前置脚本：脚本可以改 pm.request.url / body / headers / method 和变量。
/// 脚本抛错只记录 error，不阻断请求。
pub fn run_pre(script: &str, mut req: ScriptRequest, vars: ScriptVars) -> (ScriptRequest, ScriptReport) {
    let report = Rc::new(RefCell::new(ScriptReport { vars, ..ScriptReport::default() }));
    let req_state = Rc::new(RefCell::new(req.clone()));
    let headers = Rc::new(RefCell::new(req.headers.clone()));

    let rt = match Runtime::new() {
        Ok(rt) => rt,
        Err(e) => {
            report.borrow_mut().error = Some(format!("JS runtime: {e}"));
            return (req, snapshot(&report));
        }
    };
    let ctx = match Context::full(&rt) {
        Ok(ctx) => ctx,
        Err(e) => {
            report.borrow_mut().error = Some(format!("JS context: {e}"));
            return (req, snapshot(&report));
        }
    };
    let result: rquickjs::Result<()> = ctx.with(|ctx| {
        install_crypto(&ctx)?;
        install_console(&ctx, report.clone())?;
        install_client(&ctx, report.clone())?;
        install_pm(
            &ctx,
            report.clone(),
            Some(req_state.clone()),
            Some(headers.clone()),
            None,
        )?;
        eval_script(&ctx, script_prefix(true), script, &report);
        Ok(())
    });
    if let Err(e) = result {
        report.borrow_mut().error = Some(e.to_string());
    }

    req.headers = headers.borrow().clone();
    {
        let inner = req_state.borrow();
        req.url = inner.url.clone();
        req.body = inner.body.clone();
        req.method = inner.method.clone();
    }
    (req, snapshot(&report))
}

/// 运行后置脚本：暴露 pm.response / CryptoJS / 变量；不会改响应本身。
pub fn run_post(script: &str, response: &Json, vars: ScriptVars) -> ScriptReport {
    let report = Rc::new(RefCell::new(ScriptReport { vars, ..ScriptReport::default() }));
    let resp = Rc::new(RefCell::new(response.clone()));

    let rt = match Runtime::new() {
        Ok(rt) => rt,
        Err(e) => {
            report.borrow_mut().error = Some(format!("JS runtime: {e}"));
            return snapshot(&report);
        }
    };
    let ctx = match Context::full(&rt) {
        Ok(ctx) => ctx,
        Err(e) => {
            report.borrow_mut().error = Some(format!("JS context: {e}"));
            return snapshot(&report);
        }
    };
    let result: rquickjs::Result<()> = ctx.with(|ctx| {
        install_crypto(&ctx)?;
        install_console(&ctx, report.clone())?;
        install_client(&ctx, report.clone())?;
        install_pm(&ctx, report.clone(), None, None, Some(resp.clone()))?;
        eval_script(&ctx, script_prefix(false), script, &report);
        Ok(())
    });
    if let Err(e) = result {
        report.borrow_mut().error = Some(e.to_string());
    }
    snapshot(&report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_req() -> ScriptRequest {
        ScriptRequest {
            method: "POST".into(),
            url: "https://old.example.com".into(),
            headers: vec![("token".into(), "abc".into())],
            body: "{}".into(),
        }
    }

    #[test]
    fn pre_script_can_sign_request() {
        let script = r#"
var token = pm.request.headers.get("token") || "";
var ts = String(Date.now());
pm.globals.set("timestamp", ts);
var sign = CryptoJS.MD5(token + ts).toString();
pm.request.headers.upsert("X-Sign", sign);
pm.request.url = "https://example.com/api";
console.log("signed", sign);
"#;
        let (out, report) = run_pre(script, base_req(), ScriptVars::default());
        assert!(report.error.is_none(), "script error: {:?}", report.error);
        assert_eq!(out.url, "https://example.com/api");
        let sign = out
            .headers
            .iter()
            .find(|(k, _)| k == "X-Sign")
            .map(|(_, v)| v.clone());
        assert_eq!(sign.map(|v| v.len()), Some(32));
        assert!(report.vars.globals.contains_key("timestamp"));
        assert_eq!(report.logs.len(), 1);
    }

    #[test]
    fn post_script_can_read_json_and_record_tests() {
        let script = r#"
var j = pm.response.json();
client.test("status is 200", function () { if (pm.response.code !== 200) throw new Error("bad"); });
client.assert(j.ok === true, "ok field");
pm.environment.set("lastId", j.id);
"#;
        let response = json!({
            "status": 200,
            "statusText": "OK",
            "body": "{\"ok\":true,\"id\":42}",
            "headers": { "content-type": "application/json" },
            "timeMs": 12,
            "size": 18
        });
        let report = run_post(script, &response, ScriptVars::default());
        assert!(report.error.is_none(), "script error: {:?}", report.error);
        assert_eq!(report.tests.len(), 2);
        assert!(report.tests.iter().all(|t| t["passed"] == true));
        assert_eq!(
            report.vars.environment.get("lastId").map(String::as_str),
            Some("42")
        );
    }

    #[test]
    fn require_crypto_js_works() {
        let script = r#"
var C = require("crypto-js");
pm.request.headers.upsert("X-Md5", C.MD5("abc").toString());
"#;
        let (out, report) = run_pre(script, base_req(), ScriptVars::default());
        assert!(report.error.is_none(), "script error: {:?}", report.error);
        let v = out
            .headers
            .iter()
            .find(|(k, _)| k == "X-Md5")
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        assert_eq!(v, "900150983cd24fb0d6963f7d28e17f72");
    }

    #[test]
    fn pm_test_and_expect_are_supported() {
        let response = json!({
            "status": 200,
            "statusText": "OK",
            "body": "{\"code\":0}",
            "headers": {},
            "timeMs": 5,
            "size": 12
        });
        let script = r#"
pm.test("状态码 200", function () { pm.expect(pm.response.code).to.equal(200); });
pm.test("code 为 0", function () { pm.expect(pm.response.json().code).to.equal(0); });
pm.test("失败示例", function () { pm.expect(pm.response.code).to.equal(404); });
"#;
        let report = run_post(script, &response, ScriptVars::default());
        assert!(report.error.is_none(), "script error: {:?}", report.error);
        assert_eq!(report.tests.len(), 3);
        assert_eq!(report.tests[0]["passed"], true);
        assert_eq!(report.tests[1]["passed"], true);
        assert_eq!(report.tests[2]["passed"], false);
    }

    #[test]
    fn header_object_form_and_lookup() {
        let script = r#"
pm.request.headers.add({ key: "X-Trace", value: "t-1" });
var o = pm.request.headers.toObject();
console.log(JSON.stringify(o["X-Trace"]), pm.request.headers.has("x-trace"), pm.request.headers.count());
"#;
        let (out, report) = run_pre(script, base_req(), ScriptVars::default());
        assert!(report.error.is_none(), "script error: {:?}", report.error);
        assert!(out.headers.iter().any(|(k, v)| k == "X-Trace" && v == "t-1"));
        assert_eq!(report.logs.len(), 1);
        assert!(report.logs[0].contains("t-1"));
    }

    #[test]
    fn undefined_identifier_reports_line() {
        let script = "var a = 1;\nvar b = missingThing + 1;\nconsole.log(b);";
        let (_out, report) = run_pre(script, base_req(), ScriptVars::default());
        let err = report.error.expect("should fail");
        assert!(err.contains("missingThing is not defined"), "err={err}");
        assert!(err.contains("第 2 行"), "err={err}");
    }

    /// 用户实际脚本：body.raw + upsert({key,value}) + 双重 MD5 大写
    #[test]
    fn real_world_sign_script() {
        let script = r#"
var timestamp= new Date().getTime();
console.log(timestamp)
var token=pm.request.headers.get("token");
console.log("token="+token)
var body=pm.request.body.raw;
console.log("body="+ body)
var sign = CryptoJS.MD5(CryptoJS.MD5(token).toString().toUpperCase() + timestamp + body ).toString().toUpperCase();
console.log("sign=" + sign)
pm.request.headers.upsert({
key: 'timestamp',
value: timestamp
});
pm.request.headers.upsert({
key: 'sign',
value: sign
});
"#;
        let req = ScriptRequest {
            method: "POST".into(),
            url: "https://example.com/api".into(),
            headers: vec![("token".into(), "abc".into())],
            body: r#"{"a":1}"#.into(),
        };
        let (out, report) = run_pre(script, req, ScriptVars::default());
        assert!(report.error.is_none(), "script error: {:?}", report.error);
        // 4 条日志，且 body 必须是真实正文而不是 undefined
        assert_eq!(report.logs.len(), 4, "logs={:?}", report.logs);
        assert!(report.logs[2].contains(r#"{"a":1}"#), "logs={:?}", report.logs);
        // 请求头不能被写成 [object Object]
        assert!(!out.headers.iter().any(|(k, _)| k.contains("object")), "headers={:?}", out.headers);

        let ts = out
            .headers
            .iter()
            .find(|(k, _)| k == "timestamp")
            .map(|(_, v)| v.clone())
            .expect("timestamp header");
        let sign = out
            .headers
            .iter()
            .find(|(k, _)| k == "sign")
            .map(|(_, v)| v.clone())
            .expect("sign header");

        // 与脚本同样的算法复算一次
        let inner = hash_hex("md5", "abc", "").to_uppercase();
        let expect = hash_hex("md5", &format!("{inner}{ts}{}", r#"{"a":1}"#), "").to_uppercase();
        assert_eq!(sign, expect);
        assert_eq!(sign.len(), 32);
        assert_eq!(sign, sign.to_uppercase());
    }
}
