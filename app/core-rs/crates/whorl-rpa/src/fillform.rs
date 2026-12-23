//! 账号填表：平台选择器、可见 INPUT/TEXTAREA 判定、JS 注入与登录页导航。
//!
//! 关键约束：命中元素必须是可见的 INPUT/TEXTAREA；React 受控组件走原型 native setter。

use std::collections::BTreeMap;
use std::sync::LazyLock;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;
use tokio::time::Instant;
use whorl_model::Account;

use crate::cdp::{CdpError, Target, dial_window};
use crate::exec::wait_cancelled;
use crate::{PLATFORM_CUSTOM, PLATFORM_FACEBOOK, PLATFORM_TIKTOK, PLATFORM_TWITTER};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selectors {
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub submit: String,
}

impl Selectors {
    fn or_defaults(&self, def: &Self) -> Self {
        let pick = |own: &str, fallback: &str| {
            if own.trim().is_empty() {
                fallback.to_string()
            } else {
                own.to_string()
            }
        };
        Self {
            username: pick(&self.username, &def.username),
            password: pick(&self.password, &def.password),
            submit: pick(&self.submit, &def.submit),
        }
    }
}

fn selectors_facebook() -> Selectors {
    Selectors {
        username: r#"#email, input[name="email"]"#.to_string(),
        password: r#"#pass, input[name="pass"]"#.to_string(),
        submit: r#"button[name="login"], #loginbutton"#.to_string(),
    }
}

fn selectors_twitter() -> Selectors {
    Selectors {
        username: r#"input[autocomplete="username"], input[name="text"]"#.to_string(),
        password: r#"input[name="password"], input[autocomplete="current-password"]"#.to_string(),
        submit: r#"button[data-testid="LoginForm_Login_Button"], div[data-testid="LoginForm_Login_Button"]"#.to_string(),
    }
}

fn selectors_tiktok() -> Selectors {
    Selectors {
        username: r#"input[name="username"], input[name="email"], input[autocomplete="username"]"#
            .to_string(),
        password: r#"input[type="password"], input[name="password"]"#.to_string(),
        submit: r#"button[type="submit"]"#.to_string(),
    }
}

fn selectors_custom() -> Selectors {
    Selectors {
        username:
            r#"input[type="email"], input[name="username"], input[name="email"], #username, #email"#
                .to_string(),
        password: r#"input[type="password"], input[name="password"], #password, #pass"#.to_string(),
        submit: r#"button[type="submit"], input[type="submit"]"#.to_string(),
    }
}

/// 某平台的默认选择器（未知平台按 custom）。
pub fn selectors_for(platform: &str) -> Selectors {
    match platform {
        PLATFORM_FACEBOOK => selectors_facebook(),
        PLATFORM_TWITTER => selectors_twitter(),
        PLATFORM_TIKTOK => selectors_tiktok(),
        PLATFORM_CUSTOM => selectors_custom(),
        _ => selectors_custom(),
    }
}

/// 某平台的登录页（custom / 未知为空）。
pub fn login_url_for(platform: &str) -> &'static str {
    match platform {
        PLATFORM_FACEBOOK => "https://www.facebook.com/login",
        PLATFORM_TWITTER => "https://x.com/i/flow/login",
        PLATFORM_TIKTOK => "https://www.tiktok.com/login",
        _ => "",
    }
}

/// 一次填表的结果。Filled 只含字段名，不含值。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FillResult {
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub filled: Vec<String>,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub message: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub matched: BTreeMap<String, String>,
    #[serde(default)]
    pub navigated: bool,
}

/// 当前页没有可填登录表单，且没有可导航的登录页。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FormNotFoundError {
    pub url: String,
    pub detail: String,
    pub no_login: bool,
}

impl FormNotFoundError {
    /// 供 HTTP 层映射（422 + code=form_not_found）判断是否需要提示先开登录页。
    pub fn hint_not_given(&self) -> bool {
        self.no_login
    }
}

impl std::fmt::Display for FormNotFoundError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if !self.no_login {
            write!(
                f,
                "页面里没有可填的登录表单（{}）；页面 URL={}",
                self.detail, self.url
            )
        } else {
            write!(
                f,
                "页面里没有可填的登录表单（{}）；先在内核里打开登录页，或在请求里给 loginUrl；页面 URL={}",
                self.detail, self.url
            )
        }
    }
}

impl std::error::Error for FormNotFoundError {}

