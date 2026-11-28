//! 前置 / 后置脚本执行器。
//!
//! 脚本运行在 sidecar 内嵌的 QuickJS 中，不进 UI 的 iframe 沙箱。
//! 脚本只能触碰本次请求的 url / headers / body、变量，以及响应快照；
//! 没有 require / fetch / fs，也没有进程能力。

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

/// CryptoJS 的最小兼容层：MD5(x).toString() / SHA256(x).toString() /
/// HmacSHA256(x, key).toString()，以及 enc.Hex / enc.Base64。
fn install_crypto(ctx: &Ctx<'_>) -> rquickjs::Result<()> {
    let crypto = Object::new(ctx.clone())?;
    // 原生函数只返回十六进制字符串；JS 侧由脚本前缀包一层，让
    // CryptoJS.MD5(x).toString() 这种常见写法天然可用（String 自带 toString）。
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
            match base64::Engine::decode(&base64::engine::general_purpose::STANDARD, text.0.as_bytes()) {
                Ok(b) => StdString::from_utf8_lossy(&b).into_owned(),
                Err(_) => StdString::new(),
            }
        })?,
    )?;
    enc.set("Hex", hex)?;
    enc.set("Base64", b64)?;
    crypto.set("enc", enc)?;
    ctx.globals().set("CryptoJS", crypto)?;
    Ok(())
}

fn install_console(ctx: &Ctx<'_>, report: Rc<RefCell<ScriptReport>>) -> rquickjs::Result<()> {
    let console = Object::new(ctx.clone())?;
    console.set(
        "log",
        Function::new(ctx.clone(), move |args: Rest<Coerced<StdString>>| {
            let parts: Vec<StdString> = args.0.into_iter().map(|x| x.0).collect();
            report.borrow_mut().logs.push(parts.join(" "));
        })?,
    )?;
    ctx.globals().set("console", console)?;
    Ok(())
}

fn install_client(
    ctx: &Ctx<'_>,
    report: Rc<RefCell<ScriptReport>>,
) -> rquickjs::Result<()> {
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
                    r.borrow_mut().tests.push(json!({ "name": name.0, "passed": passed }));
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

fn install_pm(
    ctx: &Ctx<'_>,
    report: Rc<RefCell<ScriptReport>>,
    request: Option<Rc<RefCell<ScriptRequest>>>,
    headers: Option<Rc<RefCell<Vec<(StdString, StdString)>>>>,
    response: Option<Rc<RefCell<Json>>>,
) -> rquickjs::Result<()> {
    let pm = Object::new(ctx.clone())?;

    for scope in ["globals", "environment"] {
        let obj = Object::new(ctx.clone())?;
        {
            let r = report.clone();
            let key = scope.to_string();
            obj.set(
                "set",
                Function::new(ctx.clone(), move |name: Coerced<StdString>, value: Coerced<StdString>| {
                    let mut guard = r.borrow_mut();
                    let m = if key == "globals" { &mut guard.vars.globals } else { &mut guard.vars.environment };
                    m.insert(name.0, value.0);
                })?,
            )?;
        }
        {
            let r = report.clone();
            let key = scope.to_string();
            obj.set(
                "get",
                Function::new(ctx.clone(), move |name: Coerced<StdString>| {
                    let guard = r.borrow();
                    let m = if key == "globals" { &guard.vars.globals } else { &guard.vars.environment };
                    m.get(&name.0).cloned().unwrap_or_default()
                })?,
            )?;
        }
        pm.set(scope, obj)?;
    }
    {
        let r = report.clone();
        let r2 = r.clone();
        let vars = Object::new(ctx.clone())?;
        vars.set(
            "get",
            Function::new(ctx.clone(), move |name: Coerced<StdString>| {
                r.borrow().vars.get(&name.0).unwrap_or_default()
            })?,
        )?;
        vars.set(
            "set",
            Function::new(ctx.clone(), move |name: Coerced<StdString>, value: Coerced<StdString>| {
                r2.borrow_mut().vars.globals.insert(name.0, value.0);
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
                "get",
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
                "upsert",
                Function::new(ctx.clone(), move |name: Coerced<StdString>, value: Coerced<StdString>| {
                    let mut guard = s.borrow_mut();
                    if let Some(item) = guard.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(&name.0)) {
                        item.1 = value.0;
                    } else {
                        guard.push((name.0, value.0));
                    }
                })?,
            )?;
        }
        {
            let s = hs.clone();
            h.set(
                "remove",
                Function::new(ctx.clone(), move |name: Coerced<StdString>| {
                    s.borrow_mut().retain(|(k, _)| !k.eq_ignore_ascii_case(&name.0));
                })?,
            )?;
        }
        obj.set("headers", h)?;
        pm.set("request", obj)?;
    }

    if let Some(resp) = response {
        let obj = Object::new(ctx.clone())?;
        obj.set("code", resp.borrow().get("status").and_then(Json::as_u64).unwrap_or(0) as f64)?;
        obj.set(
            "status",
            resp.borrow().get("statusText").and_then(Json::as_str).unwrap_or(""),
        )?;
        obj.set(
            "text",
            resp.borrow().get("body").and_then(Json::as_str).unwrap_or(""),
        )?;
        let r2 = resp.clone();
        obj.set(
            "jsonText",
            Function::new(ctx.clone(), move || {
                let binding = r2.borrow();
                binding.get("body").and_then(Json::as_str).unwrap_or("").to_string()
            })?,
        )?;
        pm.set("response", obj)?;
    }

    ctx.globals().set("pm", pm)?;
    Ok(())
}

/// 把 getUrl/setUrl 之类的底层函数包装成 Apifox 风格的属性访问。
/// 放在脚本前面一起 eval，用户脚本不需要知道底层函数名。
pub fn script_prefix(has_request: bool) -> &'static str {
    const REQ: &str = r#"
if (typeof pm !== 'undefined' && pm.request) {
  Object.defineProperty(pm.request, 'url', {
    configurable: true,
    get: function () { return pm.request.getUrl(); },
    set: function (v) { pm.request.setUrl(String(v)); }
  });
  Object.defineProperty(pm.request, 'method', {
    configurable: true,
    get: function () { return pm.request.getMethod(); }
  });
  Object.defineProperty(pm.request, 'body', {
    configurable: true,
    get: function () { return pm.request.getBody(); },
    set: function (v) { pm.request.setBody(String(v)); }
  });
}
"#;
    const RESP: &str = r#"
if (typeof pm !== 'undefined' && pm.response && pm.response.jsonText) {
  pm.response.json = function () { return JSON.parse(pm.response.jsonText()); };
}
"#;
    // 三个片段都是静态字符串；由调用方按阶段拼进 eval 前缀。
    if has_request {
        REQ
    } else {
        RESP
    }
}

/// 所有脚本都先注入的 CryptoJS 兼容层。
pub const COMMON_PREFIX: &str = r#"
if (typeof CryptoJS !== 'undefined') {
  ['MD5','SHA1','SHA256','HmacMD5','HmacSHA256'].forEach(function (n) {
    var raw = CryptoJS['__' + n];
    if (raw) CryptoJS[n] = function () { return raw.apply(null, arguments); };
  });
}
"#;

fn eval_script(ctx: &Ctx<'_>, prefix: &str, script: &str, report: &Rc<RefCell<ScriptReport>>) {
    let full = format!("{}\n{}\n{}", COMMON_PREFIX, prefix, script);
    if ctx.eval::<Value, _>(full.as_str()).is_err() {
        let v = ctx.catch();
        let msg = value_text(ctx, v);
        report.borrow_mut().error = Some(if msg.is_empty() { "脚本执行失败".into() } else { msg });
    }
}

/// 运行前置脚本：脚本可以改 pm.request.url / body / headers 和变量。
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
        install_pm(&ctx, report.clone(), Some(req_state.clone()), Some(headers.clone()), None)?;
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
        let req = ScriptRequest {
            method: "POST".into(),
            url: "https://old.example.com".into(),
            headers: vec![("token".into(), "abc".into())],
            body: "{}".into(),
        };
        let (out, report) = run_pre(script, req, ScriptVars::default());
        assert!(report.error.is_none(), "script error: {:?}", report.error);
        assert_eq!(out.url, "https://example.com/api");
        let sign = out.headers.iter().find(|(k, _)| k == "X-Sign").map(|(_, v)| v.clone());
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
            "headers": {}
        });
        let report = run_post(script, &response, ScriptVars::default());
        assert!(report.error.is_none(), "script error: {:?}", report.error);
        assert_eq!(report.tests.len(), 2);
        assert!(report.tests.iter().all(|t| t["passed"] == true));
        assert_eq!(report.vars.environment.get("lastId").map(String::as_str), Some("42"));
    }
}