#[derive(Debug, Error)]
pub enum FillError {
    #[error("账号 {id} 没有用户名")]
    MissingUsername { id: String },
    #[error("账号 {id} 没有密码")]
    MissingPassword { id: String },
    #[error("{0}")]
    Cdp(#[from] CdpError),
    #[error("已取消")]
    Cancelled,
    #[error("导航到登录页 {target} 失败: {source}（当前 URL={url}）")]
    Navigate {
        target: String,
        source: CdpError,
        url: String,
    },
    #[error("探测页面字段失败: {detail}（页面 URL={url}）")]
    Probe { detail: String, url: String },
    #[error("{0}")]
    Form(#[from] FormNotFoundError),
}

impl FillError {
    pub fn form_not_found(&self) -> Option<&FormNotFoundError> {
        match self {
            Self::Form(e) => Some(e),
            _ => None,
        }
    }
}

/// `Fill` / `DetectLoginForm` 的超时或取消。
#[derive(Debug, Error)]
pub enum FlowError {
    #[error("{0}")]
    Fill(#[from] FillError),
    #[error("已取消")]
    Cancelled,
    #[error("操作超时（CDP 端口无响应或环境未启动）")]
    Timeout,
}

impl FlowError {
    pub fn form_not_found(&self) -> Option<&FormNotFoundError> {
        match self {
            Self::Fill(FillError::Form(e)) => Some(e),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct FillOptions {
    pub window_id: String,
    pub account: Account,
    pub selectors: Selectors,
    /// 非空时先导航过去再填；空 = 按平台内置表。
    pub login_url: String,
    pub submit: bool,
    /// 整体超时（<= 0 用 20s）。
    pub timeout: Duration,
}

impl Default for FillOptions {
    fn default() -> Self {
        Self {
            window_id: String::new(),
            account: Account::default(),
            selectors: Selectors::default(),
            login_url: String::new(),
            submit: false,
            timeout: Duration::from_secs(20),
        }
    }
}

const USABLE_INPUT_FN: &str = r#"
function usableInput(el){
  if(!el) return false;
  var tag=String(el.tagName||'').toUpperCase();
  if(tag!=='INPUT' && tag!=='TEXTAREA') return false;
  if(el.disabled || el.readOnly) return false;
  if(tag==='INPUT'){
    var t=String(el.type||'text').toLowerCase();
    if(t==='hidden'||t==='submit'||t==='button'||t==='image'||t==='reset'||
       t==='file'||t==='checkbox'||t==='radio'||t==='range'||t==='color') return false;
  }
  var st=null;
  try{ st=window.getComputedStyle(el); }catch(e){}
  if(st && (st.display==='none'||st.visibility==='hidden')) return false;
  if(el.offsetParent===null && !(st && st.position==='fixed')) return false;
  return true;
}
function findInput(sel){
  if(!sel) return null;
  var list;
  try{ list=document.querySelectorAll(sel); }catch(e){ return null; }
  for(var i=0;i<list.length;i++){ if(usableInput(list[i])) return list[i]; }
  return null;
}
function fallbackSels(kind){
  if(kind==='password'){
    return ['input[type="password"]','input[autocomplete="current-password"]'];
  }
  var s=['input[type="email"]','input[autocomplete="username"]','input[name="username"]',
         'input[name="email"]','input[autocomplete="email"]'];
  var hasPw=false;
  try{ hasPw=!!document.querySelector('input[type="password"]'); }catch(e){}
  if(hasPw) s.push('input[type="text"]');
  return s;
}
function findFallback(kind){
  var s=fallbackSels(kind);
  for(var i=0;i<s.length;i++){ var el=findInput(s[i]); if(el) return {el:el,sel:s[i]}; }
  return null;
}
"#;

const FILL_JS_TEMPLATE: &str = "(function(sel, val, kind){\n  try {\n__USABLE__    var el = findInput(sel), used = sel, fallback = false;\n    if (el) { used = sel; }\n    else {\n      var fb = findFallback(kind);\n      if (fb) { el = fb.el; used = fb.sel; fallback = true; }\n    }\n    if (!el) return {ok:false, err:'no usable '+kind+' input (selector: '+sel+')'};\n    el.focus();\n    var tag = String(el.tagName||'').toUpperCase();\n    var proto = tag === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;\n    var desc = Object.getOwnPropertyDescriptor(proto, 'value');\n    if (desc && desc.set) { desc.set.call(el, val); } else { el.value = val; }\n    el.dispatchEvent(new Event('input', {bubbles:true}));\n    el.dispatchEvent(new Event('change', {bubbles:true}));\n    el.dispatchEvent(new KeyboardEvent('keyup', {bubbles:true, key:'a'}));\n    return {ok:true, kind:kind, len:String(el.value||'').length,\n            selector:used, fallback:fallback, tag:tag};\n  } catch(e) { return {ok:false, err:String(e && e.message || e)}; }\n})";

const PROBE_JS: &str = "(function(u,p){\n  try {\n__USABLE__    var ue = findInput(u);\n    var pe = findInput(p);\n    var ufb = ue ? null : findFallback('username');\n    var pfb = pe ? null : findFallback('password');\n    return {\n      username: !!(ue || ufb),\n      password: !!(pe || pfb),\n      userSel: ue ? u : (ufb ? ufb.sel : ''),\n      passSel: pe ? p : (pfb ? pfb.sel : ''),\n      url: String(location.href||'')\n    };\n  } catch(e) { return {username:false,password:false,err:String(e&&e.message||e)}; }\n})";

/// 真正往页面里写值的脚本函数表达式（`(function(sel, val, kind){...})`）。
pub(crate) static FILL_JS: LazyLock<String> =
    LazyLock::new(|| FILL_JS_TEMPLATE.replace("__USABLE__", USABLE_INPUT_FN));

static PROBE_EXPR: LazyLock<String> =
    LazyLock::new(|| PROBE_JS.replace("__USABLE__", USABLE_INPUT_FN));

/// 把字符串转成 JS 字面量（JSON 编码）。
pub fn js_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string())
}

#[derive(Debug, Clone, Default, Deserialize)]
struct FormProbe {
    #[serde(default)]
    username: bool,
    #[serde(default)]
    password: bool,
    #[serde(default)]
    url: String,
}

async fn probe(target: &Target, sel: &Selectors) -> Result<FormProbe, String> {
    let expr = format!(
        "{}({}, {})",
        PROBE_EXPR.as_str(),
        js_str(&sel.username),
        js_str(&sel.password)
    );
    let raw = target.eval(&expr).await.map_err(|e| e.to_string())?;
    serde_json::from_value::<FormProbe>(raw).map_err(|e| format!("探测结果不是 JSON: {e}"))
}

fn sleep_until_deadline(deadline: Instant) -> Result<Duration, FlowError> {
    let now = Instant::now();
    if now >= deadline {
        return Err(FlowError::Timeout);
    }
    Ok(deadline - now)
}

/// 把账号填进指定环境当前页面。返回的 Filled 只写字段名，不回传值。
pub async fn fill(
    mut cancel: Option<tokio::sync::watch::Receiver<bool>>,
    port: i32,
    opt: FillOptions,
) -> Result<FillResult, FlowError> {
    let timeout = if opt.timeout.is_zero() {
        Duration::from_secs(20)
    } else {
        opt.timeout
    };
    let mut res = FillResult {
        platform: opt.account.platform.clone(),
        matched: BTreeMap::new(),
        ..FillResult::default()
    };
    let sel = opt
        .selectors
        .or_defaults(&selectors_for(&opt.account.platform));
    if opt.account.username.is_empty() {
        return Err(FillError::MissingUsername {
            id: opt.account.id.clone(),
        }
        .into());
    }
    if opt.account.password.is_empty() {
        return Err(FillError::MissingPassword {
            id: opt.account.id.clone(),
        }
        .into());
    }

    let deadline = Instant::now() + timeout;
    let dialled = {
        let fut = dial_window(port);
        tokio::pin!(fut);
        loop {
            if cancel.as_ref().is_some_and(|c| *c.borrow()) {
                return Err(FlowError::Cancelled);
            }
            let tick = tokio::time::sleep(sleep_until_deadline(deadline)?);
            tokio::pin!(tick);
            tokio::select! {
                result = &mut fut => break result,
                () = &mut tick => {},
                () = async {
                    if let Some(rx) = cancel.as_mut() {
                        wait_cancelled(rx).await;
                    } else {
                        std::future::pending::<()>().await;
                    }
                } => return Err(FlowError::Cancelled),
            }
        }
    };
    let (target, cleanup) = dialled.map_err(FillError::from)?;

    let outcome = fill_on_target(&mut cancel, &target, &opt, sel, &mut res, deadline).await;
    cleanup.close();
    outcome.map(|()| res)
}

async fn pause(
    cancel: &mut Option<tokio::sync::watch::Receiver<bool>>,
    ms: u64,
) -> Result<(), FlowError> {
    if cancel.as_ref().is_some_and(|c| *c.borrow()) {
        return Err(FlowError::Cancelled);
    }
    let sleep = tokio::time::sleep(Duration::from_millis(ms));
    tokio::pin!(sleep);
    tokio::select! {
        () = &mut sleep => Ok(()),
        () = async {
            if let Some(rx) = cancel.as_mut() {
                wait_cancelled(rx).await;
            } else {
                std::future::pending::<()>().await;
            }
        } => Err(FlowError::Cancelled),
    }
}

async fn fill_on_target(
    cancel: &mut Option<tokio::sync::watch::Receiver<bool>>,
    target: &Target,
    opt: &FillOptions,
    sel: Selectors,
    res: &mut FillResult,
    deadline: Instant,
) -> Result<(), FlowError> {
    // 页面可能还在 about:blank：等一小会儿让它有机会自己导航到登录页。
    for _ in 0..10 {
        sleep_until_deadline(deadline)?;
        res.url = target.eval_str("location.href").await.unwrap_or_default();
        if !res.url.is_empty() && res.url != "about:blank" {
            break;
        }
        pause(cancel, 200).await?;
    }

    // ① 定目标页：LoginURL 优先，其次按平台内置表；custom 两者都没有 → 空。
    let mut login_target = opt.login_url.trim().to_string();
    let explicit = !login_target.is_empty();
    if login_target.is_empty() {
        login_target = login_url_for(&opt.account.platform).to_string();
    }

    // ② 有目标页就先导航；唯一例外是已经在这个页面上。
    if !login_target.is_empty() && !same_page(&res.url, &login_target) {
        if let Err(err) = target
            .navigate(&login_target, Duration::from_secs(15))
            .await
        {
            res.url = target.eval_str("location.href").await.unwrap_or_default();
            return Err(FlowError::from(FillError::Navigate {
                target: login_target,
                source: err,
                url: res.url.clone(),
            }));
        }
        res.navigated = true;
        // 表单可能出现得比 load 晚（SPA 骨架），等字段出现。
        for _ in 0..20 {
            sleep_until_deadline(deadline)?;
            if let Ok(p) = probe(target, &sel).await
                && (p.username || p.password)
            {
                break;
            }
            pause(cancel, 250).await?;
        }
    }

    // ③ 探测当前页。
    let p = match probe(target, &sel).await {
        Ok(p) => p,
        Err(perr) => {
            res.url = target.eval_str("location.href").await.unwrap_or_default();
            return Err(FlowError::from(FillError::Probe {
                detail: perr,
                url: res.url.clone(),
            }));
        }
    };
    if !p.username && !p.password {
        res.url = target.eval_str("location.href").await.unwrap_or_default();
        if res.url.is_empty() {
            res.url = p.url;
        }
        return Err(FlowError::from(FillError::Form(FormNotFoundError {
            url: res.url.clone(),
            detail: format!(
                "username 选择器 {:?} 无可用输入框；password 选择器 {:?} 无可用输入框",
                sel.username, sel.password
            ),
            no_login: login_target.is_empty() && !explicit,
        })));
    }

    let steps = [
        (
            "username",
            sel.username.as_str(),
            opt.account.username.as_str(),
        ),
        (
            "password",
            sel.password.as_str(),
            opt.account.password.as_str(),
        ),
    ];
    let mut problems: Vec<String> = Vec::new();
    for (kind, field_sel, value) in steps {
        sleep_until_deadline(deadline)?;
        let expr = format!(
            "{}({}, {}, {})",
            FILL_JS.as_str(),
            js_str(field_sel),
            js_str(value),
            js_str(kind)
        );
        let raw = match target.eval(&expr).await {
            Ok(raw) => raw,
            Err(err) => {
                problems.push(format!("{kind}: {err}"));
                continue;
            }
        };
        let ok = raw.get("ok").and_then(Value::as_bool).unwrap_or(false);
        let err = raw.get("err").and_then(Value::as_str).unwrap_or("");
        if !ok {
            problems.push(format!("{kind}: {err}"));
            continue;
        }
        res.filled.push(kind.to_string());
        let used = raw.get("selector").and_then(Value::as_str).unwrap_or("");
        let fallback = raw
            .get("fallback")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !used.is_empty() {
            let mut entry = used.to_string();
            if fallback {
                entry.push_str(" (fallback)");
            }
            res.matched.insert(kind.to_string(), entry);
        }
    }

    if res.filled.is_empty() {
        res.url = target.eval_str("location.href").await.unwrap_or_default();
        return Err(FlowError::from(FillError::Form(FormNotFoundError {
            url: res.url.clone(),
            detail: problems.join(" / "),
            no_login: login_target.is_empty(),
        })));
    }
    if !problems.is_empty() {
        res.message = problems.join(" / ");
    }

    if opt.submit && !sel.submit.is_empty() {
        let expr = format!(
            r#"(function(sel){{try{{var b=document.querySelector(sel);if(!b)return {{ok:false,err:'no submit'}};b.click();return {{ok:true}}}}catch(e){{return {{ok:false,err:String(e&&e.message||e)}}}}}})({})"#,
            js_str(&sel.submit)
        );
        if let Ok(raw) = target.eval(&expr).await {
            let ok = raw.get("ok").and_then(Value::as_bool).unwrap_or(false);
            let err = raw.get("err").and_then(Value::as_str).unwrap_or("");
            if ok {
                res.filled.push("submit".to_string());
            } else if res.message.is_empty() {
                res.message = format!("提交按钮没点到: {err}");
            }
        }
    }

    res.url = target.eval_str("location.href").await.unwrap_or_default();
    if res.message.is_empty() {
        let joined = res.filled.join(" / ");
        res.message = if res.navigated {
            format!("已导航到登录页并填入 {joined}")
        } else {
            format!("已填入 {joined}")
        };
    }
    Ok(())
}

/// 探测当前页面有没有可用的用户名/密码输入框（10s 超时，与 Fill 同一段 probeJS）。
pub async fn detect_login_form(
    mut cancel: Option<tokio::sync::watch::Receiver<bool>>,
    port: i32,
    platform: &str,
) -> Result<(bool, String), FlowError> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let fut = dial_window(port);
    tokio::pin!(fut);
    let dialled = loop {
        if cancel.as_ref().is_some_and(|c| *c.borrow()) {
            return Err(FlowError::Cancelled);
        }
        let tick = tokio::time::sleep(sleep_until_deadline(deadline)?);
        tokio::pin!(tick);
        tokio::select! {
            result = &mut fut => break result,
            () = &mut tick => {},
            () = async {
                if let Some(rx) = cancel.as_mut() {
                    wait_cancelled(rx).await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => return Err(FlowError::Cancelled),
        }
    };
    let (target, cleanup) = dialled.map_err(FillError::from)?;
    let sel = selectors_for(platform);
    let probed = probe(&target, &sel).await;
    let p = match probed {
        Ok(p) => p,
        Err(e) => {
            cleanup.close();
            return Err(FlowError::from(FillError::Probe {
                detail: e,
                url: String::new(),
            }));
        }
    };
    let mut u = target.eval_str("location.href").await.unwrap_or_default();
    cleanup.close();
    if u.is_empty() {
        u = p.url;
    }
    Ok((p.username || p.password, u))
}

/// 判断当前页是否已经在目标登录页上：只比 host（忽略大小写）+ path。
pub fn same_page(cur: &str, target: &str) -> bool {
    let cur = cur.trim();
    let target = target.trim();
    if cur.is_empty() || target.is_empty() {
        return false;
    }
    if cur.starts_with("chrome://") || cur.starts_with("chrome-extension://") {
        return false;
    }
    let (cur_host, cur_path) = split_url(cur);
    let (t_host, t_path) = split_url(target);
    if cur_host.is_empty() || cur_host != t_host {
        return false;
    }
    cur_path == t_path
}

/// 粗切 host 与 path（不规范化 URL，只剥 scheme/query/fragment）。
pub fn split_url(s: &str) -> (String, String) {
    let mut rest = s;
    if let Some(i) = rest.find("://") {
        rest = &rest[i + 3..];
    }
    if let Some(i) = rest.find(['?', '#']) {
        rest = &rest[..i];
    }
    if let Some(i) = rest.find('/') {
        return (rest[..i].to_lowercase(), rest[i..].to_string());
    }
    (rest.to_lowercase(), "/".to_string())
}
