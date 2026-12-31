//! 「flag 是否真生效」的唯一可信判据（Go `verify.go`）。
//!
//! 探针跑在 127.0.0.1 临时页（secure context）；每项独立 evaluate + 独立超时；
//! 比对期望来自 `fpgen::expected_of`，时区偏移走独立路径（chrono-tz，不经注入层）。

use std::str::FromStr;
use std::time::Duration;

use chrono::{DateTime, Offset, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use whorl_cdp::{Client, error_text};
use whorl_fpgen::{Fingerprint, derive_brands};
use whorl_model::Window;

use crate::LauncherError;

// ---- 探针表达式 ----

const CANVAS_RECT_PROBE: &str = r#"(function(){var c=document.createElement('canvas');c.width=200;c.height=50;var x=c.getContext('2d');x.fillStyle='#f60';x.fillRect(0,0,200,50);x.fillStyle='#069';x.fillRect(10,10,80,30);x.fillStyle='rgba(102,204,0,0.7)';x.fillRect(60,20,120,20);var d=x.getImageData(0,0,200,50).data;var h=0;for(var i=0;i<d.length;i+=4){h=(h*31+d[i]+d[i+1]*7+d[i+2]*13)|0}return h})()"#;

const CANVAS_TEXT_PROBE: &str = r#"(function(){var c=document.createElement('canvas');c.width=220;c.height=60;var x=c.getContext('2d');x.fillStyle='#ffffff';x.fillRect(0,0,220,60);x.font='16px Arial, sans-serif';x.fillStyle='#123456';x.fillText('whorl-fp-probe-16px',8,34);var d=x.getImageData(0,0,220,60).data;var h=0;for(var i=0;i<d.length;i+=4){h=(h*31+d[i]+d[i+1]*7+d[i+2]*13)|0}return h})()"#;

fn probe_items() -> Vec<(&'static str, String)> {
    let v: Vec<(&'static str, &str)> = vec![
        ("platform", "navigator.platform"),
        ("userAgent", "navigator.userAgent"),
        ("vendor", "navigator.vendor"),
        ("appVersion", "navigator.appVersion"),
        ("hardwareConcurrency", "navigator.hardwareConcurrency"),
        (
            "deviceMemory",
            "(typeof navigator.deviceMemory === 'undefined') ? null : navigator.deviceMemory",
        ),
        ("languages", "JSON.stringify(navigator.languages)"),
        ("language", "navigator.language"),
        ("maxTouchPoints", "navigator.maxTouchPoints"),
        (
            "speechVoiceCount",
            "(function(){try{return speechSynthesis.getVoices().length}catch(e){return -1}})()",
        ),
        (
            "speechVoiceLangs",
            "(function(){try{return JSON.stringify(speechSynthesis.getVoices().map(function(v){return v.lang}))}catch(e){return null}})()",
        ),
        (
            "webgpuPresent",
            "(typeof navigator.gpu !== 'undefined' && navigator.gpu !== null && typeof navigator.gpu.requestAdapter === 'function')",
        ),
        (
            "webgpuInfo",
            "(function(){try{return navigator.gpu?JSON.stringify(navigator.gpu.getPreferredCanvasFormat()):null}catch(e){return null}})()",
        ),
        (
            "fontCheckSegoe",
            "(function(){try{return document.fonts.check('12px Segoe UI')}catch(e){return null}})()",
        ),
        (
            "fontCheckHelvetica",
            "(function(){try{return document.fonts.check('12px Helvetica')}catch(e){return null}})()",
        ),
        (
            "fontCheckCalibri",
            "(function(){try{return document.fonts.check('12px Calibri')}catch(e){return null}})()",
        ),
        (
            "fontCheckVerdana",
            "(function(){try{return document.fonts.check('12px Verdana')}catch(e){return null}})()",
        ),
        (
            "fontCheckMenlo",
            "(function(){try{return document.fonts.check('12px Menlo')}catch(e){return null}})()",
        ),
        (
            "fontCheckPingFang",
            "(function(){try{return document.fonts.check('12px PingFang SC')}catch(e){return null}})()",
        ),
        (
            "fontCount",
            "(function(){try{return document.fonts.size}catch(e){return -1}})()",
        ),
        (
            "fontEnumCount",
            "(function(){try{var n=0; document.fonts.forEach(function(){n++}); return n;}catch(e){return -1}})()",
        ),
        (
            "fontCheckTrueCount",
            r#"(function(){try{
var d=document.fonts, fams=[], n=0;
d.forEach(function(f){ fams.push(String(f.family).replace(/^["']|["']$/g,'')) });
for (var i=0;i<fams.length;i++){ try{ if(d.check('12px "'+fams[i]+'"')===true) n++ }catch(e){} }
return n;
}catch(e){return -1}})()"#,
        ),
        (
            "fontShapeCounts",
            r#"(function(){try{
var cands=__NX_FONTS__;
var desc=Object.getOwnPropertyDescriptor(CanvasRenderingContext2D.prototype,'measureText');
var c=document.createElement('canvas'), ctx=c.getContext('2d');
var res=nxFontProbe(cands, ctx, desc.value, null);
if (!res) return null;
var surv=res.survivors||[], MONO=__NX_MONO_TABLE__, PROP=__NX_PROP_TABLE__;
var adv=function(fam,s){ try{ ctx.font='72px "'+fam+'"'; return +desc.value.call(ctx,s).width }catch(e){ return -1 } };
var S4=['iiiiimmmmmm','WWWWWWWWWW','The quick brown fox 0123456789','il1|.,;'];
var sig4=function(f){ var out=[]; for (var k=0;k<S4.length;k++){ var w=adv(f,S4[k]); if (!(w>=0)) return null; out.push(w.toFixed(3)) } return out.join('|') };
var seenShape={}, nShape=0, seen12={}, n12=0, seenSig={}, nSig=0, viol=[];
for (var i=0;i<surv.length;i++){
var f=surv[i];
var i10=adv(f,'iiiiiiiiii'), m10=adv(f,'mmmmmmmmmm');
var A=adv(f,'A'), V=adv(f,'V'), AV=adv(f,'AV'), W=adv(f,'W');
if (!(i10>0)||!(m10>0)||!(A>0)||!(V>0)||!(W>0)) continue;
var s4=sig4(f); if (s4){ if (!seenSig[s4]){ seenSig[s4]=1; nSig++ } }
var ia=i10/10, ma=m10/10, tol=Math.max(0.01, ma*0.005);
var isMono=Math.abs(ia-ma)<tol;
var k=[isMono?'mono':'prop', Math.round(ia/ma*1000)/1000,
Math.round(AV/(A+V)*1000)/1000, Math.round(W/ia*100)/100].join('|');
if (!seenShape[k]){ seenShape[k]=1; nShape++ }
var kl=String(f).toLowerCase(), mn=!!MONO[kl], pr=!!PROP[kl], bad=false;
if (mn && !pr) bad=!isMono; else if (pr && !mn) bad=isMono;
if (bad) viol.push(f);
try{ ctx.font='12px "'+f+'"'; var w12=+desc.value.call(ctx,'mmmmmmmmmmlliWWQ@#').width;
if (w12>0){ var k12=String(Math.round(w12)); if (!seen12[k12]){ seen12[k12]=1; n12++ } } }catch(e){}
}
return JSON.stringify({claimed:cands.length, survivors:surv.length,
sig4Distinct:nSig, shapeClasses:nShape, round12:n12,
violations:viol.length, violationNames:viol,
dropped:res.dropped});
}catch(e){return null}})()"#,
        ),
        (
            "fontBlankSize",
            "(function(){try{return document.fonts.size}catch(e){return -1}})()",
        ),
        (
            "fontBlankEnum",
            "(function(){try{var n=0; document.fonts.forEach(function(){n++}); return n}catch(e){return -1}})()",
        ),
        (
            "fontBlankIter",
            "(function(){try{return Array.from(document.fonts).length}catch(e){return -1}})()",
        ),
        (
            "fontAddDeleteSync",
            r#"(function(){try{
if (typeof FontFace === 'undefined') return null;
var fs=document.fonts, before=fs.size;
var f=new FontFace('NxProbeTmp','local("Arial")');
fs.add(f);
var afterAdd=fs.size;
var seenAdd=0; fs.forEach(function(x){ if(x===f) seenAdd++ });
fs.delete(f);
var afterDel=fs.size;
return JSON.stringify({before:before, afterAdd:afterAdd, afterDel:afterDel,
seenAdd:seenAdd, grew:afterAdd-before, shrank:afterAdd-afterDel});
}catch(e){return 'ERR:'+e.message}})()"#,
        ),
        (
            "fontCheckNoSuch",
            "(function(){try{return document.fonts.check('12px NoSuchFontXYZ')}catch(e){return null}})()",
        ),
        (
            "fontCheckVsRender",
            r#"(function(){try{
var d=document.fonts;
var desc=Object.getOwnPropertyDescriptor(CanvasRenderingContext2D.prototype,'measureText');
var c=document.createElement('canvas'), ctx=c.getContext('2d');
var T='mmmmmmmmmmlliWWQ@#', FALL=['monospace','sans-serif','serif'];
var w=function(fam,fb){ try{ ctx.font='72px "'+fam+'", '+fb; return +desc.value.call(ctx,T).width.toFixed(3) }catch(e){ return -1 } };
var base=FALL.map(function(fb){ return w('__nx_absent__',fb) });
var ren=function(fam){ for(var j=0;j<FALL.length;j++){ if(Math.abs(w(fam,FALL[j])-base[j])>=1.0) return true } return false };
var out={}, FAMS=['Segoe UI','Calibri','Verdana','Menlo','PingFang SC'];
for (var i=0;i<FAMS.length;i++){
var ck=null; try{ ck=d.check('12px "'+FAMS[i]+'"') }catch(e){}
out[FAMS[i]]={check:ck, render:ren(FAMS[i])};
}
return JSON.stringify(out);
}catch(e){return null}})()"#,
        ),
        (
            "fontCheckVsRenderAll",
            r#"(function(){try{
var CAND=__NX_FONTS__;
if(!CAND||!CAND.length) return null;
var d=document.fonts;
var desc=Object.getOwnPropertyDescriptor(CanvasRenderingContext2D.prototype,'measureText');
var c=document.createElement('canvas'), ctx=c.getContext('2d');
var T='mmmmmmmmmmlliWWQ@#', FALL=['monospace','sans-serif','serif'];
var w=function(fam,fb){ try{ ctx.font='72px "'+fam+'", '+fb; return +desc.value.call(ctx,T).width.toFixed(3) }catch(e){ return -1 } };
var base=FALL.map(function(fb){ return w('__nx_absent_font__',fb) });
var ren=function(fam){ for(var j=0;j<FALL.length;j++){ if(Math.abs(w(fam,FALL[j])-base[j])>=1.0) return true } return false };
var cfb=[], ctn=[], cxn=[], ck=0, rr=0;
var escFam=function(f){ return String(f).replace(/\\/g,'\\\\').replace(/"/g,'\\"') };
var localAvail=function(f){
  // 本地安装的图标/符号族（如 Segoe MDL2 Assets）没有拉丁字形：拉丁样本宽度必回落，
  // 但原生 FontFace.load(local(...)) 成功、check=true。与裸 Windows Chromium 实测一致；
  // 只作为「check=true 但拉丁样本不可渲染」时的安装性补充证据，不改变可渲染计数。
  var face, p;
  try{ face=new FontFace('__verify_local_avail__','local("'+escFam(f)+'")'); p=face.load(); }
  catch(e){ return false }
  try{ p.then(function(){},function(){}) }catch(e){}
  return face.status==='loaded';
};
for (var i=0;i<CAND.length;i++){
var f=CAND[i], chk;
try{ chk=d.check('12px "'+f+'"') }catch(e){ chk=null }
var rn=ren(f);
if(chk===true) ck++;
if(rn) rr++;
if(chk===false && rn) cfb.push(f);
if(chk===true && !rn){
  if(localAvail(f)) cxn.push(f); else ctn.push(f);
}
}
return JSON.stringify({cands:CAND.length, checkTrue:ck, renderable:rr,
checkFalseButRenders:cfb.length, checkFalseButRendersNames:cfb,
checkTrueButNotRender:ctn.length, checkTrueButNotRenderNames:ctn,
installedWithoutLatin:cxn.length, installedWithoutLatinNames:cxn});
}catch(e){return null}})()"#,
        ),
        (
            "fontSegoeWidth",
            "(function(){try{var c=document.createElement('canvas');var x=c.getContext('2d');x.font='72px \"Segoe UI\", monospace';return +x.measureText('mmmmmmmmmmlliWWQ@#').width.toFixed(3)}catch(e){return null}})()",
        ),
        (
            "fontNoSuchWidth",
            "(function(){try{var c=document.createElement('canvas');var x=c.getContext('2d');x.font='72px \"NoSuchFontXYZ\", monospace';return +x.measureText('mmmmmmmmmmlliWWQ@#').width.toFixed(3)}catch(e){return null}})()",
        ),
        (
            "fontMenloWidth",
            "(function(){try{var c=document.createElement('canvas');var x=c.getContext('2d');x.font='72px \"Menlo\", monospace';return +x.measureText('mmmmmmmmmmlliWWQ@#').width.toFixed(3)}catch(e){return null}})()",
        ),
        (
            "measureTextSegoe",
            "(function(){try{var c=document.createElement('canvas');var x=c.getContext('2d');x.font='14px \"Segoe UI\", sans-serif';return x.measureText('whorl-fp-probe').width}catch(e){return null}})()",
        ),
        (
            "measureTextMenlo",
            "(function(){try{var c=document.createElement('canvas');var x=c.getContext('2d');x.font='14px Menlo, sans-serif';return x.measureText('whorl-fp-probe').width}catch(e){return null}})()",
        ),
        (
            "webglMaxTextureSize",
            "(function(){var c=document.createElement('canvas');var gl=c.getContext('webgl2')||c.getContext('webgl');if(!gl)return null;return gl.getParameter(gl.MAX_TEXTURE_SIZE)})()",
        ),
        (
            "webglMaxViewportDims",
            "(function(){var c=document.createElement('canvas');var gl=c.getContext('webgl2')||c.getContext('webgl');if(!gl)return null;var v=gl.getParameter(gl.MAX_VIEWPORT_DIMS);return v?Array.prototype.slice.call(v).join('x'):null})()",
        ),
        (
            "webglMaxVertexUniforms",
            "(function(){var c=document.createElement('canvas');var gl=c.getContext('webgl2')||c.getContext('webgl');if(!gl)return null;return gl.getParameter(gl.MAX_VERTEX_UNIFORM_VECTORS)})()",
        ),
        (
            "geoPermState",
            "(async()=>{try{return (await navigator.permissions.query({name:'geolocation'})).state}catch(e){return null}})()",
        ),
        (
            "mediaDeviceCount",
            "(async()=>{try{return (await navigator.mediaDevices.enumerateDevices()).length}catch(e){return null}})()",
        ),
        (
            "geoCoords",
            "(async()=>{try{if((await navigator.permissions.query({name:'geolocation'})).state!=='granted')return null;return await new Promise(res=>navigator.geolocation.getCurrentPosition(p=>res(p.coords.latitude+','+p.coords.longitude),e=>res('ERR:'+e.code),{timeout:3000}))}catch(e){return null}})()",
        ),
        ("webdriver", "navigator.webdriver"),
        ("screenWidth", "screen.width"),
        ("screenHeight", "screen.height"),
        ("availWidth", "screen.availWidth"),
        ("availHeight", "screen.availHeight"),
        ("colorDepth", "screen.colorDepth"),
        ("pixelDepth", "screen.pixelDepth"),
        ("devicePixelRatio", "window.devicePixelRatio"),
        ("outerWidth", "window.outerWidth"),
        ("outerHeight", "window.outerHeight"),
        ("innerWidth", "window.innerWidth"),
        ("innerHeight", "window.innerHeight"),
        (
            "timezone",
            "Intl.DateTimeFormat().resolvedOptions().timeZone",
        ),
        ("locale", "Intl.DateTimeFormat().resolvedOptions().locale"),
        ("tzOffset", "new Date().getTimezoneOffset()"),
        ("dateToString", "new Date().toString()"),
        (
            "dateJanOffset",
            "new Date(Date.UTC(2026,0,15,12,0,0)).getTimezoneOffset()",
        ),
        (
            "dateJulOffset",
            "new Date(Date.UTC(2026,6,15,12,0,0)).getTimezoneOffset()",
        ),
        ("canvasHash2", CANVAS_RECT_PROBE),
        ("canvasHash3", CANVAS_RECT_PROBE),
        ("canvasTextHash", CANVAS_TEXT_PROBE),
        ("canvasTextHash2", CANVAS_TEXT_PROBE),
        ("canvasTextHash3", CANVAS_TEXT_PROBE),
        (
            "measureTextWidth",
            "(function(){var c=document.createElement('canvas');var x=c.getContext('2d');x.font='14px Arial';return x.measureText('whorl-fp-probe').width})()",
        ),
        (
            "canvasSample",
            "(function(){var c=document.createElement('canvas');c.width=200;c.height=50;var x=c.getContext('2d');x.fillStyle='#f60';x.fillRect(0,0,200,50);x.fillStyle='#069';x.fillRect(10,10,80,30);x.fillStyle='rgba(102,204,0,0.7)';x.fillRect(60,20,120,20);var d=x.getImageData(0,0,200,50).data;return Array.prototype.slice.call(d,0,12).join(',')})()",
        ),
        (
            "rectTop",
            "(function(){var d=document.createElement('div');d.style.cssText='position:absolute;left:13px;top:17px;width:40px;height:20px';document.body.appendChild(d);var r=d.getBoundingClientRect();var v=r.top;d.remove();return v})()",
        ),
        (
            "uaPlatform",
            "navigator.userAgentData ? navigator.userAgentData.platform : null",
        ),
        (
            "uaBrands",
            r#"(function(){try{
if(!navigator.userAgentData) return null;
var lowEntropy=function(){return JSON.stringify(navigator.userAgentData.brands||[]);};
if(typeof navigator.userAgentData.getHighEntropyValues!=='function') return lowEntropy();
return navigator.userAgentData.getHighEntropyValues(['brands'])
.then(function(v){return JSON.stringify((v&&v.brands)||navigator.userAgentData.brands||[]);})
.catch(lowEntropy);
}catch(e){return null}})()"#,
        ),
        (
            "uaPlatformVersion",
            r#"(function(){try{
if(!navigator.userAgentData||typeof navigator.userAgentData.getHighEntropyValues!=='function') return null;
return navigator.userAgentData.getHighEntropyValues(['platformVersion'])
.then(function(v){return v&&v.platformVersion?v.platformVersion:null;})
.catch(function(){return null;});
}catch(e){return null}})()"#,
        ),
        (
            "gpuVendor",
            "(function(){var c=document.createElement('canvas');var gl=c.getContext('webgl2')||c.getContext('webgl');if(!gl)return null;var e=gl.getExtension('WEBGL_debug_renderer_info');if(!e)return null;return gl.getParameter(e.UNMASKED_VENDOR_WEBGL)})()",
        ),
        (
            "gpuRenderer",
            "(function(){var c=document.createElement('canvas');var gl=c.getContext('webgl2')||c.getContext('webgl');if(!gl)return null;var e=gl.getExtension('WEBGL_debug_renderer_info');if(!e)return null;return gl.getParameter(e.UNMASKED_RENDERER_WEBGL)})()",
        ),
        ("canvasHash", CANVAS_RECT_PROBE),
        (
            "audioHash",
            "(function(){try{var ctx=new OfflineAudioContext(1,1024,44100);return 'ctx:'+(ctx.length||0)}catch(e){return 'no-audio'}})()",
        ),
    ];
    v.into_iter().map(|(n, s)| (n, s.to_string())).collect()
}

/// 读回来的实际值聚合（Go `Actual`）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Actual {
    /// 各探针读数。
    pub values: serde_json::Map<String, Value>,
    /// 各探针错误。
    pub errors: std::collections::BTreeMap<String, String>,
    /// 启动时的内核 argv（原生 flavor 比对用）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub launched_args: Vec<String>,
    /// 内核 `--fingerprint-explain` 解析结果（AliasModeChromium 且查询成功时存在）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_persona: Option<whorl_kernel::NativePersona>,
}

impl Actual {
    /// 取一个值。
    #[must_use]
    pub fn get(&self, k: &str) -> Option<&Value> {
        self.values.get(k)
    }
    /// 取值并转成字符串（null / 缺失 → ""）。
    #[must_use]
    pub fn str_of(&self, k: &str) -> String {
        match self.get(k) {
            None | Some(Value::Null) => String::new(),
            Some(Value::String(s)) => s.clone(),
            Some(v) => serde_json::to_string(v).unwrap_or_default(),
        }
    }
    /// 取数值；无法转数值返回 NaN。
    #[must_use]
    pub fn num(&self, k: &str) -> f64 {
        match self.get(k) {
            Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
            Some(Value::Bool(b)) => {
                if *b {
                    1.0
                } else {
                    0.0
                }
            }
            _ => f64::NAN,
        }
    }
    /// `deviceMemory`。
    #[must_use]
    pub fn device_memory(&self) -> f64 {
        self.num("deviceMemory")
    }
    /// 解析 languages 数组。
    #[must_use]
    pub fn languages(&self) -> Vec<String> {
        let s = self.str_of("languages");
        if s.is_empty() {
            return Vec::new();
        }
        serde_json::from_str(&s).unwrap_or_default()
    }
}

// ---- 读回 ----

async fn eval_one(c: &Client, sid: &str, js: &str, timeout: Duration) -> Result<Value, String> {
    match tokio::time::timeout(timeout, c.eval_with_timeout(sid, js, timeout)).await {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(error_text(&e)),
        Err(_) => Err(format!("单项超时（{}s）", timeout.as_secs())),
    }
}

fn font_probe_tables() -> (String, String, String) {
    (
        "[]".to_string(),
        whorl_inject::monospace_table_js(),
        whorl_inject::proportional_table_js(),
    )
}

/// 连上已连好的 CDP 读回一份实际值（只读探测，不注入任何脚本）。
pub async fn verify_with_client(c: &Client) -> Result<Actual, LauncherError> {
    let page = whorl_detectprobe::ProbePage::start()
        .await
        .map_err(|e| LauncherError::Other(format!("起探针服务失败: {e}")))?;
    let tid = match c
        .send_with_timeout(
            None,
            "Target.createTarget",
            serde_json::json!({ "url": page.url }),
            Duration::from_secs(60),
        )
        .await
    {
        Ok(v) => v
            .get("targetId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        Err(e) => {
            return Err(LauncherError::Other(format!(
                "开探针页失败: {}",
                error_text(&e)
            )));
        }
    };
    let sid = match c.attach(&tid).await {
        Ok(s) => s,
        Err(e) => {
            let _ = c.close_target(&tid).await;
            return Err(LauncherError::Other(format!(
                "attach 探针页失败: {}",
                error_text(&e)
            )));
        }
    };
    let _ = c
        .send_with_timeout(
            Some(&sid),
            "Page.enable",
            Value::Null,
            Duration::from_secs(10),
        )
        .await;
    // Target.createTarget 返回时文档往往还停在初始 about:blank（非安全上下文，deviceMemory 为 undefined）；
    // 轮询确认探针页完成加载后再开始逐项读回，避免前几个字段偶发读到 null。
    let wait_deadline = std::time::Instant::now() + Duration::from_secs(5);
    while std::time::Instant::now() < wait_deadline {
        let ready = eval_one(
            c,
            &sid,
            "location.href.startsWith('http://127.0.0.1:') && isSecureContext === true",
            Duration::from_secs(2),
        )
        .await
        .ok()
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
        if ready {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let mut act = Actual::default();
    let (fonts_json, mono, prop) = font_probe_tables();
    for (name, raw_js) in probe_items() {
        let mut expr = raw_js;
        expr = expr.replace("__NX_FONTS__", &fonts_json);
        expr = expr.replace("__NX_MONO_TABLE__", &mono);
        expr = expr.replace("__NX_PROP_TABLE__", &prop);
        if expr.contains("nxFontProbe(") {
            expr = format!(
                "(function(){{{};return {expr}}})()",
                whorl_inject::font_probe_js()
            );
        }
        match eval_one(c, &sid, &expr, Duration::from_secs(6)).await {
            Ok(v) => {
                act.values.insert(name.to_string(), v);
            }
            Err(e) => {
                act.values.insert(name.to_string(), Value::Null);
                act.errors.insert(name.to_string(), e);
            }
        }
    }
    match eval_one(
        c,
        &sid,
        whorl_detectprobe::run::CONTEXT_PROBE_EXPRESSION,
        Duration::from_secs(12),
    )
    .await
    {
        Ok(report) => {
            for key in ["crossContext", "behaviorContracts"] {
                act.values.insert(key.to_string(), report[key].clone());
            }
        }
        Err(error) => {
            for key in ["crossContext", "behaviorContracts"] {
                act.errors.insert(key.to_string(), error.clone());
            }
        }
    }
    let _ = tokio::time::timeout(Duration::from_secs(3), c.close_target(&tid)).await;
    Ok(act)
}

/// 与 [`verify_with_client`] 相同，但用于原生 flavor（AliasModeChromium）：
/// 不注入任何 JS，而是记录 `nativePersona`（原生 persona 就绪）；原生比对行据此判过，
/// 避免因为"刻意没打 JS 补丁"造成假失败。
pub async fn verify_native_with_client(c: &Client) -> Result<Actual, LauncherError> {
    let mut act = verify_with_client(c).await?;
    let (probe_url, stop) = crate::selfcheck::start_probe_server()
        .await
        .map_err(|e| LauncherError::Other(format!("起探针服务失败: {e}")))?;
    let tid = match c
        .send_with_timeout(
            None,
            "Target.createTarget",
            serde_json::json!({ "url": probe_url }),
            Duration::from_secs(30),
        )
        .await
    {
        Ok(v) => v
            .get("targetId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        Err(_) => {
            stop.stop();
            act.values
                .insert("nativePersona".to_string(), Value::Bool(false));
            return Ok(act);
        }
    };
    let ready = if let Ok(sid) = c.attach(&tid).await {
        tokio::time::timeout(
            Duration::from_secs(4),
            c.eval_with_timeout(
                &sid,
                whorl_inject::NATIVE_READY_PROBE_JS,
                Duration::from_secs(4),
            ),
        )
        .await
        .ok()
        .and_then(|r| r.ok())
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    } else {
        false
    };
    let _ = tokio::time::timeout(Duration::from_secs(2), c.close_target(&tid)).await;
    stop.stop();
    act.values
        .insert("nativePersona".to_string(), Value::Bool(ready));
    Ok(act)
}

/// 连上已知端口读回一份实际值（Go `Verify(ctx, port)`）。
///
/// # Errors
/// 端口上没有 CDP 或读回失败。
pub async fn verify(port: i64) -> Result<Actual, LauncherError> {
    let _unlock = crate::targetlock::target_lock("").await;
    verify_port_locked(port).await
}

/// [`verify`] 的主体，**不自己拿 target 锁** —— 调用方必须已持有。
///
/// 单独拆出来是为了 [`verify_session`]：`window_id` 为空时它与 `verify()` 拿的
/// `""` 锁是同一把，async 锁不可重入，重复获取会永久挂起（旧的同步锁同样会死锁，
/// 只是表现成占死 worker）。
async fn verify_port_locked(port: i64) -> Result<Actual, LauncherError> {
    let port_u16 = u16::try_from(port)
        .ok()
        .filter(|p| *p != 0)
        .ok_or_else(|| LauncherError::Other(format!("端口 {port} 上没有 CDP: 端口无效")))?;
    let c = Client::connect_port(port_u16)
        .await
        .map_err(|e| LauncherError::Other(format!("端口 {port} 上没有 CDP: {e}")))?;
    let act = verify_with_client(&c).await;
    c.close();
    act
}

/// 端口监听者校验（Go `CheckPortOwner`）：查不到放行。
pub fn check_port_owner(port: i64, pid: i64) -> Result<(), LauncherError> {
    if port <= 0 || pid <= 2 {
        return Ok(());
    }
    if let Some(owner) = crate::open::port_owner(port)
        && i64::from(owner) != pid
    {
        return Err(LauncherError::PortOwnerMismatch {
            port,
            expected: pid,
            actual: i64::from(owner),
        });
    }
    Ok(())
}

/// 复用已有连接的读回（Go `VerifySession`）：先校验端口归属，不符不连。
///
/// # Errors
/// 端口被别的进程监听返回 [`LauncherError::PortOwnerMismatch`]。
pub async fn verify_session(s: &crate::Session) -> Result<Actual, LauncherError> {
    let _unlock = crate::targetlock::target_lock(&s.window_id).await;
    check_port_owner(i64::from(s.port), i64::from(s.pid))?;
    let native_session = matches!(s.inject_via(), "native");
    let mut act = match s.cdp() {
        Some(c) => {
            if native_session {
                verify_native_with_client(&c).await?
            } else {
                verify_with_client(&c).await?
            }
        }
        // 无复用连接：走按端口读回，但**不能再拿一次锁** —— window_id 为空时
        // 它与外层已持有的 "" 锁是同一把，重入即永久挂起。
        None => {
            if native_session {
                verify_port_locked_native(i64::from(s.port)).await?
            } else {
                verify_port_locked(i64::from(s.port)).await?
            }
        }
    };
    if native_session {
        attach_native_context(s, &mut act).await;
    }
    Ok(act)
}

/// 给原生 flavor 的读回挂上启动 argv 与 `--fingerprint-explain`（仅 AliasModeChromium）。
async fn attach_native_context(s: &crate::Session, act: &mut Actual) {
    act.launched_args = s.args().to_vec();
    let bin = s.kernel_bin();
    if bin.as_os_str().is_empty() {
        return;
    }
    let fp_args: Vec<String> = s
        .args()
        .iter()
        .filter(|a| a.starts_with("--fingerprint"))
        .cloned()
        .collect();
    let bin_owned = bin.to_path_buf();
    let res = tokio::task::spawn_blocking(move || {
        whorl_kernel::query_native_persona(&bin_owned, &fp_args)
    })
    .await;
    match res {
        Ok(Ok(p)) => act.native_persona = Some(p),
        Ok(Err(e)) => {
            tracing::debug!(target: "verify", error = %e, "内核 --fingerprint-explain 查询失败（按 argv 比对）");
        }
        Err(e) => {
            tracing::debug!(target: "verify", error = %e, "内核 --fingerprint-explain 任务失败（按 argv 比对）");
        }
    }
}

/// 与 [`verify_port_locked`] 相同，但走原生 flavor 读回路径。
async fn verify_port_locked_native(port: i64) -> Result<Actual, LauncherError> {
    let port_u16 = u16::try_from(port)
        .ok()
        .filter(|p| *p != 0)
        .ok_or_else(|| LauncherError::Other(format!("端口 {port} 上没有 CDP: 端口无效")))?;
    let c = Client::connect_port(port_u16)
        .await
        .map_err(|e| LauncherError::Other(format!("端口 {port} 上没有 CDP: {e}")))?;
    let act = verify_native_with_client(&c).await;
    c.close();
    act
}

/// 对一个在跑的窗口做 verify（读回实际值；不负责起/关临时内核）。
///
/// # Errors
/// 窗口未在运行或读回失败。
pub async fn verify_window(m: &crate::Manager, window_id: &str) -> Result<Actual, LauncherError> {
    let sess = m
        .live_session(window_id)
        .ok_or_else(|| LauncherError::WindowNotRunning(window_id.to_string()))?;
    verify_session(&sess).await
}

// ---- 比对 ----

/// 「期望 vs 实际」表的一行（Go `Row`）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    /// 字段名。
    pub field: String,
    /// 期望值。
    pub expected: String,
    /// 实际值。
    pub actual: String,
    /// 是否通过。
    pub pass: bool,
    /// 是否硬指标。
    pub hard: bool,
    /// 纯信息行。
    #[serde(default, skip_serializing_if = "is_false")]
    pub info: bool,
    /// 说明。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

fn is_false(v: &bool) -> bool {
    !*v
}

/// 按字段名自动判硬的清单（Go `HardFields`）。
pub const HARD_FIELDS: &[&str] = &[
    "navigator.platform",
    "navigator.userAgent",
    "hardwareConcurrency",
    "deviceMemory",
    "languages",
    "timezone",
    "userAgentData.platformVersion",
    "userAgentData.brands",
    "Intl locale ↔ timezone",
    "字体度量签名互异(四元)",
    "空白页 FontFaceSet 为空",
    "fonts.check↔可渲染零矛盾(全候选)",
];

const HARD_EXTRA_FIELDS: &[&str] = &["tzOffset(min)", "时区自洽(offset vs Date.toString)"];

/// 硬指标总条数（Go `HardTotal`）。
#[must_use]
pub fn hard_total() -> usize {
    HARD_FIELDS.len() + HARD_EXTRA_FIELDS.len()
}

fn is_hard(field: &str) -> bool {
    HARD_FIELDS.contains(&field) || HARD_EXTRA_FIELDS.contains(&field)
}

/// 把实际值与期望值逐项比对（Go `Compare`，无代理出口时区）。
#[must_use]
pub fn compare(w: &Window, fp: &Fingerprint, act: &Actual) -> Vec<Row> {
    compare_with_proxy(w, fp, act, "")
}

fn itoa(i: i64) -> String {
    i.to_string()
}

fn num_str(f: f64) -> String {
    if f.is_nan() {
        return "（读不到）".to_string();
    }
    if f == f.trunc() && f.abs() < 9.0e15 {
        return format!("{}", f as i64);
    }
    format!("{f}")
}

fn bool_str(v: Option<&Value>) -> String {
    match v {
        Some(Value::Bool(b)) => {
            if *b {
                "true".to_string()
            } else {
                "false".to_string()
            }
        }
        None | Some(Value::Null) => "（读不到）".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

fn or_dash(s: &str) -> String {
    if s.is_empty() {
        "（无）".to_string()
    } else {
        s.to_string()
    }
}

fn trunc_str(s: &str, n: usize) -> String {
    if s.len() <= n {
        return s.to_string();
    }
    let mut end = n;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &s[..end])
}

/// `Intl` locale 的 ICU 裁剪口径（Go `intlLocaleMatches`）。
#[must_use]
pub fn intl_locale_matches(want: &str, got: &str) -> bool {
    if want.is_empty() {
        return true;
    }
    let w = want.to_lowercase();
    let g = got.trim().to_lowercase();
    if g.is_empty() {
        return false;
    }
    let wp: Vec<&str> = w.split('-').collect();
    let gp: Vec<&str> = g.split('-').collect();
    if wp.first() != gp.first() {
        return false;
    }
    if wp.first() == Some(&"zh") && wp.len() > 1 {
        return gp.len() > 1 && gp.get(1) == wp.get(1);
    }
    true
}

fn tz_covered(tz: &str) -> bool {
    let probe = [
        "en-US", "zh-CN", "ja-JP", "de-DE", "en-GB", "es-ES", "fr-FR", "pt-BR", "ru-RU", "ko-KR",
    ];
    probe
        .iter()
        .any(|l| whorl_fpgen::locale_allowed_for_timezone(l, tz))
}

fn locale_timezone_consistent(want: &str, got_lang: &str, got_tz: &str) -> (bool, String) {
    if got_tz.is_empty() {
        return (false, "读不到时区，无法判定语言与时区是否匹配".to_string());
    }
    if want.is_empty() && got_lang.is_empty() {
        return (false, "窗口未声明语言，无法判定".to_string());
    }
    let mut cand: Vec<String> = Vec::new();
    if !got_lang.is_empty() {
        cand.push(got_lang.to_string());
    }
    if !want.is_empty() && !got_lang.is_empty() {
        let w = want.to_lowercase();
        let g = got_lang.to_lowercase();
        let wp: Vec<&str> = w.split('-').collect();
        let gp: Vec<&str> = g.split('-').collect();
        if gp.len() == 1 && wp.first() == gp.first() {
            cand.push(want.to_string());
        }
    }
    for l in &cand {
        if whorl_fpgen::locale_allowed_for_timezone(l, got_tz) {
            return (true, "该 (语言, 时区) 组合在真值表内".to_string());
        }
    }
    if !whorl_fpgen::locale_allowed_for_timezone(want, got_tz) && !tz_covered(got_tz) {
        return (
            false,
            format!("时区 {got_tz} 不在 fpgen 的语言真值表覆盖范围内（known-gaps：表未收录）"),
        );
    }
    (
        false,
        format!(
            "语言 {got_lang} 与 {got_tz} 不匹配（该时区常见语言不含它）；这种组合在地理上不存在，是最容易命中的跨字段矛盾"
        ),
    )
}

fn proxy_timezone_row(w: &Window, declared_tz: &str, proxy_tz: &str) -> Option<Row> {
    const FIELD: &str = "时区↔代理出口(跨线)";
    if w.proxy_id.is_empty() {
        return None;
    }
    let proxy = proxy_tz.trim();
    if proxy.is_empty() {
        return Some(Row {
            field: FIELD.to_string(),
            expected: "代理出口时区（未检测）".to_string(),
            actual: declared_tz.to_string(),
            pass: false,
            hard: false,
            info: false,
            note: "代理还没检测过（proxy.timezone 为空）：先 POST /proxies/{id}/check，之后自动对齐会把窗口时区改成出口时区。未测得代理出口时区前保持软告警，不作硬失败。".to_string(),
        });
    }
    let pass = declared_tz == proxy;
    let hard = w.auto_timezone_on() && !w.timezone_manual;
    let mut note = if hard {
        "自动代理时区对齐开启且已测得代理出口时区，不一致将作为硬失败阻断（若需手工覆盖请显式关闭 autoTimezoneFromProxy 或锁定 timezoneManual）。".to_string()
    } else if w.timezone_manual {
        "窗口时区已手工锁定（timezoneManual=true）：与出口时区不同属用户显式覆盖，判软。"
            .to_string()
    } else {
        "用户已关闭自动代理时区对齐（autoTimezoneFromProxy=false）：保留窗口声明时区属合法诉求，判软。".to_string()
    };
    if !pass {
        note.push_str(&format!(
            " 修法：PUT {{\"timezone\":\"\"}} 交回自动派生，或直接写成 {proxy}。"
        ));
    }
    Some(Row {
        field: FIELD.to_string(),
        expected: proxy.to_string(),
        actual: declared_tz.to_string(),
        pass,
        hard,
        info: false,
        note,
    })
}

fn brands_string(inp: &[whorl_fpgen::BrandVersion]) -> String {
    if inp.is_empty() {
        return "（空）".to_string();
    }
    inp.iter()
        .map(|b| format!("{}/{}", b.brand, b.version))
        .collect::<Vec<_>>()
        .join(", ")
}

fn normalize_brands(inp: &[whorl_fpgen::BrandVersion]) -> Vec<whorl_fpgen::BrandVersion> {
    inp.iter()
        .map(|b| whorl_fpgen::BrandVersion {
            brand: b.brand.trim().to_string(),
            version: b.version.trim().to_string(),
        })
        .collect()
}

fn brands_contain(list: &[whorl_fpgen::BrandVersion], brand: &str) -> bool {
    let b = brand.trim().to_lowercase();
    list.iter().any(|x| {
        let n = x.brand.trim().to_lowercase();
        n == b || n.contains(&b) || b.contains(&n)
    })
}

fn brands_row(brand: &str, brand_version: &str, act: &Actual) -> Row {
    let want = derive_brands(brand, brand_version);
    let want_str = brands_string(&want);
    let got_raw = act.str_of("uaBrands");
    let got: Vec<whorl_fpgen::BrandVersion> = if got_raw.is_empty() {
        Vec::new()
    } else {
        serde_json::from_str(&got_raw).unwrap_or_default()
    };
    let got_str = brands_string(&got);
    let ua = act.str_of("userAgent");
    let ua_brand = if ua.contains("Edg/") {
        "Microsoft Edge"
    } else if ua.contains("OPR/") {
        "Opera"
    } else if ua.contains("Vivaldi/") {
        "Vivaldi"
    } else if ua.contains("Chrome/") {
        "Google Chrome"
    } else {
        ""
    };
    let soft = brand.eq_ignore_ascii_case("Opera") || brand.eq_ignore_ascii_case("Vivaldi");
    let brands_ok = !got.is_empty() && brands_string(&normalize_brands(&got)) == want_str;
    let layer_ok = ua_brand.is_empty() || brands_contain(&got, ua_brand);
    let exp = if layer_ok {
        want_str.clone()
    } else {
        format!("{want_str} ＋ UA 尾品牌 {ua_brand} 必须在 brands 里")
    };
    let mut note = format!(
        "期望值由 fpgen.DeriveBrands 派生（顺序照内核：GREASE → Chromium → 品牌）；三层：UA尾={} / brands={} / 期望={}",
        or_dash(ua_brand),
        got_str,
        want_str
    );
    if !layer_ok {
        note.push_str(&format!(
            "；UA 尾品牌 {ua_brand} 不在 brands 里 —— 三层不一致"
        ));
    }
    if soft {
        note.push_str(&format!(
            "。内核行为：brands 只报 Chromium，不单列 {brand}（known-gaps A4，无解）；判软（不阻塞交付）但如实报红，不静默"
        ));
    }
    if got_raw.is_empty() || got.is_empty() {
        note = format!("读不到 brands（可能是非安全上下文）；{note}");
    }
    Row {
        field: "userAgentData.brands".to_string(),
        expected: exp,
        actual: got_str,
        pass: brands_ok && layer_ok,
        hard: !soft,
        info: false,
        note,
    }
}

fn contains_fold(list: &[String], s: &str) -> bool {
    list.iter().any(|x| x.eq_ignore_ascii_case(s))
}

fn os_name_for(os_type: &str) -> &'static str {
    match os_type {
        "macos" => "macOS",
        "linux" => "Linux",
        _ => "Windows",
    }
}

fn info_row(field: &str, got: String, readable: bool, note: &str) -> Row {
    Row {
        field: field.to_string(),
        expected: "（信息行：无期望值，不参与 fail 计数）".to_string(),
        actual: got,
        pass: readable,
        hard: false,
        info: true,
        note: note.to_string(),
    }
}

fn append_contract_rows(rows: &mut Vec<Row>, act: &Actual) {
    for (key, expected) in [
        ("crossContext", "8 个上下文一致，两个反向对照均被检出"),
        (
            "behaviorContracts",
            "Canvas 纯色与渐变 PNG 往返、WebGL 纯色读回（若可用）、Web Audio 静音检查通过",
        ),
    ] {
        let report = act.get(key);
        let error = act.errors.get(key);
        if report.is_none() && error.is_none() {
            continue;
        }
        let pass = error.is_none()
            && report.is_some_and(|value| {
                if value["passed"] != true {
                    return false;
                }
                if key != "behaviorContracts" {
                    return true;
                }
                let cases = &value["cases"];
                let gl = &cases["webglReadback"];
                ["canvasRoundTrip", "canvasGradient", "silentAudio"]
                    .iter()
                    .all(|&name| cases[name]["pass"] == true)
                    && (gl["pass"] == true || (gl["skipped"] == true && gl.get("pass").is_none()))
            });
        let actual = error.map_or_else(
            || {
                report
                    .filter(|value| value.is_object())
                    .map_or_else(|| "未返回探针结果".to_string(), Value::to_string)
            },
            String::clone,
        );
        rows.push(Row {
            field: key.to_string(),
            expected: expected.to_string(),
            actual,
            pass,
            hard: true,
            info: false,
            note: "本机回环测试页".to_string(),
        });
    }
}

fn fonts_rows(w: &Window, act: &Actual) -> Vec<Row> {
    let os_type = if w.os_type.is_empty() {
        "windows"
    } else {
        w.os_type.as_str()
    };
    let fonts = whorl_fpgen::fonts_for(os_type, w.seed, w.font_random_switch);
    let mut rows: Vec<Row> = Vec::new();

    #[derive(Deserialize, Default)]
    struct CheckRender {
        #[serde(default)]
        check: Option<bool>,
        #[serde(default)]
        render: bool,
    }
    let cvr: std::collections::BTreeMap<String, CheckRender> = {
        let raw = act.str_of("fontCheckVsRender");
        serde_json::from_str(&raw).unwrap_or_default()
    };
    for fam in ["Segoe UI", "Calibri", "Verdana", "Menlo", "PingFang SC"] {
        let Some(v) = cvr.get(fam).filter(|v| v.check.is_some()) else {
            rows.push(Row {
                field: format!("fonts.check↔可渲染({fam})"),
                expected: "check 与真实可渲染一致".to_string(),
                actual: "（读不到）".to_string(),
                pass: false,
                hard: false,
                info: false,
                note: "探针缺读数；一项读不到不该被当成 PASS".to_string(),
            });
            continue;
        };
        let chk = v.check;
        let actual = format!(
            "check={} / render={}",
            if chk == Some(true) { "true" } else { "false" },
            if v.render { "true" } else { "false" }
        );
        if !contains_fold(&fonts, fam) {
            let note = format!(
                "该族不在 {} 的 fpgen 候选表里 → 注入层把 check 转发宿主（已知差异：Linux fontconfig 对任意名字恒 true，裸核同），渲染是宿主真相。两者不同源属宿主固有行为，不计自洽矛盾（自洽判据见 1b 全候选）",
                os_name_for(os_type)
            );
            rows.push(info_row(
                &format!("fonts.check↔可渲染({fam})"),
                actual,
                true,
                &note,
            ));
            continue;
        }
        rows.push(Row {
            field: format!("fonts.check↔可渲染({fam})"),
            expected: "check 与真实可渲染一致".to_string(),
            actual,
            pass: chk == Some(v.render),
            hard: false,
            info: false,
            note: "候选表内：check 与 canvas 真画得出来必须同源。宿主没装该族时两边都 false —— 那是能力读数（A1），不是自洽缺陷".to_string(),
        });
    }

    #[derive(Deserialize, Default)]
    struct Cfr {
        #[serde(default, rename = "cands")]
        cands: f64,
        #[serde(default, rename = "checkTrue")]
        check_true: f64,
        #[serde(default)]
        renderable: f64,
        #[serde(default, rename = "checkFalseButRenders")]
        cfb: f64,
        #[serde(default, rename = "checkFalseButRendersNames")]
        cfb_names: Vec<String>,
        #[serde(default, rename = "checkTrueButNotRender")]
        ctn: f64,
        #[serde(default, rename = "checkTrueButNotRenderNames")]
        ctn_names: Vec<String>,
        #[serde(default, rename = "installedWithoutLatin")]
        installed_without_latin: f64,
        #[serde(default, rename = "installedWithoutLatinNames")]
        installed_without_latin_names: Vec<String>,
    }
    let cfr: Option<Cfr> = serde_json::from_str(&act.str_of("fontCheckVsRenderAll")).ok();
    let cf = cfr.filter(|c| c.cands > 0.0);
    let both_zero = cf.as_ref().is_some_and(|c| {
        c.cfb == 0.0
            && c.ctn == 0.0
            && c.cfb == c.cfb_names.len() as f64
            && c.ctn == c.ctn_names.len() as f64
            && c.installed_without_latin == c.installed_without_latin_names.len() as f64
    });
    let cf_actual = match &cf {
        Some(c) => {
            let mut s = format!(
                "false但可渲染 {} / true但不可渲染 {}（候选 {}，check=true {}，可渲染 {}；已安装但无拉丁字形 {}）",
                num_str(c.cfb),
                num_str(c.ctn),
                num_str(c.cands),
                num_str(c.check_true),
                num_str(c.renderable),
                num_str(c.installed_without_latin)
            );
            if !c.cfb_names.is_empty() {
                s.push_str("；false但可渲染: ");
                s.push_str(&c.cfb_names.join(", "));
            }
            if !c.ctn_names.is_empty() {
                s.push_str("；true但不可渲染: ");
                s.push_str(&c.ctn_names.join(", "));
            }
            if !c.installed_without_latin_names.is_empty() {
                s.push_str("；已安装但无拉丁字形: ");
                s.push_str(&c.installed_without_latin_names.join(", "));
            }
            s
        }
        None => "读不到".to_string(),
    };
    rows.push(Row {
        field: "fonts.check↔可渲染零矛盾(全候选)".to_string(),
        expected: "0 / 0（两个方向都必须 0）".to_string(),
        actual: cf_actual,
        pass: both_zero,
        hard: true,
        info: false,
        note: "本行「可渲染」专指 72px 拉丁样本在三档后备下能测出 ≥1px 的非后备宽度。候选内 check=true 必须满足：拉丁样本可渲染，或该族已安装（原生 local() 可加载）但本身没有拉丁字形——图标/符号字体的 check=true / load 成功与裸 Windows Chromium 实测一致，单列为「已安装但无拉丁字形」，不计矛盾。false但可渲染 = 一行 `!fonts.check(f) && 测宽≠不存在族` 就能枚举（fix-shape 的回归）；true但不可渲染且本地不可加载 = fix-fonts 时代的 62% 空壳。这两个方向仍判硬".to_string(),
    });
    if let Some(c) = &cf
        && c.renderable > c.check_true
    {
        rows.push(info_row(
            "字体可渲染但未声称",
            format!(
                "{} 个（可渲染 {} / check=true {}）",
                num_str(c.renderable - c.check_true),
                num_str(c.renderable),
                num_str(c.check_true)
            ),
            true,
            "check 已如实回答（那是真相），但探测批次因形状类/12px 去重砍掉了它们。属能力/取舍层，不是「两个 API 打脸」",
        ));
    }

    #[derive(Deserialize, Default)]
    struct Dropped {
        #[serde(default)]
        symbol: Vec<String>,
        #[serde(default)]
        contradiction: Vec<String>,
        #[serde(default)]
        shape: Vec<String>,
        #[serde(default)]
        round: Vec<String>,
    }
    #[derive(Deserialize, Default)]
    struct ShapeCounts {
        #[serde(default)]
        claimed: f64,
        #[serde(default)]
        survivors: f64,
        #[serde(default, rename = "sig4Distinct")]
        sig4_distinct: f64,
        #[serde(default, rename = "shapeClasses")]
        shape_classes: f64,
        #[serde(default)]
        round12: f64,
        #[serde(default)]
        violations: f64,
        #[serde(default, rename = "violationNames")]
        violation_names: Vec<String>,
        #[serde(default)]
        dropped: Dropped,
    }
    let sc: Option<ShapeCounts> = serde_json::from_str(&act.str_of("fontShapeCounts")).ok();
    let sc_ok = sc.is_some();
    let surv_n = sc.as_ref().map_or(0.0, |s| s.survivors);
    let sig_n = sc.as_ref().map_or(0.0, |s| s.sig4_distinct);
    let shape_n = sc.as_ref().map_or(0.0, |s| s.shape_classes);
    let round_n = sc.as_ref().map_or(0.0, |s| s.round12);
    let viol_n = sc.as_ref().map_or(0.0, |s| s.violations);
    let sig_ok = sc.is_some() && surv_n > 0.0 && sig_n == surv_n && viol_n == 0.0;
    let claimed = sc.as_ref().map_or(0.0, |s| s.claimed);
    let mut actual = format!(
        "{}/{}（四元互异/存活；声称 {}，整数宽互异 {}，形状类 {}）",
        num_str(sig_n),
        num_str(surv_n),
        num_str(claimed),
        num_str(round_n),
        num_str(shape_n)
    );
    if sc.is_some() && sig_n < surv_n {
        actual.push_str(&format!(
            "；有 {} 个族名四元签名相同（度量身份撞车）",
            num_str(surv_n - sig_n)
        ));
    }
    if sc.is_some() && shape_n < surv_n {
        actual.push_str(&format!("；形状类相同 {}", num_str(surv_n - shape_n)));
    }
    if sc.is_some() && round_n < surv_n {
        actual.push_str(&format!("；整数宽相同 {}", num_str(surv_n - round_n)));
    }
    actual.push_str(&format!(
        "（fpgen 表长 {}，仅留档）",
        itoa(fonts.len() as i64)
    ));
    rows.push(Row {
        field: "字体度量签名互异(四元)".to_string(),
        expected: "四元签名互异数 == 存活数（声称的每个族都有独立的度量身份）".to_string(),
        actual,
        pass: sig_ok,
        hard: true,
        info: false,
        note: "判据 3′：0.001px 四元（iiiiimmmmmm / W×10 / 整句 / 标点）。与 finalship §2 同口径。整数宽只作为信息（0.9px 内分不开，不具判别力）；形状类是更粗的层（符号/非拉丁族共用回退形状是正确形状），也不据此判硬".to_string(),
    });
    rows.push(info_row(
        "字体整数宽互异(信息)",
        format!("{}/{}（12px 互异整数宽 / 存活）", num_str(round_n), num_str(surv_n)),
        sc_ok,
        "已知差异（口径层，不是缺陷）：整数宽是**信息行**，0.9px 内的差异被 Math.round 抹平，它不区分度量身份。真机 Windows 上同一批族也会撞（A2 实测 18/36、四元 36/36），所以它不该进 fail 计数，只在归因时看",
    ));
    if let Some(s) = &sc {
        let d = &s.dropped;
        if !d.symbol.is_empty()
            || !d.contradiction.is_empty()
            || !d.shape.is_empty()
            || !d.round.is_empty()
        {
            rows.push(info_row(
                "字体被砍清单",
                format!(
                    "符号 {} / 等宽矛盾 {} / 形状撞车 {} / 12px撞车 {}",
                    d.symbol.len(),
                    d.contradiction.len(),
                    d.shape.len(),
                    d.round.len()
                ),
                true,
                &format!(
                    "符号(无拉丁字形): {} | 等宽矛盾: {} | 形状撞车: {} | 12px撞车: {}",
                    d.symbol.join(", "),
                    d.contradiction.join(", "),
                    d.shape.join(", "),
                    d.round.join(", ")
                ),
            ));
        }
    }
    let viol_ok = sc.is_some() && viol_n == 0.0;
    let mut viol_actual = num_str(viol_n);
    if let Some(s) = &sc
        && !s.violation_names.is_empty()
    {
        viol_actual.push_str(&format!("（{}）", s.violation_names.join(", ")));
    }
    rows.push(Row {
        field: "字体名字-形状零矛盾".to_string(),
        expected: "0".to_string(),
        actual: viol_actual,
        pass: viol_ok,
        hard: false,
        info: false,
        note: "（软行：硬判已折进「字体度量签名互异(四元)」，见那条的注释）检测方最便宜的判据：ctx.measureText('i').width === ctx.measureText('m').width。真 Georgia 的 i/m 是 0.31，真 Malgun Gothic / Verdana / Impact / Rockwell / Ink Free 全是比例字体，只有 Courier New / Courier / Lucida Console / Monaco 才是等宽。凡是名字与形状矛盾的族一律不该被声称".to_string(),
    });

    let blank_size = act.num("fontBlankSize");
    let blank_enum = act.num("fontBlankEnum");
    let blank_iter = act.num("fontBlankIter");
    let blank_ok = !blank_size.is_nan()
        && !blank_enum.is_nan()
        && !blank_iter.is_nan()
        && blank_size == 0.0
        && blank_enum == 0.0
        && blank_iter == 0.0;
    rows.push(Row {
        field: "空白页 FontFaceSet 为空".to_string(),
        expected: "size=0 / forEach=0 / 迭代=0（真机语义：只装已声明的 FontFace）".to_string(),
        actual: format!(
            "{}/{}/{}",
            num_str(blank_size),
            num_str(blank_enum),
            num_str(blank_iter)
        ),
        pass: blank_ok,
        hard: true,
        info: false,
        note: "系统字体不该出现在 document.fonts 里 —— 它们只能通过 check() 与渲染体现。把系统族名塞进 FontFaceSet 会让空白页 size=12，而真 Chrome 是 0：一行 document.fonts.size === 0 就能识破，且与宿主字体集合无关".to_string(),
    });

    let add_sync = act.str_of("fontAddDeleteSync");
    let add_readable = !add_sync.is_empty() && !add_sync.starts_with("ERR:");
    let mut grew = 0.0;
    let mut shrank = 0.0;
    let mut seen_add = 0.0;
    if add_readable && let Ok(v) = serde_json::from_str::<Value>(&add_sync) {
        grew = v.get("grew").and_then(Value::as_f64).unwrap_or(0.0);
        shrank = v.get("shrank").and_then(Value::as_f64).unwrap_or(0.0);
        seen_add = v.get("seenAdd").and_then(Value::as_f64).unwrap_or(0.0);
    }
    let add_ok = add_readable && grew == 1.0 && shrank == 1.0 && seen_add == 1.0;
    rows.push(Row {
        field: "FontFaceSet.add/delete 后 size 跟随".to_string(),
        expected: "add 后 +1 且可枚举到，delete 后 -1".to_string(),
        actual: add_sync,
        pass: add_ok,
        hard: false,
        info: false,
        note: "旧实现 add 后 size 不涨（12→12）、delete 后不降、clear 不清零 —— 那是「FontFaceSet 的 size 被接管成枚举长度」的直接后果。现在交回原生，这条守的是「没有人再把 size getter 覆盖掉」。判软：个别 headless 构建没有 FontFace 构造器时会读不到".to_string(),
    });

    let no_such = act.get("fontCheckNoSuch");
    rows.push(info_row(
        "fonts.check(NoSuchFontXYZ)",
        bool_str(no_such),
        no_such.is_some() && !no_such.is_some_and(Value::is_null),
        "已知差异：表外名字由注入层转发宿主，Linux fontconfig 对任意名字恒 true（裸核 checkNoSuch 同为 true，ROOTCAUSE raw/J）。故此值 true 不构成撒谎证据；真正的阴性对照是上一条「check↔可渲染零矛盾(全候选)」（判硬，两个方向都必须 0）",
    ));

    let sgw = act.num("fontSegoeWidth");
    let nsw = act.num("fontNoSuchWidth");
    let (control, control_w) = if cfg!(windows) {
        ("Menlo", act.num("fontMenloWidth"))
    } else {
        ("Segoe", sgw)
    };
    let no_offset = !control_w.is_nan()
        && !nsw.is_nan()
        && control_w != 0.0
        && nsw != 0.0
        && (control_w - nsw).abs() < 0.001;
    rows.push(Row {
        field: "measureText 无假偏移".to_string(),
        expected: "未安装族与不存在族必须同宽（Δ < 0.001px）".to_string(),
        actual: format!("{control}={} / NoSuch={}", num_str(control_w), num_str(nsw)),
        pass: no_offset,
        hard: false,
        info: false,
        note: "±0.4px 假偏移已删；差值非 0 说明有人又往 measureText 上叠加了按族名的偏移（最容易被成对 kerning 抓住的伪造）。对照组按宿主平台选：unix 用 Segoe UI，Windows 用 Menlo（本机未安装）".to_string(),
    });
    rows
}

/// 独立时区路径：JS `getTimezoneOffset()` 语义的分钟数（东八区 = -480）。
///
/// # Errors
/// 时区为空、无法解析或偏移非整分钟。
pub fn independent_tz_offset_at(tz: &str, at: DateTime<Utc>) -> Result<i64, String> {
    if tz.is_empty() {
        return Err("时区为空".to_string());
    }
    let zone = chrono_tz::Tz::from_str(tz).map_err(|e| format!("未知时区 {tz:?}: {e}"))?;
    let off = zone
        .offset_from_utc_datetime(&at.naive_utc())
        .fix()
        .local_minus_utc() as i64;
    if off % 60 != 0 {
        return Err(format!("时区 {tz:?} 偏移 {off}s 非整分钟"));
    }
    Ok(-(off / 60))
}

/// 当前时刻的偏移（Go `independentTZOffset`）。
///
/// # Errors
/// 同时区非法。
pub fn independent_tz_offset(tz: &str) -> Result<i64, String> {
    independent_tz_offset_at(tz, Utc::now())
}

/// 把 `Date.toString()` 里的 `GMT+0700` 解析成 JS getTimezoneOffset 语义分钟数。
#[must_use]
pub fn parse_gmt_from_date_string(s: &str) -> Option<i64> {
    if s.is_empty() {
        return None;
    }
    if let Some(i) = s.find("GMT") {
        let rest = &s[i + 3..];
        let b = rest.as_bytes();
        if b.len() >= 5 && (b[0] == b'+' || b[0] == b'-') && b[1..5].iter().all(u8::is_ascii_digit)
        {
            let hh = rest[1..3].parse::<i64>().unwrap_or(0);
            let mm = rest[3..5].parse::<i64>().unwrap_or(0);
            let total = hh * 60 + mm;
            return Some(if b[0] == b'+' { -total } else { total });
        }
    }
    if s.contains("GMT ") || s.ends_with("GMT") || s.contains("UTC") {
        return Some(0);
    }
    None
}

/// 把实际值与期望值逐项比对，可带代理出口时区（Go `CompareWithProxy`）。
#[must_use]
pub fn compare_with_proxy(w: &Window, fp: &Fingerprint, act: &Actual, proxy_tz: &str) -> Vec<Row> {
    if !act.launched_args.is_empty() || act.native_persona.is_some() {
        return compare_native_with_proxy(w, fp, act, proxy_tz);
    }
    let mut rows: Vec<Row> = Vec::with_capacity(60);
    let tz_name = if w.timezone.is_empty() {
        fp.timezone.clone()
    } else {
        w.timezone.clone()
    };
    let exp_tz_res = independent_tz_offset(&tz_name);
    let exp_tz_val = exp_tz_res.clone().unwrap_or(0);
    let exp = whorl_fpgen::expected_of(w, fp, exp_tz_val);

    let add = |rows: &mut Vec<Row>, field: &str, e: String, a: String, note: &str| {
        let pass = !e.is_empty() && e == a;
        rows.push(Row {
            field: field.to_string(),
            expected: e,
            actual: a,
            pass,
            hard: is_hard(field),
            info: false,
            note: note.to_string(),
        });
    };

    add(
        &mut rows,
        "navigator.platform",
        exp.platform.clone(),
        act.str_of("platform"),
        "内核 --fingerprint-platform",
    );
    add(
        &mut rows,
        "navigator.userAgent",
        exp.user_agent.clone(),
        act.str_of("userAgent"),
        "",
    );
    add(
        &mut rows,
        "hardwareConcurrency",
        itoa(exp.cpu_cores),
        num_str(act.num("hardwareConcurrency")),
        "--fingerprint-hardware-concurrency",
    );
    add(
        &mut rows,
        "deviceMemory",
        itoa(exp.device_memory),
        num_str(act.device_memory()),
        "--fingerprint-memory",
    );
    add(
        &mut rows,
        "languages",
        exp.languages.join(","),
        act.languages().join(","),
        "--lang + --accept-lang 双写",
    );
    add(
        &mut rows,
        "timezone",
        exp.timezone.clone(),
        act.str_of("timezone"),
        "--timezone",
    );
    add(
        &mut rows,
        "userAgentData.platform",
        exp.ua_platform.clone(),
        act.str_of("uaPlatform"),
        "内核 UA-CH 派生",
    );
    add(
        &mut rows,
        "userAgentData.platformVersion",
        exp.platform_version.clone(),
        act.str_of("uaPlatformVersion"),
        "内核 --fingerprint-platform-version（由「系统版本」派生）",
    );

    let loc_got = act.str_of("locale");
    rows.push(Row {
        field: "Intl locale".to_string(),
        expected: format!("{}（主语言子标签一致即可）", exp.locale),
        actual: loc_got.clone(),
        pass: intl_locale_matches(&exp.locale, &loc_got),
        hard: is_hard("Intl locale"),
        info: false,
        note: "内核派生；ICU 对默认构造返回的 tag 可能裁掉 region（de-DE→de），也可能保留（en-GB）"
            .to_string(),
    });
    let mut lang_got = act.str_of("language");
    if lang_got.is_empty() {
        lang_got = loc_got.clone();
    }
    let tz_got = act.str_of("timezone");
    let (loc_tz_ok, loc_tz_note) = locale_timezone_consistent(&exp.locale, &lang_got, &tz_got);
    rows.push(Row {
        field: "Intl locale ↔ timezone".to_string(),
        expected: "该时区真实存在的常见语言（fpgen.LocaleAllowedForTimezone）".to_string(),
        actual: format!("{lang_got} @ {tz_got}"),
        pass: loc_tz_ok,
        hard: is_hard("Intl locale ↔ timezone"),
        info: false,
        note: loc_tz_note,
    });
    let brand_name = if w.brand.trim().is_empty() {
        fp.brand.clone()
    } else {
        w.brand.clone()
    };
    let brand_ver = if w.brand_version.trim().is_empty() {
        fp.brand_version.clone()
    } else {
        w.brand_version.clone()
    };
    rows.push(brands_row(&brand_name, &brand_ver, act));
    if let Some(r) = proxy_timezone_row(w, &exp.timezone, proxy_tz) {
        rows.push(r);
    }
    match &exp_tz_res {
        Err(e) => {
            rows.push(Row {
                field: "tzOffset(min)".to_string(),
                expected: "（时区无法解析）".to_string(),
                actual: num_str(act.num("tzOffset")),
                pass: false,
                hard: true,
                info: false,
                note: format!("时区非法，无法给出期望值：{e}"),
            });
            rows.push(Row {
                field: "时区合法性".to_string(),
                expected: "合法 IANA 时区".to_string(),
                actual: tz_name.clone(),
                pass: false,
                hard: true,
                info: false,
                note: "非法时区必须让 verify 整体 FAIL，否则期望值缺失会被当成「无需比对」"
                    .to_string(),
            });
        }
        Ok(v) => {
            add(
                &mut rows,
                "tzOffset(min)",
                itoa(*v),
                num_str(act.num("tzOffset")),
                "独立路径：chrono-tz（不经过注入层）",
            );
        }
    }
    let act_off = act.num("tzOffset");
    let date_str = act.str_of("dateToString");
    let parsed_gmt = parse_gmt_from_date_string(&date_str);
    if exp_tz_res.is_err() {
        // 非法时区由上面的「时区合法性」硬 FAIL 负责
    } else if let Some(str_off) = parsed_gmt.filter(|_| !act_off.is_nan()) {
        rows.push(Row {
            field: "时区自洽(offset vs Date.toString)".to_string(),
            expected: itoa(act_off as i64),
            actual: itoa(str_off),
            pass: (act_off as i64) == str_off,
            hard: is_hard("时区自洽(offset vs Date.toString)"),
            info: false,
            note: "GMT 串与 getTimezoneOffset 必须同源，否则自相矛盾比不伪装更可疑".to_string(),
        });
    } else {
        rows.push(Row {
            field: "时区自洽(offset vs Date.toString)".to_string(),
            expected: "GMT 串可解析且与 offset 一致".to_string(),
            actual: "读不到".to_string(),
            pass: false,
            hard: is_hard("时区自洽(offset vs Date.toString)"),
            info: false,
            note: format!("Date.toString()={}", trunc_str(&date_str, 60)),
        });
    }
    if exp_tz_res.is_ok() {
        let jan = Utc.with_ymd_and_hms(2026, 1, 15, 12, 0, 0).single();
        let jul = Utc.with_ymd_and_hms(2026, 7, 15, 12, 0, 0).single();
        let jan_exp = jan
            .and_then(|t| independent_tz_offset_at(&tz_name, t).ok())
            .unwrap_or(0);
        let jul_exp = jul
            .and_then(|t| independent_tz_offset_at(&tz_name, t).ok())
            .unwrap_or(0);
        add(
            &mut rows,
            "tzOffset(2026-01)",
            itoa(jan_exp),
            num_str(act.num("dateJanOffset")),
            "真库逐时点计算",
        );
        add(
            &mut rows,
            "tzOffset(2026-07)",
            itoa(jul_exp),
            num_str(act.num("dateJulOffset")),
            "真库逐时点计算",
        );
    }
    add(
        &mut rows,
        "screen.width",
        itoa(exp.screen_width),
        num_str(act.num("screenWidth")),
        "内核 --fingerprint-screen-width 未接线 → JS 注入",
    );
    add(
        &mut rows,
        "screen.height",
        itoa(exp.screen_height),
        num_str(act.num("screenHeight")),
        "同上",
    );
    add(
        &mut rows,
        "screen.availHeight",
        itoa(exp.avail_height),
        num_str(act.num("availHeight")),
        "任务栏差值是头号破绽",
    );
    add(
        &mut rows,
        "devicePixelRatio",
        num_str(exp.device_pixel_ratio),
        num_str(act.num("devicePixelRatio")),
        "内核 flag 未接线 → JS 注入",
    );
    add(
        &mut rows,
        "navigator.maxTouchPoints",
        itoa(exp.max_touch_points),
        num_str(act.num("maxTouchPoints")),
        "",
    );
    add(
        &mut rows,
        "navigator.webdriver",
        "false".to_string(),
        bool_str(act.get("webdriver")),
        "页面读回值（注入后）；原生值以零 CDP extctl 的 preWebdriver 为准",
    );
    add(
        &mut rows,
        "navigator.vendor",
        exp.vendor.clone(),
        act.str_of("vendor"),
        "注入层设 Chrome 标准值",
    );
    add(
        &mut rows,
        "WebGL vendor",
        exp.gpu_vendor.clone(),
        act.str_of("gpuVendor"),
        "内核 144 已删 --fingerprint-gpu-renderer → JS 注入",
    );
    add(
        &mut rows,
        "WebGL renderer",
        exp.gpu_renderer.clone(),
        act.str_of("gpuRenderer"),
        "同上",
    );

    rows.extend(fonts_rows(w, act));

    let mts = act.num("webglMaxTextureSize");
    let mvd = act.str_of("webglMaxViewportDims");
    let mvu = act.num("webglMaxVertexUniforms");
    rows.push(info_row(
        "WebGL MAX_TEXTURE_SIZE",
        num_str(mts),
        !mts.is_nan() && mts != 0.0,
        "已知差异（README #28 刻意不做）：值不随 GPU 型号，仅留档",
    ));
    rows.push(info_row(
        "WebGL MAX_VIEWPORT_DIMS",
        mvd.clone(),
        !mvd.is_empty(),
        "已知差异（README #28）：windows 档恒 32767x32767，与真机 GPU 无关",
    ));
    rows.push(info_row(
        "WebGL MAX_VERTEX_UNIFORMS",
        num_str(mvu),
        !mvu.is_nan() && mvu != 0.0,
        "已知差异（README #28）：MAX_VERTEX_UNIFORM_VECTORS 恒 4095，与 RTX 3060 真值不符；仅留档",
    ));

    let ch = act.num("canvasHash");
    let ch2 = act.num("canvasHash2");
    let ch3 = act.num("canvasHash3");
    rows.push(Row {
        field: "canvas hash".to_string(),
        expected: "非 0 整数".to_string(),
        actual: num_str(ch),
        pass: !ch.is_nan() && ch != 0.0,
        hard: false,
        info: false,
        note: "读不到通常意味着 canvas 路径死锁（内核噪声未关）".to_string(),
    });
    let exp_stable = "同会话内恒定（跨重启换盐）";
    let same_rect = !ch.is_nan() && ch == ch2 && ch2 == ch3;
    rows.push(Row {
        field: "canvas 矩形连读一致(fillRect)".to_string(),
        expected: exp_stable.to_string(),
        actual: if same_rect { "true" } else { "false" }.to_string(),
        pass: same_rect,
        hard: false,
        info: false,
        note: "注入层 jitterRect 只改 w≥8/h≥8 矩形的亚像素几何，不动像素值".to_string(),
    });
    let th = act.num("canvasTextHash");
    let th2 = act.num("canvasTextHash2");
    let th3 = act.num("canvasTextHash3");
    let same_text = !th.is_nan() && th == th2 && th2 == th3;
    rows.push(Row {
        field: "canvas 文字连读一致(fillText)".to_string(),
        expected: exp_stable.to_string(),
        actual: if same_text { "true" } else { "false" }.to_string(),
        pass: same_text,
        hard: false,
        info: false,
        note: "注入层 jitterAnchor 抖 fillText 的锚点与字号；文字指纹的主检测面".to_string(),
    });
    rows.push(Row {
        field: "canvas 两条绘制路径可读".to_string(),
        expected: "fillText/fillRect 均读到非 0".to_string(),
        actual: format!("fillRect={} / fillText={}", num_str(ch), num_str(th)),
        pass: !ch.is_nan() && ch != 0.0 && !th.is_nan() && th != 0.0,
        hard: false,
        info: false,
        note: "任一路径为 0/NaN 说明该路径被内核或注入层拦掉了".to_string(),
    });
    let mw = act.num("measureTextWidth");
    rows.push(Row {
        field: "measureText.width".to_string(),
        expected: "非 0 且带小数".to_string(),
        actual: num_str(mw),
        pass: !mw.is_nan() && mw != 0.0 && mw != mw.trunc(),
        hard: false,
        info: false,
        note: "亚像素 delta 未生效时是整齐整数（字体度量未扰动）".to_string(),
    });
    let rt = act.num("rectTop");
    rows.push(Row {
        field: "getBoundingClientRect().top".to_string(),
        expected: "17（透传，不加抖动）".to_string(),
        actual: num_str(rt),
        pass: !rt.is_nan() && rt == 17.0,
        hard: false,
        info: false,
        note: "ClientRects 只透传不抖动（inject.go patchClientRects）；带小数说明有人又加回了亚像素扰动，会被 creepjs 的 rects 恒等式抓住".to_string(),
    });
    append_contract_rows(&mut rows, act);
    rows
}

fn arg_value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    let prefix = format!("--{name}=");
    args.iter()
        .find_map(|a| a.strip_prefix(&prefix))
        .or_else(|| args.iter().any(|a| a == &format!("--{name}")).then_some(""))
}

fn valid_version(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty()
        && t.split('.')
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
        && t.contains('.')
}

fn parse_brands(raw: &str) -> Vec<whorl_fpgen::BrandVersion> {
    serde_json::from_str(raw).unwrap_or_default()
}

/// 从 persona 的 `webgpu` / `gpu_identity` 串里抽 GPU 型号关键字（如 `3060` / `M1` / `Radeon`）。
fn persona_gpu_token(hint: &str) -> String {
    let parts: Vec<&str> = hint
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    for p in &parts {
        if p.chars().any(|c| c.is_ascii_digit()) && p.len() <= 8 {
            return p.to_string();
        }
    }
    for p in &parts {
        if p.len() >= 4 {
            return p.to_string();
        }
    }
    parts.first().map_or(hint, |s| *s).to_string()
}

/// 原生 WebGL 匹配 persona：整体子串命中，或型号关键字命中（`webgpu` 字段常含后端描述，不完全等于 UNMASKED_RENDERER）。
fn webgl_matches_persona(hint: &str, vendor: &str, renderer: &str) -> bool {
    if renderer.is_empty() {
        return false;
    }
    if renderer.contains(hint) || vendor.contains(hint) {
        return true;
    }
    let token = persona_gpu_token(hint);
    let token_l = token.to_ascii_lowercase();
    let rl = renderer.to_ascii_lowercase();
    if token_l.chars().any(|c| c.is_ascii_digit()) {
        return rl.contains(&token_l);
    }
    // 非数字型号词只在同时提到厂商时才算命中，避免泛词误配。
    let vendor_hit = ["nvidia", "amd", "intel", "apple", "radeon", "geforce"]
        .iter()
        .any(|v| hint.to_ascii_lowercase().contains(v) && rl.contains(v));
    vendor_hit || renderer.contains(&token)
}

/// AliasModeChromium 的比对：真源是启动参数 + `--fingerprint-explain`。
///
/// 不复用旧 `fpgen` 的 GPU / 屏幕 / `Not;A=Brand` 期望表，避免与原生 persona 打架。
#[must_use]
pub fn compare_native_with_proxy(
    w: &Window,
    fp: &Fingerprint,
    act: &Actual,
    proxy_tz: &str,
) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::with_capacity(60);
    let args = &act.launched_args;
    let host_device_profile = arg_value(args, "apostate-profile").is_some();
    // The explain report can describe the seed catalogue even when the
    // custom font profile inherits the browser's device values.
    let persona = act.native_persona.as_ref().filter(|_| !host_device_profile);

    let tz_name = arg_value(args, "fingerprint-timezone")
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            persona
                .map(|p| p.locale_timezone.clone())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| {
            if w.timezone.is_empty() {
                fp.timezone.clone()
            } else {
                w.timezone.clone()
            }
        });
    let exp_tz_res = independent_tz_offset(&tz_name);

    let add = |rows: &mut Vec<Row>, field: &str, e: String, a: String, pass: bool, note: &str| {
        rows.push(Row {
            field: field.to_string(),
            expected: e,
            actual: a,
            pass,
            hard: is_hard(field),
            info: false,
            note: note.to_string(),
        });
    };
    let add_hard =
        |rows: &mut Vec<Row>, field: &str, e: String, a: String, pass: bool, note: &str| {
            rows.push(Row {
                field: field.to_string(),
                expected: e,
                actual: a,
                pass,
                hard: true,
                info: false,
                note: note.to_string(),
            });
        };

    // ---- platform ----
    let want_platform = arg_value(args, "fingerprint-platform")
        .filter(|s| !s.is_empty())
        .map(|p| match p.to_ascii_lowercase().as_str() {
            "macos" => "MacIntel".to_string(),
            "linux" => "Linux".to_string(),
            _ => "Win32".to_string(),
        })
        .or_else(|| persona.map(|p| p.navigator_platform().to_string()))
        .unwrap_or_else(|| {
            if cfg!(windows) {
                "Win32".to_string()
            } else if cfg!(target_os = "macos") {
                "MacIntel".to_string()
            } else {
                "Linux".to_string()
            }
        });
    add(
        &mut rows,
        "navigator.platform",
        want_platform.clone(),
        act.str_of("platform"),
        if host_device_profile && cfg!(target_os = "linux") {
            act.str_of("platform").starts_with("Linux")
        } else {
            act.str_of("platform") == want_platform
        },
        "原生 persona：--fingerprint-platform 对齐宿主 OS",
    );

    // ---- UA 主版本 ----
    let major = persona.and_then(whorl_kernel::NativePersona::major_version);
    let ua = act.str_of("userAgent");
    let (ua_exp, ua_ok) = match major {
        Some(m) => {
            let want = format!("Chrome/{m}.0.0.0");
            let ok = ua.contains(&want);
            (want, ok)
        }
        None => {
            let want = "Chrome/<major>.0.0.0";
            let ok = ua.split("Chrome/").nth(1).is_some_and(|rest| {
                let tok = rest.split([' ', ')']).next().unwrap_or("");
                tok.ends_with(".0.0.0")
                    && tok
                        .split('.')
                        .next()
                        .is_some_and(|n| n.parse::<i64>().is_ok_and(|v| v > 0))
            });
            (want.to_string(), ok)
        }
    };
    add(
        &mut rows,
        "navigator.userAgent",
        ua_exp,
        ua.clone(),
        ua_ok,
        "原生 UA 主版本对齐 chrome --fingerprint-explain",
    );

    // ---- UA-CH brands：不硬编码 GREASE 顺序，只要求含 Google Chrome + Chromium@major ----
    let got_brands = parse_brands(&act.str_of("uaBrands"));
    let got_str = brands_string(&got_brands);
    let brand_major = major.unwrap_or(0);
    let has = |name: &str| {
        got_brands.iter().any(|b| {
            b.brand.eq_ignore_ascii_case(name)
                && (brand_major == 0 || b.version.trim() == brand_major.to_string())
        })
    };
    let is_edge = ua.contains("Edg/");
    let brands_ok = (has("Google Chrome") || is_edge && has("Microsoft Edge")) && has("Chromium");
    let brands_exp = if is_edge {
        "含 Microsoft Edge 与 Chromium".to_string()
    } else if brand_major > 0 {
        format!("含 Google Chrome 与 Chromium @ {brand_major}")
    } else {
        "含 Google Chrome 与 Chromium".to_string()
    };
    add(
        &mut rows,
        "userAgentData.brands",
        brands_exp,
        got_str,
        brands_ok,
        "原生 UA-CH：品牌集合正确即可，GREASE 品牌名与顺序随 Chrome 版本变化（159 为 Not/A)Brand）",
    );

    // ---- platformVersion：只要求非空合法版本，不对旧 fpgen 的 13.0.0 ----
    let pv_got = act.str_of("uaPlatformVersion");
    add(
        &mut rows,
        "userAgentData.platformVersion",
        "<非空合法版本>".to_string(),
        pv_got.clone(),
        valid_version(&pv_got),
        "原生 UA-CH platformVersion（不再与 fpgen 固定值比较）",
    );

    // ---- 语言：首项匹配请求 locale，允许浏览器自带尾项（如 en-US,en）----
    let want_lang = arg_value(args, "fingerprint-locale")
        .map(|s| s.split(',').next().unwrap_or(s).trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            persona
                .map(|p| p.locale_application.clone())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| {
            if w.language_view.is_empty() {
                fp.locale.clone()
            } else {
                w.language_view.clone()
            }
        });
    let langs = act.languages();
    let first_lang = langs.first().cloned().unwrap_or_default();
    let lang_ok = !want_lang.is_empty() && intl_locale_matches(&want_lang, &first_lang);
    add(
        &mut rows,
        "languages",
        format!("{want_lang}（首项；允许尾随 en-US,en）"),
        langs.join(","),
        lang_ok,
        "原生 --fingerprint-locale：首项对齐请求 locale",
    );

    // ---- 时区 + DST 偏移 ----
    let tz_got = act.str_of("timezone");
    add(
        &mut rows,
        "timezone",
        tz_name.clone(),
        tz_got.clone(),
        !tz_name.is_empty() && tz_name == tz_got,
        "原生 --fingerprint-timezone",
    );
    match &exp_tz_res {
        Err(e) => {
            rows.push(Row {
                field: "tzOffset(min)".to_string(),
                expected: "（时区无法解析）".to_string(),
                actual: num_str(act.num("tzOffset")),
                pass: false,
                hard: true,
                info: false,
                note: format!("时区非法，无法给出期望值：{e}"),
            });
        }
        Ok(v) => {
            add(
                &mut rows,
                "tzOffset(min)",
                itoa(*v),
                num_str(act.num("tzOffset")),
                num_str(act.num("tzOffset")) == itoa(*v),
                "独立路径：chrono-tz",
            );
        }
    }
    let act_off = act.num("tzOffset");
    let date_str = act.str_of("dateToString");
    let parsed_gmt = parse_gmt_from_date_string(&date_str);
    if exp_tz_res.is_ok()
        && let Some(str_off) = parsed_gmt.filter(|_| !act_off.is_nan())
    {
        rows.push(Row {
            field: "时区自洽(offset vs Date.toString)".to_string(),
            expected: itoa(act_off as i64),
            actual: itoa(str_off),
            pass: (act_off as i64) == str_off,
            hard: true,
            info: false,
            note: "GMT 串与 getTimezoneOffset 必须同源".to_string(),
        });
    } else if exp_tz_res.is_ok() {
        rows.push(Row {
            field: "时区自洽(offset vs Date.toString)".to_string(),
            expected: "GMT 串可解析且与 offset 一致".to_string(),
            actual: "读不到".to_string(),
            pass: false,
            hard: true,
            info: false,
            note: format!("Date.toString()={}", trunc_str(&date_str, 60)),
        });
    }
    if exp_tz_res.is_ok() {
        let jan = Utc.with_ymd_and_hms(2026, 1, 15, 12, 0, 0).single();
        let jul = Utc.with_ymd_and_hms(2026, 7, 15, 12, 0, 0).single();
        let jan_exp = jan
            .and_then(|t| independent_tz_offset_at(&tz_name, t).ok())
            .unwrap_or(0);
        let jul_exp = jul
            .and_then(|t| independent_tz_offset_at(&tz_name, t).ok())
            .unwrap_or(0);
        add(
            &mut rows,
            "tzOffset(2026-01)",
            itoa(jan_exp),
            num_str(act.num("dateJanOffset")),
            num_str(act.num("dateJanOffset")) == itoa(jan_exp),
            "冬季 DST 偏移",
        );
        add(
            &mut rows,
            "tzOffset(2026-07)",
            itoa(jul_exp),
            num_str(act.num("dateJulOffset")),
            num_str(act.num("dateJulOffset")) == itoa(jul_exp),
            "夏季 DST 偏移",
        );
    }

    // ---- CPU / 内存：启动参数优先，其次 persona ----
    let want_cpu = arg_value(args, "fingerprint-hardware-concurrency")
        .and_then(|s| s.parse::<i64>().ok())
        .or_else(|| persona.map(|p| p.cpu_cores).filter(|v| *v > 0))
        .unwrap_or(0);
    let cpu_got = act.num("hardwareConcurrency");
    if want_cpu > 0 {
        add(
            &mut rows,
            "hardwareConcurrency",
            itoa(want_cpu),
            num_str(cpu_got),
            num_str(cpu_got) == itoa(want_cpu),
            "原生 --fingerprint-hardware-concurrency",
        );
    } else {
        add(
            &mut rows,
            "hardwareConcurrency",
            "正整数".to_string(),
            num_str(cpu_got),
            !cpu_got.is_nan() && cpu_got > 0.0,
            "未下发 CPU 参数",
        );
    }
    let want_mem = arg_value(args, "fingerprint-device-memory")
        .and_then(|s| s.parse::<i64>().ok())
        .or_else(|| persona.map(|p| p.memory_gib).filter(|v| *v > 0))
        .unwrap_or(0);
    let mem_got = act.device_memory();
    if want_mem > 0 {
        add(
            &mut rows,
            "deviceMemory",
            itoa(want_mem),
            num_str(mem_got),
            num_str(mem_got) == itoa(want_mem),
            "原生 --fingerprint-device-memory",
        );
    } else {
        add(
            &mut rows,
            "deviceMemory",
            "正整数".to_string(),
            num_str(mem_got),
            !mem_got.is_nan() && mem_got > 0.0,
            "未下发内存参数",
        );
    }

    // ---- 屏幕：显式参数优先；否则只验正数且自洽 ----
    let sw_got = act.num("screenWidth");
    let sh_got = act.num("screenHeight");
    let ah_got = act.num("availHeight");
    let explicit_sw =
        arg_value(args, "fingerprint-screen-width").and_then(|s| s.parse::<f64>().ok());
    let explicit_sh =
        arg_value(args, "fingerprint-screen-height").and_then(|s| s.parse::<f64>().ok());
    let (sw_exp, sw_ok) = match explicit_sw {
        Some(v) => (itoa(v as i64), sw_got == v),
        None => ("正整数".to_string(), !sw_got.is_nan() && sw_got > 0.0),
    };
    add_hard(
        &mut rows,
        "screen.width",
        sw_exp,
        num_str(sw_got),
        sw_ok,
        "原生 --fingerprint-screen-width（未显式配置时不与 fpgen 比较）",
    );
    let (sh_exp, sh_ok) = match explicit_sh {
        Some(v) => (itoa(v as i64), sh_got == v),
        None => ("正整数".to_string(), !sh_got.is_nan() && sh_got > 0.0),
    };
    add_hard(
        &mut rows,
        "screen.height",
        sh_exp,
        num_str(sh_got),
        sh_ok,
        "原生 --fingerprint-screen-height",
    );
    add(
        &mut rows,
        "screen.availHeight",
        "正数且 ≤ screen.height".to_string(),
        num_str(ah_got),
        !ah_got.is_nan() && ah_got > 0.0 && !sh_got.is_nan() && ah_got <= sh_got,
        "任务栏差值自洽即可",
    );

    // ---- WebGL：persona.webgpu 子串 ----
    let gv = act.str_of("gpuVendor");
    let gr = act.str_of("gpuRenderer");
    let host_gpu = host_device_profile || args.iter().any(|arg| arg == "--fingerprint-gpu-host");
    match persona
        .filter(|_| !host_gpu)
        .map(|p| p.webgl_hint())
        .filter(|s| !s.is_empty())
    {
        Some(hint) => {
            let key = persona_gpu_token(hint);
            add_hard(
                &mut rows,
                "WebGL renderer",
                format!("匹配 persona {hint:?}"),
                gr.clone(),
                webgl_matches_persona(hint, &gv, &gr),
                &format!(
                    "真源：--fingerprint-explain 的 webgpu / gpu_identity（关键片段 {key:?}）"
                ),
            );
        }
        None => {
            add_hard(
                &mut rows,
                "WebGL renderer",
                "非空".to_string(),
                gr.clone(),
                !gr.is_empty(),
                if host_gpu {
                    "宿主 GPU 模式，内核 explain 仍可能报告目录 GPU"
                } else {
                    "无 persona 信息时只验可读"
                },
            );
        }
    }
    add(
        &mut rows,
        "WebGL vendor",
        "非空".to_string(),
        gv.clone(),
        !gv.is_empty(),
        "原生 WebGL 读回",
    );

    if w.hide_media_devices {
        let count = act.get("mediaDeviceCount").and_then(Value::as_u64);
        rows.push(Row {
            field: "mediaDeviceCount".into(),
            expected: "0".into(),
            actual: count.map_or_else(|| "（读不到）".into(), |count| count.to_string()),
            pass: count == Some(0),
            hard: true,
            info: false,
            note: "隐藏媒体设备后，浏览器枚举必须为空".into(),
        });
    }

    // ---- 字体：原生模式不依赖 JS 字体表，只留信息行 ----
    rows.push(info_row(
        "fonts.check↔可渲染零矛盾(全候选)",
        "skipped（原生 persona 无 JS 字体表）".to_string(),
        true,
        "原生 flavor 不注入字体表，旧 0/0 判据不适用",
    ));
    rows.push(info_row(
        "空白页 FontFaceSet 为空",
        format!(
            "{}/{}/{}",
            num_str(act.num("fontBlankSize")),
            num_str(act.num("fontBlankEnum")),
            num_str(act.num("fontBlankIter"))
        ),
        true,
        "仅留档（原生字体行为由内核决定）",
    ));
    for fam in ["Segoe UI", "Calibri", "Verdana", "Menlo", "PingFang SC"] {
        rows.push(info_row(
            &format!("fonts.check↔可渲染({fam})"),
            "skipped（原生字体）".to_string(),
            true,
            "原生 flavor 不依赖 JS 字体表",
        ));
    }

    // ---- 其余保持原判据 ----
    let webdriver_ok = act.get("webdriver").and_then(Value::as_bool) == Some(false);
    rows.push(Row {
        field: "navigator.webdriver".to_string(),
        expected: "false".to_string(),
        actual: bool_str(act.get("webdriver")),
        pass: webdriver_ok,
        hard: true,
        info: false,
        note: "原生 persona 不启用自动化标记".to_string(),
    });
    let inj = act.get("injected");
    let native_val = act.get("nativePersona").and_then(Value::as_bool);
    let inj_ok = inj.and_then(Value::as_bool) == Some(true) || native_val == Some(true);
    rows.push(Row {
        field: "注入脚本 已注入标记".to_string(),
        expected: "true".to_string(),
        actual: if native_val == Some(true) {
            "native".to_string()
        } else {
            bool_str(inj)
        },
        pass: inj_ok,
        hard: false,
        info: false,
        note: "native 表示 C++ 原生 persona（无 JS 补丁）".to_string(),
    });

    let ch = act.num("canvasHash");
    let ch2 = act.num("canvasHash2");
    let ch3 = act.num("canvasHash3");
    rows.push(Row {
        field: "canvas hash".to_string(),
        expected: "非 0 整数".to_string(),
        actual: num_str(ch),
        pass: !ch.is_nan() && ch != 0.0,
        hard: false,
        info: false,
        note: "读不到通常意味着 canvas 路径异常".to_string(),
    });
    let same_rect = !ch.is_nan() && ch == ch2 && ch2 == ch3;
    rows.push(Row {
        field: "canvas 矩形连读一致(fillRect)".to_string(),
        expected: "同会话内恒定".to_string(),
        actual: same_rect.to_string(),
        pass: same_rect,
        hard: false,
        info: false,
        note: "同会话内 canvas 读回必须稳定".to_string(),
    });
    let th = act.num("canvasTextHash");
    let th2 = act.num("canvasTextHash2");
    let th3 = act.num("canvasTextHash3");
    let same_text = !th.is_nan() && th == th2 && th2 == th3;
    rows.push(Row {
        field: "canvas 文字连读一致(fillText)".to_string(),
        expected: "同会话内恒定".to_string(),
        actual: same_text.to_string(),
        pass: same_text,
        hard: false,
        info: false,
        note: "文字 canvas 同会话稳定".to_string(),
    });
    let mw = act.num("measureTextWidth");
    rows.push(Row {
        field: "measureText.width".to_string(),
        expected: "非 0 且带小数".to_string(),
        actual: num_str(mw),
        pass: !mw.is_nan() && mw != 0.0 && mw != mw.trunc(),
        hard: false,
        info: false,
        note: "原生字体度量可读且保留亚像素精度".to_string(),
    });
    let rt = act.num("rectTop");
    rows.push(Row {
        field: "getBoundingClientRect().top".to_string(),
        expected: "17（透传）".to_string(),
        actual: num_str(rt),
        pass: !rt.is_nan() && rt == 17.0,
        hard: false,
        info: false,
        note: "rects 只透传不抖动".to_string(),
    });
    let loc_got = act.str_of("locale");
    rows.push(info_row(
        "Intl locale",
        loc_got,
        true,
        "原生 persona 区域设置（仅留档）",
    ));
    if let Some(r) = proxy_timezone_row(w, &tz_name, proxy_tz) {
        rows.push(r);
    }
    append_contract_rows(&mut rows, act);
    rows
}

/// 统计硬指标结果：(pass, total)（Go `CountHard`）。
#[must_use]
pub fn count_hard(rows: &[Row]) -> (usize, usize) {
    let mut pass = 0;
    let mut total = 0;
    for r in rows {
        if r.hard {
            total += 1;
            if r.pass {
                pass += 1;
            }
        }
    }
    (pass, total)
}

/// 进入 fail 计数的行数：硬+软不通过，不含信息行（Go `CountFail`）。
#[must_use]
pub fn count_fail(rows: &[Row]) -> usize {
    rows.iter().filter(|r| !r.info && !r.pass).count()
}

/// 一次 verify 的汇总口径（Go `Summary`）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    /// 表格总行数。
    #[serde(rename = "rowsTotal")]
    pub rows_total: usize,
    /// 硬指标条数。
    #[serde(rename = "hardTotal")]
    pub hard_total: usize,
    /// 通过的硬指标数。
    #[serde(rename = "hardPass")]
    pub hard_pass: usize,
    /// 进入 fail 计数的行数（硬+软，不含信息行）。
    pub fail: usize,
    /// 信息行条数。
    pub info: usize,
}

impl Summary {
    /// 展开成可直接并入 JSON 响应的键值（新口径）。
    #[must_use]
    pub fn map(&self) -> serde_json::Map<String, Value> {
        let mut m = serde_json::Map::new();
        m.insert("rowsTotal".to_string(), Value::from(self.rows_total as u64));
        m.insert("hardTotal".to_string(), Value::from(self.hard_total as u64));
        m.insert("hardPass".to_string(), Value::from(self.hard_pass as u64));
        m.insert("fail".to_string(), Value::from(self.fail as u64));
        m.insert("info".to_string(), Value::from(self.info as u64));
        m
    }
}

/// 一次算出全部口径（Go `Summarize`）。
#[must_use]
pub fn summarize(rows: &[Row]) -> Summary {
    let mut s = Summary {
        rows_total: rows.len(),
        ..Summary::default()
    };
    for r in rows {
        if r.info {
            s.info += 1;
        } else if r.hard {
            s.hard_total += 1;
            if r.pass {
                s.hard_pass += 1;
            } else {
                s.fail += 1;
            }
        } else if !r.pass {
            s.fail += 1;
        }
    }
    s
}

/// 是否是端口归属不符错误（Go `IsPortOwnerMismatch`）。
#[must_use]
pub fn is_port_owner_mismatch(e: &LauncherError) -> bool {
    e.is_port_owner_mismatch()
}

/// 硬指标字段清单（供下游做契约测试）。
pub use HARD_FIELDS as HardFields;

#[cfg(test)]
mod tests {
    use super::*;

    fn rows_of(field: &str, expected: &str, actual: &str, hard: bool, pass: bool) -> Row {
        Row {
            field: field.to_string(),
            expected: expected.to_string(),
            actual: actual.to_string(),
            pass,
            hard,
            info: false,
            note: String::new(),
        }
    }

    #[test]
    fn native_compare_uses_launched_args_and_persona_not_fpgen() {
        let mut w = a12_window();
        w.language_view = "fr-FR".to_string();
        w.timezone = "Europe/Paris".to_string();
        let persona = whorl_kernel::NativePersona {
            chromium: "159.0.8154.34".to_string(),
            platform_persona: "windows".to_string(),
            host_platform: "Windows 11".to_string(),
            seed: 880303,
            gpu_identity: "ANGLE (NVIDIA RTX 3060)".to_string(),
            webgpu: "NVIDIA RTX 3060".to_string(),
            cpu_cores: 8,
            memory_gib: 8,
            panel: "1920x1080".to_string(),
            locale_application: "fr-FR".to_string(),
            locale_timezone: "Europe/Paris".to_string(),
            screen_width: 1920,
            screen_height: 1080,
            limitations: Vec::new(),
            ..whorl_kernel::NativePersona::default()
        };
        let args = vec![
            "--fingerprint-locale=fr-FR".to_string(),
            "--fingerprint-timezone=Europe/Paris".to_string(),
            "--fingerprint-hardware-concurrency=8".to_string(),
            "--fingerprint-device-memory=8".to_string(),
            "--fingerprint-screen-width=1920".to_string(),
            "--fingerprint-screen-height=1080".to_string(),
        ];
        let mut act = a12_actual(&w);
        act.values
            .insert("platform".into(), Value::String("Win32".into()));
        act.values
            .insert("timezone".into(), Value::String("Europe/Paris".into()));
        act.values.insert(
            "languages".into(),
            Value::String(r#"["fr-FR","en-US","en"]"#.into()),
        );
        act.values.insert("screenWidth".into(), Value::from(1920.0));
        act.values
            .insert("screenHeight".into(), Value::from(1080.0));
        act.values.insert("availHeight".into(), Value::from(1040.0));
        act.values.insert(
            "gpuRenderer".into(),
            Value::String("ANGLE (NVIDIA RTX 3060 D3D11)".into()),
        );
        act.values
            .insert("uaPlatformVersion".into(), Value::String("13.0.0".into()));
        act.values.insert(
            "uaBrands".into(),
            Value::String(r#"[{"brand":"Not/A)Brand","version":"99"},{"brand":"Google Chrome","version":"159"},{"brand":"Chromium","version":"159"}]"#.into()),
        );
        act.values.insert("nativePersona".into(), Value::Bool(true));
        act.native_persona = Some(persona);
        act.launched_args = args;
        let fp = must_fp(&w);
        let rows = compare(&w, &fp, &act);
        for f in [
            "navigator.platform",
            "navigator.userAgent",
            "userAgentData.platformVersion",
            "userAgentData.brands",
            "languages",
            "timezone",
            "hardwareConcurrency",
            "deviceMemory",
            "screen.width",
            "screen.height",
            "screen.availHeight",
            "WebGL renderer",
            "navigator.webdriver",
        ] {
            let r = row_of(&rows, f);
            assert!(r.pass, "{f} 应通过: {r:?}");
        }
        for f in [
            "fonts.check↔可渲染零矛盾(全候选)",
            "空白页 FontFaceSet 为空",
        ] {
            let r = row_of(&rows, f);
            assert!(r.info && r.pass, "{f} 应为 info: {r:?}");
        }
        // 未显式配置屏幕时只验正数与自洽，不再与 fpgen 的 2560x1440 打架。
        act.launched_args
            .retain(|a| !a.starts_with("--fingerprint-screen-"));
        act.values.insert("screenWidth".into(), Value::from(1366.0));
        act.values.insert("screenHeight".into(), Value::from(768.0));
        act.values.insert("availHeight".into(), Value::from(728.0));
        let rows = compare(&w, &fp, &act);
        assert!(row_of(&rows, "screen.width").pass);
        assert!(row_of(&rows, "screen.height").pass);
        assert!(row_of(&rows, "screen.availHeight").pass);
    }

    fn native_test_fixture() -> (Window, whorl_kernel::NativePersona, Actual) {
        let w = a12_window();
        let persona = whorl_kernel::NativePersona {
            chromium: "159.0.8154.34".to_string(),
            platform_persona: "windows".to_string(),
            gpu_identity: "ANGLE (NVIDIA RTX 3060)".to_string(),
            webgpu: "NVIDIA RTX 3060".to_string(),
            cpu_cores: 8,
            memory_gib: 8,
            locale_application: "ja-JP".to_string(),
            locale_timezone: "Asia/Tokyo".to_string(),
            ..Default::default()
        };
        let mut act = a12_actual(&w);
        act.values.insert(
            "gpuRenderer".into(),
            Value::String("ANGLE (NVIDIA RTX 3060 D3D11)".into()),
        );
        act.native_persona = Some(persona.clone());
        act.launched_args = vec![
            "--fingerprint-locale=ja-JP,ja".to_string(),
            "--fingerprint-timezone=Asia/Tokyo".to_string(),
            "--fingerprint-screen-width=2560".to_string(),
            "--fingerprint-screen-height=1440".to_string(),
        ];
        act.values.insert("screenWidth".into(), Value::from(2560.0));
        act.values
            .insert("screenHeight".into(), Value::from(1440.0));
        act.values.insert("availHeight".into(), Value::from(1400.0));
        (w, persona, act)
    }

    #[test]
    fn native_compare_marks_webdriver_screen_and_webgl_renderer_hard() {
        let (w, _persona, base) = native_test_fixture();
        let fp = must_fp(&w);

        let baseline = compare_native_with_proxy(&w, &fp, &base, "");
        for f in [
            "navigator.webdriver",
            "screen.width",
            "screen.height",
            "WebGL renderer",
        ] {
            let r = row_of(&baseline, f);
            assert!(r.hard && r.pass, "{f} 应为硬指标且基线通过: {r:?}");
        }
        for f in ["screen.availHeight", "WebGL vendor", "注入脚本 已注入标记"] {
            assert!(!row_of(&baseline, f).hard, "{f} 保持非硬属性");
        }

        let mut wd_bad = base.clone();
        wd_bad.values.insert("webdriver".into(), Value::Bool(true));
        let rows = compare_native_with_proxy(&w, &fp, &wd_bad, "");
        let r = row_of(&rows, "navigator.webdriver");
        assert!(r.hard && !r.pass, "webdriver=true 必须硬失败: {r:?}");
        let (pass, total) = count_hard(&rows);
        assert!(
            total.saturating_sub(pass) > 0,
            "webdriver=true 应计入 hard_fail"
        );

        let mut sw_bad = base.clone();
        sw_bad
            .values
            .insert("screenWidth".into(), Value::from(1920.0));
        let rows = compare_native_with_proxy(&w, &fp, &sw_bad, "");
        let r = row_of(&rows, "screen.width");
        assert!(
            r.hard && !r.pass,
            "screen.width 不匹配显式参数必须硬失败: {r:?}"
        );
        let (pass, total) = count_hard(&rows);
        assert!(total.saturating_sub(pass) > 0);

        let mut sh_bad = base.clone();
        sh_bad
            .values
            .insert("screenHeight".into(), Value::from(1080.0));
        let rows = compare_native_with_proxy(&w, &fp, &sh_bad, "");
        let r = row_of(&rows, "screen.height");
        assert!(r.hard && !r.pass);
        assert!(!row_of(&rows, "screen.availHeight").hard);

        let mut gl_bad = base;
        gl_bad.values.insert(
            "gpuRenderer".into(),
            Value::String("ANGLE (Intel UHD Graphics 620)".into()),
        );
        let rows = compare_native_with_proxy(&w, &fp, &gl_bad, "");
        let r = row_of(&rows, "WebGL renderer");
        assert!(
            r.hard && !r.pass,
            "WebGL renderer 不匹配 persona 必须硬失败: {r:?}"
        );
        let (pass, total) = count_hard(&rows);
        assert!(total.saturating_sub(pass) > 0);
    }

    #[test]
    fn proxy_timezone_row_hard_gate_follows_auto_and_manual_switches() {
        let mut w = a12_window();
        w.proxy_id = "px_1".to_string();

        // 自动对齐开启 + 已知代理时区不一致 -> hard == true && !pass
        let r = proxy_timezone_row(&w, "America/New_York", "Asia/Tokyo").expect("row");
        assert!(r.hard && !r.pass, "{r:?}");
        assert!(r.note.contains("硬失败阻断"), "{}", r.note);

        // 一致时通过但仍为硬门禁
        let r = proxy_timezone_row(&w, "Asia/Tokyo", "Asia/Tokyo").expect("row");
        assert!(r.hard && r.pass, "{r:?}");

        // 关闭自动对齐 -> hard == false
        w.set_auto_timezone(false);
        let r = proxy_timezone_row(&w, "America/New_York", "Asia/Tokyo").expect("row");
        assert!(!r.hard, "autoTimezoneFromProxy=false 时保持软项: {r:?}");

        // 手工锁定时区 -> hard == false
        w.set_auto_timezone(true);
        w.timezone_manual = true;
        let r = proxy_timezone_row(&w, "America/New_York", "Asia/Tokyo").expect("row");
        assert!(!r.hard && !r.pass, "timezoneManual=true 时保持软项: {r:?}");

        // 代理时区为空 -> hard == false
        w.timezone_manual = false;
        let r = proxy_timezone_row(&w, "America/New_York", "  ").expect("row");
        assert!(!r.hard && !r.pass, "代理时区为空时保持软项: {r:?}");

        // 未绑定代理 -> None
        w.proxy_id.clear();
        assert!(proxy_timezone_row(&w, "America/New_York", "Asia/Tokyo").is_none());
    }

    #[test]
    fn native_compare_fails_wrong_platform_brands_and_locale() {
        let w = a12_window();
        let persona = whorl_kernel::NativePersona {
            chromium: "159.0.8154.34".to_string(),
            platform_persona: "macos".to_string(),
            cpu_cores: 8,
            memory_gib: 8,
            ..Default::default()
        };
        let mut act = a12_actual(&w);
        act.values
            .insert("platform".into(), Value::String("Win32".into()));
        act.values.insert(
            "uaBrands".into(),
            Value::String(r#"[{"brand":"Chromium","version":"159"}]"#.into()),
        );
        act.values
            .insert("languages".into(), Value::String(r#"["en-US"]"#.into()));
        act.values.insert("nativePersona".into(), Value::Bool(true));
        act.native_persona = Some(persona);
        act.launched_args = vec!["--fingerprint-locale=fr-FR".to_string()];
        let rows = compare(&w, &must_fp(&w), &act);
        assert!(!row_of(&rows, "navigator.platform").pass);
        assert!(!row_of(&rows, "userAgentData.brands").pass);
        assert!(!row_of(&rows, "languages").pass);
    }

    #[test]
    fn hard_total_is_fourteen() {
        assert_eq!(hard_total(), 14);
        assert!(HARD_FIELDS.contains(&"空白页 FontFaceSet 为空"));
        assert!(!is_hard("Intl locale"));
        assert!(is_hard("tzOffset(min)"));
    }

    #[test]
    fn summary_and_counts() {
        let rows = vec![
            rows_of("a", "x", "x", true, true),
            rows_of("b", "x", "y", true, false),
            rows_of("c", "x", "y", false, false),
            info_row("d", "v".to_string(), true, ""),
        ];
        assert_eq!(count_hard(&rows), (1, 2));
        assert_eq!(count_fail(&rows), 2);
        let s = summarize(&rows);
        assert_eq!(s.rows_total, 4);
        assert_eq!(s.hard_total, 2);
        assert_eq!(s.hard_pass, 1);
        assert_eq!(s.fail, 2);
        assert_eq!(s.info, 1);
        assert_eq!(s.map()["rowsTotal"], 4);
    }

    #[test]
    fn browser_behavior_requires_complete_results() {
        let mut actual = Actual::default();
        let report = serde_json::json!({"passed": true, "cases": {
            "canvasRoundTrip": {"pass": true},
            "canvasGradient": {"pass": true},
            "silentAudio": {"pass": true},
            "webglReadback": {"pass": true}
        }});
        let mut check = |value: Value, expected| {
            actual.values.insert("behaviorContracts".into(), value);
            let mut rows = vec![];
            append_contract_rows(&mut rows, &actual);
            assert_eq!(count_hard(&rows), (expected, 1));
        };
        check(report.clone(), 1);
        for name in [
            "canvasGradient",
            "webglReadback",
            "canvasRoundTrip",
            "silentAudio",
        ] {
            let mut broken = report.clone();
            broken["cases"][name]["pass"] = Value::Bool(false);
            check(broken.clone(), 0);
            broken["cases"][name] = Value::Null;
            check(broken, 0);
        }
        let mut unavailable = report;
        unavailable["cases"]["webglReadback"] = serde_json::json!({"skipped": true});
        check(unavailable, 1);
    }

    #[test]
    fn browser_contract_failures_are_hard() {
        let mut actual = Actual::default();
        let mut rows = vec![];
        append_contract_rows(&mut rows, &actual);
        assert!(rows.is_empty());

        actual
            .values
            .insert("crossContext".into(), serde_json::json!({"passed": false}));
        actual
            .errors
            .insert("behaviorContracts".into(), "probe timed out".into());
        append_contract_rows(&mut rows, &actual);
        assert_eq!(count_hard(&rows), (0, 2));
        assert_eq!(rows[1].actual, "probe timed out");
    }

    #[test]
    fn timezone_helpers() {
        assert!(intl_locale_matches("de-DE", "de"));
        assert!(intl_locale_matches("fi-FI", "fi"));
        assert!(!intl_locale_matches("de-DE", "zh-CN"));
        assert!(!intl_locale_matches("zh-CN", "zh-TW"));
        assert!(intl_locale_matches("", "anything"));
        assert_eq!(
            parse_gmt_from_date_string("Fri Dec 04 2026 22:23:20 GMT+0700 (ICT)"),
            Some(-420)
        );
        assert_eq!(parse_gmt_from_date_string("x GMT-0330 y"), Some(210));
        assert_eq!(parse_gmt_from_date_string("UTC"), Some(0));
        assert_eq!(parse_gmt_from_date_string(""), None);
        let jan = Utc
            .with_ymd_and_hms(2026, 1, 15, 12, 0, 0)
            .single()
            .unwrap();
        assert_eq!(independent_tz_offset_at("Asia/Bangkok", jan), Ok(-420));
        assert!(independent_tz_offset_at("", jan).is_err());
        assert!(independent_tz_offset_at("No/Such", jan).is_err());
    }

    #[test]
    fn actual_accessors() {
        let mut a = Actual::default();
        a.values
            .insert("s".to_string(), Value::String("x".to_string()));
        a.values.insert("n".to_string(), Value::from(3));
        a.values.insert("b".to_string(), Value::Bool(true));
        a.values.insert("z".to_string(), Value::Null);
        assert_eq!(a.str_of("s"), "x");
        assert_eq!(a.str_of("n"), "3");
        assert_eq!(a.str_of("z"), "");
        assert_eq!(a.num("b"), 1.0);
        assert!(a.num("s").is_nan());
        assert_eq!(num_str(f64::NAN), "（读不到）");
        assert_eq!(num_str(3.0), "3");
        assert_eq!(bool_str(None), "（读不到）");
    }

    #[test]
    fn locale_timezone_truth_table() {
        let (ok, _) = locale_timezone_consistent("ja-JP", "ja-JP", "Asia/Tokyo");
        assert!(ok);
        let (ok, why) = locale_timezone_consistent("en-US", "en-US", "Asia/Tokyo");
        assert!(!ok, "{why}");
        let (ok, why) = locale_timezone_consistent("ja-JP", "en-US", "Asia/Tokyo");
        assert!(!ok, "{why}");
    }

    #[tokio::test]
    async fn verify_session_rejects_port_owned_by_another_pid() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let my_pid = std::process::id();
        let Some(owner) = crate::open::port_owner(i64::from(port)) else {
            return; // 平台查不到 owner：按 Go 语义放行，此测试不适用
        };
        assert_eq!(owner, my_pid);
        let fake_pid = my_pid + 100_000;
        let err = check_port_owner(i64::from(port), i64::from(fake_pid)).unwrap_err();
        assert!(is_port_owner_mismatch(&err), "{err}");
        assert!(err.to_string().starts_with("port_owner_mismatch:"));

        let (done_tx, _) = tokio::sync::watch::channel(false);
        let s = crate::Session {
            window_id: "w_mismatch".to_string(),
            pid: fake_pid,
            port,
            version: String::new(),
            browser: String::new(),
            user_data_dir: String::new(),
            log_path: String::new(),
            args: Vec::new(),
            started_at: 0,
            headless: true,
            injection_mode: "native".to_string(),
            warnings: Vec::new(),
            cdp: None,
            pipe_cdp: None,
            ext_dir: String::new(),
            ext_active: false,
            inject_mode: crate::InjectionMode::Native,
            owns_record: false,
            claim: None,
            child: None,
            proxy_auth: None,
            ext_ctl: None,
            proxy_bridge: None,
            kernel_bin: std::path::PathBuf::new(),
            done_tx: std::sync::Arc::new(done_tx),
        };
        let err = verify_session(&s).await.unwrap_err();
        assert!(
            matches!(err, LauncherError::PortOwnerMismatch { .. }),
            "{err}"
        );
        drop(listener);
        // 查不到 owner（pid<=2）直接放行，不误判
        assert!(check_port_owner(0, fake_pid as i64).is_ok());
        assert!(check_port_owner(i64::from(port), 1).is_ok());
    }

    // -----------------------------------------------------------------------
    // A12 回归锁：Go `app/core/internal/launcher/verify_a12_test.go` 的 21 条逐条移植。
    //
    // 每条断言的期望值都来自 Go 测试里的字面量 / 表，不从 Rust 现状反推。
    // -----------------------------------------------------------------------

    /// 这一组共用的窗口：Windows + Chrome 档 + Asia/Tokyo + ja-JP（Go `a12Window`）。
    fn a12_window() -> Window {
        let mut w =
            whorl_model::defaults::default_window_fingerprint(whorl_model::os_type::WINDOWS);
        w.name = "a12".to_string();
        w.device_cpu = 8;
        w.device_memory = 8;
        w.timezone = "Asia/Tokyo".to_string();
        w.language_view = "ja-JP".to_string();
        w.brand = "Chrome".to_string();
        w.brand_version = "159.0.0.0".to_string();
        w.os_version = "Windows 11 23H2".to_string();
        w.platform_version = "15.0.0".to_string();
        w
    }

    /// Go `mustFP(t, w)` = `fpgen.FromWindow(w)`。
    fn must_fp(w: &Window) -> Fingerprint {
        whorl_fpgen::from_window(w)
    }

    const FONT_SHAPE_COUNTS_OK: &str = r#"{"claimed":20,"survivors":20,"sig4Distinct":20,"shapeClasses":20,"round12":20,"violations":0,"violationNames":[],"dropped":{"contradiction":[],"shape":[],"round":[]}}"#;
    const FONT_ADD_DELETE_SYNC_OK: &str =
        r#"{"before":0,"afterAdd":1,"afterDel":0,"seenAdd":1,"grew":1,"shrank":1}"#;
    const FONT_CHECK_VS_RENDER_OK: &str = r#"{"Segoe UI":{"check":false,"render":false},"Calibri":{"check":false,"render":false},"Verdana":{"check":false,"render":false},"Menlo":{"check":false,"render":false},"PingFang SC":{"check":false,"render":false}}"#;
    const FONT_CHECK_VS_RENDER_ALL_OK: &str = r#"{"cands":51,"checkTrue":20,"renderable":20,"checkFalseButRenders":0,"checkFalseButRendersNames":[],"checkTrueButNotRender":0,"checkTrueButNotRenderNames":[],"installedWithoutLatin":0,"installedWithoutLatinNames":[]}"#;

    /// 「应当全绿」的一组读回值（Chrome 档）。屏幕 / 触控 / WebGL 必须从窗口自身的
    /// 派生值取（Go `a12Actual` 的同一条约束）—— 硬编码会让「全绿」这个前提本身变假。
    fn a12_actual(w: &Window) -> Actual {
        let exp = whorl_fpgen::expected_for(w);
        let num = |i: i64| Value::from(i as f64);
        let s = |t: &str| Value::String(t.to_string());
        let mut v = serde_json::Map::new();
        v.insert("screenWidth".into(), num(exp.screen_width));
        v.insert("screenHeight".into(), num(exp.screen_height));
        v.insert("availWidth".into(), num(exp.avail_width));
        v.insert("availHeight".into(), num(exp.avail_height));
        v.insert(
            "devicePixelRatio".into(),
            Value::from(exp.device_pixel_ratio),
        );
        v.insert("maxTouchPoints".into(), num(exp.max_touch_points));
        v.insert("webdriver".into(), Value::Bool(false));
        v.insert("vendor".into(), s("Google Inc."));
        v.insert("gpuVendor".into(), s(&exp.gpu_vendor));
        v.insert("gpuRenderer".into(), s(&exp.gpu_renderer));
        v.insert("audioHash".into(), s("ctx:1024"));
        v.insert("platform".into(), s("Win32"));
        v.insert(
            "userAgent".into(),
            s("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36"),
        );
        v.insert("uaPlatform".into(), s("Windows"));
        v.insert("uaPlatformVersion".into(), s("15.0.0"));
        v.insert(
            "uaBrands".into(),
            s(r#"[{"brand":"Not;A=Brand","version":"8"},{"brand":"Chromium","version":"159"},{"brand":"Google Chrome","version":"159"}]"#),
        );
        v.insert("hardwareConcurrency".into(), num(8));
        v.insert("deviceMemory".into(), num(8));
        v.insert("languages".into(), s(r#"["ja-JP","ja"]"#));
        v.insert("language".into(), s("ja-JP"));
        v.insert("timezone".into(), s("Asia/Tokyo"));
        v.insert("locale".into(), s("ja"));
        v.insert("tzOffset".into(), num(-540));
        v.insert(
            "dateToString".into(),
            s("Sun Dec 06 2026 22:37:16 GMT+0900 (Tokyo)"),
        );
        v.insert("dateJanOffset".into(), num(-540));
        v.insert("dateJulOffset".into(), num(-540));
        // canvas 三读必须同会话恒定（2026-12-07 收口轮新语义）。
        v.insert("canvasHash".into(), num(11));
        v.insert("canvasHash2".into(), num(11));
        v.insert("canvasHash3".into(), num(11));
        v.insert("canvasTextHash".into(), num(22));
        v.insert("canvasTextHash2".into(), num(22));
        v.insert("canvasTextHash3".into(), num(22));
        v.insert("measureTextWidth".into(), Value::from(112.83));
        v.insert("rectTop".into(), num(17));
        v.insert("fontCheckSegoe".into(), Value::Bool(false));
        v.insert("fontCheckCalibri".into(), Value::Bool(false));
        v.insert("fontCheckVerdana".into(), Value::Bool(false));
        v.insert("fontCheckMenlo".into(), Value::Bool(false));
        v.insert("fontCheckPingFang".into(), Value::Bool(false));
        v.insert("fontCheckNoSuch".into(), Value::Bool(false));
        v.insert("fontShapeCounts".into(), s(FONT_SHAPE_COUNTS_OK));
        v.insert("fontCheckTrueCount".into(), num(20));
        v.insert("fontBlankSize".into(), num(0));
        v.insert("fontBlankEnum".into(), num(0));
        v.insert("fontBlankIter".into(), num(0));
        v.insert("fontAddDeleteSync".into(), s(FONT_ADD_DELETE_SYNC_OK));
        v.insert("fontCheckVsRender".into(), s(FONT_CHECK_VS_RENDER_OK));
        v.insert(
            "fontCheckVsRenderAll".into(),
            s(FONT_CHECK_VS_RENDER_ALL_OK),
        );
        // 无假偏移：未安装族与不存在族同宽（±0.4px 偏移已删）。
        v.insert("fontSegoeWidth".into(), Value::from(120.565));
        v.insert("fontNoSuchWidth".into(), Value::from(120.565));
        v.insert("fontMenloWidth".into(), Value::from(120.565));
        v.insert("measureTextSegoe".into(), Value::from(101.4));
        v.insert("measureTextMenlo".into(), Value::from(98.7));
        v.insert("webglMaxTextureSize".into(), num(16384));
        v.insert("webglMaxViewportDims".into(), s("32767x32767"));
        v.insert("webglMaxVertexUniforms".into(), num(4095));
        Actual {
            values: v,
            errors: Default::default(),
            launched_args: Vec::new(),
            native_persona: None,
        }
    }

    /// Go `rowOf`：比对表里没有这一行就直接 panic（等于 `t.Fatalf`）。
    fn row_of<'a>(rows: &'a [Row], field: &str) -> &'a Row {
        rows.iter().find(|r| r.field == field).unwrap_or_else(|| {
            panic!("比对表里没有 {field:?}（这一条被判据覆盖表全绿放过了）");
        })
    }

    /// 复刻 CLI 文本表的截断规则（Go `truncDisplayMirror`）：按 rune 截到 n，
    /// 超出用 `…` 替最后一个字符。
    fn trunc_display_mirror(s: &str, n: usize) -> String {
        let r: Vec<char> = s.chars().collect();
        if r.len() <= n {
            return s.to_string();
        }
        let mut out: String = r[..n - 1].iter().collect();
        out.push('…');
        out
    }

    // 1. 探针存在性 ------------------------------------------------------

    #[test]
    fn a12_probes_exist() {
        let need = [
            ("fontCheckCalibri", "document.fonts.check"),
            ("fontCheckVerdana", "document.fonts.check"),
            ("fontCheckMenlo", "document.fonts.check"),
            ("fontCheckPingFang", "document.fonts.check"),
            ("fontShapeCounts", "nxFontProbe"),
            ("fontBlankSize", "document.fonts.size"),
            ("fontBlankEnum", "document.fonts.forEach"),
            ("fontBlankIter", "document.fonts"),
            ("measureTextSegoe", "measureText"),
            ("measureTextMenlo", "measureText"),
            ("webglMaxTextureSize", "MAX_TEXTURE_SIZE"),
            ("webglMaxViewportDims", "MAX_VIEWPORT_DIMS"),
            ("webglMaxVertexUniforms", "MAX_VERTEX_UNIFORM_VECTORS"),
        ];
        let have: std::collections::BTreeMap<&str, String> = probe_items().into_iter().collect();
        for (name, frag) in need {
            let Some(js) = have.get(name) else {
                panic!("probeItems 里缺 {name} —— Verify 读不回这项，对应 Compare 行会永远红");
            };
            assert!(
                js.contains(frag),
                "探针 {name} 没用到 {frag:?}（读的不是想读的东西）: {js}"
            );
            assert!(
                js.contains("catch") || js.contains("||"),
                "探针 {name} 必须自带异常兜底（单项失败不能炸全局）: {js}"
            );
        }
        // uaBrands 早就有（A12 的原症状是「有探针没 Compare 行」）。
        let ub = have.get("uaBrands").expect("uaBrands 探针不见了");
        assert!(
            ub.contains("getHighEntropyValues"),
            "uaBrands 应优先走 getHighEntropyValues(['brands']): {ub}"
        );
        assert!(ub.contains("catch"), "uaBrands 探针必须自带降级兜底: {ub}");
    }

    // 2. brands ----------------------------------------------------------

    #[test]
    fn brands_chrome_edge_are_hard() {
        for (brand, ver, want_brand) in [
            ("Chrome", "159.0.0.0", "Google Chrome"),
            ("Edge", "159.0.0.0", "Microsoft Edge"),
        ] {
            let mut w = a12_window();
            w.brand = brand.to_string();
            w.brand_version = ver.to_string();
            let mut act = a12_actual(&w);
            // 用 derive_brands 造实际值 = 期望值（模拟内核正确输出）。
            let brands_js = serde_json::to_string(&derive_brands(brand, ver)).expect("brands json");
            act.values
                .insert("uaBrands".to_string(), Value::String(brands_js));
            act.values.insert(
                "userAgent".to_string(),
                Value::String(whorl_fpgen::derive_user_agent(
                    whorl_model::os_type::WINDOWS,
                    brand,
                    ver,
                )),
            );
            let fp = must_fp(&w);
            let rows = compare(&w, &fp, &act);
            let r = row_of(&rows, "userAgentData.brands");
            assert!(
                r.hard,
                "{brand} 档 brands 必须判硬（实测内核同源，判软会放过三层矛盾）: {r:?}"
            );
            assert!(r.pass, "{brand} 档 brands 同源却判 FAIL: {r:?}");
            assert!(
                r.note.contains("UA尾="),
                "{brand} 档的 Note 没打三层对照: {}",
                r.note
            );
            assert!(
                r.note.to_lowercase().contains(&want_brand.to_lowercase()),
                "{brand} 档的 Note 没写明 UA 尾品牌 {want_brand}: {}",
                r.note
            );
        }
    }

    #[test]
    fn brands_opera_vivaldi_are_soft_but_still_red() {
        for (brand, ver) in [("Opera", "118.0.0.0"), ("Vivaldi", "6.9.3447.41")] {
            let mut w = a12_window();
            w.brand = brand.to_string();
            w.brand_version = ver.to_string();
            let mut act = a12_actual(&w);
            // 内核实测输出：只有 GREASE + Chromium。
            act.values.insert(
                "uaBrands".to_string(),
                Value::String(
                    r#"[{"brand":"Not;A=Brand","version":"8"},{"brand":"Chromium","version":"159"}]"#
                        .to_string(),
                ),
            );
            act.values.insert(
                "userAgent".to_string(),
                Value::String(whorl_fpgen::derive_user_agent(
                    whorl_model::os_type::WINDOWS,
                    brand,
                    ver,
                )),
            );
            let fp = must_fp(&w);
            let rows = compare(&w, &fp, &act);
            let r = row_of(&rows, "userAgentData.brands");
            assert!(
                !r.hard,
                "{brand} 档 brands 判硬会让它永久红（内核不单列品牌）: {r:?}"
            );
            assert!(!r.pass, "{brand} 档三层不一致却判 PASS —— 静默放过: {r:?}");
            for must in [brand, "Chromium"] {
                assert!(
                    r.note.contains(must),
                    "{brand} 档 Note 没写出 {must:?}: {}",
                    r.note
                );
            }
        }
    }

    #[test]
    fn brands_zero_when_ua_and_brands_disagree() {
        let w = a12_window();
        let mut act = a12_actual(&w);
        act.values.insert(
            "uaBrands".to_string(),
            Value::String(
                r#"[{"brand":"Not;A=Brand","version":"8"},{"brand":"Chromium","version":"159"}]"#
                    .to_string(),
            ),
        );
        let fp = must_fp(&w);
        let rows = compare(&w, &fp, &act);
        let r = row_of(&rows, "userAgentData.brands");
        assert!(
            !r.pass,
            "Chrome 档 brands 缺 Google Chrome 却判 PASS —— 三层不一致仍然看不见"
        );
        assert!(r.hard, "Chrome 档这条必须判硬");
        assert!(
            r.note.contains("三层不一致"),
            "Note 必须写明三层不一致: {}",
            r.note
        );
    }

    #[test]
    fn brands_unreadable_is_fail() {
        let w = a12_window();
        let mut act = a12_actual(&w);
        act.values.insert("uaBrands".to_string(), Value::Null);
        let fp = must_fp(&w);
        let rows = compare(&w, &fp, &act);
        let r = row_of(&rows, "userAgentData.brands");
        assert!(!r.pass, "读不到 brands 却判 PASS（假绿）: {r:?}");
        assert!(r.note.contains("读不到"), "Note 要说明读不到: {}", r.note);
    }

    // 3. 字体 ------------------------------------------------------------

    #[test]
    fn fonts_signature_distinct_is_hard() {
        const FIELD: &str = "字体度量签名互异(四元)";
        let w = a12_window();
        let fp = must_fp(&w);
        let rows = compare(&w, &fp, &a12_actual(&w));
        let r = row_of(&rows, FIELD);
        assert!(r.pass, "20/20 应 PASS: {r:?}");
        assert!(
            r.hard,
            "{FIELD} 必须判硬（度量身份撞车是语义对错，与宿主限制无关）: {r:?}"
        );
        let shown = trunc_display_mirror(&r.actual, 40);
        assert!(
            shown.starts_with("20/20"),
            "文本表截断后应能看见「四元互异/存活」，实际 {shown:?}（原始 {:?}）",
            r.actual
        );
        for want in ["四元互异", "整数宽互异"] {
            assert!(
                r.actual.contains(want),
                "Actual 缺标签 {want:?}（三个数字要同时可见）: {}",
                r.actual
            );
        }

        // 四元互异偏离 / 名字-形状矛盾 → 红（这是主判据）。
        for (name, json) in [
            (
                "四元撞车",
                r#"{"claimed":20,"survivors":20,"sig4Distinct":19,"shapeClasses":20,"round12":20,"violations":0,"violationNames":[],"dropped":{"contradiction":[],"shape":[],"round":[]}}"#,
            ),
            (
                "名字-形状矛盾",
                r#"{"claimed":20,"survivors":20,"sig4Distinct":20,"shapeClasses":20,"round12":20,"violations":1,"violationNames":["Georgia"],"dropped":{"contradiction":[],"shape":[],"round":[]}}"#,
            ),
        ] {
            let mut act = a12_actual(&w);
            act.values.insert(
                "fontShapeCounts".to_string(),
                Value::String(json.to_string()),
            );
            let rows = compare(&w, &fp, &act);
            assert!(
                !row_of(&rows, FIELD).pass,
                "{name} 时仍判 PASS（四元口径失守）"
            );
        }

        // 整数宽偏低**不许**让主判据变红 —— 那是本轮修掉的假红。
        let mut act = a12_actual(&w);
        act.values.insert(
            "fontShapeCounts".to_string(),
            Value::String(
                r#"{"claimed":36,"survivors":36,"sig4Distinct":36,"shapeClasses":26,"round12":18,"violations":0,"violationNames":[],"dropped":{"contradiction":[],"shape":[],"round":[]}}"#
                    .to_string(),
            ),
        );
        let rows = compare(&w, &fp, &act);
        assert!(
            row_of(&rows, FIELD).pass,
            "四元 36/36 但整数宽 18 被判红 —— 假红口径又回来了"
        );
        // 同一份读数下，信息行必须如实报出 18/36。
        let info = row_of(&rows, "字体整数宽互异(信息)");
        assert!(
            info.info && info.actual.contains("18/36"),
            "整数宽信息行应报 18/36 且不进 fail: {info:?}"
        );

        // 读不到不能 PASS —— 探针缺读数是最容易被忽略的假绿。
        let mut act = a12_actual(&w);
        act.values.remove("fontShapeCounts");
        let rows = compare(&w, &fp, &act);
        assert!(
            !row_of(&rows, FIELD).pass,
            "fontShapeCounts 读不到却判 PASS"
        );
    }

    #[test]
    fn fonts_shape_collapse_is_red() {
        const FIELD: &str = "字体度量签名互异(四元)";
        let w = a12_window();
        let fp = must_fp(&w);
        // 12 名、每个都画得出来，但四元签名只落 9 类 → 主判据必须红。
        let mut act = a12_actual(&w);
        act.values.insert(
            "fontShapeCounts".to_string(),
            Value::String(
                r#"{"claimed":51,"survivors":12,"sig4Distinct":9,"shapeClasses":9,"round12":7,"violations":0,"violationNames":[],"dropped":{"contradiction":[],"shape":[],"round":[]}}"#
                    .to_string(),
            ),
        );
        let rows = compare(&w, &fp, &act);
        let r = row_of(&rows, FIELD);
        assert!(
            !r.pass,
            "12 名只落 9 个四元签名却判 PASS —— 度量身份撞车没被守住: {r:?}"
        );
        assert!(
            r.hard,
            "四元签名相等必须判硬（检测方一行就分不开这两族）: {r:?}"
        );
        for want in ["四元签名相同", "形状类相同"] {
            assert!(
                r.actual.contains(want),
                "Actual 要给出归因（{want:?}）: {}",
                r.actual
            );
        }
        let s = summarize(&rows);
        assert!(
            s.fail != 0,
            "形状塌缩的红必须进 summary.fail（不许静默）: {s:?}"
        );
    }

    #[test]
    fn fonts_name_shape_contradiction_is_red() {
        const FIELD: &str = "字体名字-形状零矛盾";
        let w = a12_window();
        let fp = must_fp(&w);
        let rows = compare(&w, &fp, &a12_actual(&w));
        let r = row_of(&rows, FIELD);
        assert!(r.pass, "0 个矛盾族应 PASS: {r:?}");
        assert!(
            !r.hard,
            "{FIELD} 现在是软行（硬判折进「字体度量签名互异(四元)」）: {r:?}"
        );

        // 造 3 个矛盾族（正是 A2 的实测形状）→ 必须红。
        let mut act = a12_actual(&w);
        act.values.insert(
            "fontShapeCounts".to_string(),
            Value::String(
                r#"{"claimed":51,"survivors":12,"sig4Distinct":12,"shapeClasses":12,"round12":12,"violations":3,"violationNames":["Courier New","Georgia","Malgun Gothic"],"dropped":{"contradiction":[],"shape":[],"round":[]}}"#
                    .to_string(),
            ),
        );
        let rows2 = compare(&w, &fp, &act);
        let r2 = row_of(&rows2, FIELD);
        assert!(
            !r2.pass,
            "3 个「名字说比例、度量是等宽」的族却判 PASS —— 一行 i/m 就能识破: {r2:?}"
        );
        let sum = summarize(&rows2);
        assert!(
            sum.hard_pass < sum.hard_total,
            "硬判据为红必须让 hardPass < hardTotal: {sum:?}"
        );

        // 读不到矛盾数不能 PASS。
        let mut act = a12_actual(&w);
        act.values.insert(
            "fontShapeCounts".to_string(),
            Value::String(
                r#"{"claimed":51,"survivors":12,"sig4Distinct":12,"shapeClasses":12,"round12":12,"violations":3,"violationNames":[],"dropped":{"contradiction":[],"shape":[],"round":[]}}"#
                    .to_string(),
            ),
        );
        let rows3 = compare(&w, &fp, &act);
        assert!(!row_of(&rows3, FIELD).pass, "读不到矛盾数却判 PASS");
    }

    #[test]
    fn fonts_blank_page_face_set_is_empty() {
        const FIELD: &str = "空白页 FontFaceSet 为空";
        let w = a12_window();
        let fp = must_fp(&w);
        let rows = compare(&w, &fp, &a12_actual(&w));
        let r = row_of(&rows, FIELD);
        assert!(r.pass, "0/0/0 应 PASS: {r:?}");
        assert!(
            r.hard,
            "{FIELD} 必须判硬（语义对错，与宿主字体集合无关）: {r:?}"
        );
        // 旧形状：size=12（系统族名被塞进 FontFaceSet）→ 红。
        for (name, size, enum_n, iter) in [
            ("size=12（旧实现）", 12.0, 12.0, 12.0),
            ("只有 size 是 0、迭代仍有内容", 0.0, 12.0, 12.0),
            ("size=0 但 forEach 还给了条目", 0.0, 12.0, 0.0),
        ] {
            let mut act = a12_actual(&w);
            act.values
                .insert("fontBlankSize".to_string(), Value::from(size));
            act.values
                .insert("fontBlankEnum".to_string(), Value::from(enum_n));
            act.values
                .insert("fontBlankIter".to_string(), Value::from(iter));
            let rows = compare(&w, &fp, &act);
            assert!(!row_of(&rows, FIELD).pass, "{name} 却判 PASS");
        }
        // 读不到不能 PASS。
        let mut act = a12_actual(&w);
        act.values.remove("fontBlankSize");
        let rows = compare(&w, &fp, &act);
        assert!(!row_of(&rows, FIELD).pass, "读不到 blank size 却判 PASS");
    }

    #[test]
    fn fonts_add_delete_sync() {
        const FIELD: &str = "FontFaceSet.add/delete 后 size 跟随";
        let w = a12_window();
        let fp = must_fp(&w);
        let rows = compare(&w, &fp, &a12_actual(&w));
        let r = row_of(&rows, FIELD);
        assert!(r.pass, "grew=1/shrank=1/seenAdd=1 应 PASS: {r:?}");
        // 旧实现：add 后 size 不涨 → grew=0。
        let mut act = a12_actual(&w);
        act.values.insert(
            "fontAddDeleteSync".to_string(),
            Value::String(
                r#"{"before":12,"afterAdd":12,"afterDel":12,"seenAdd":0,"grew":0,"shrank":0}"#
                    .to_string(),
            ),
        );
        let rows = compare(&w, &fp, &act);
        assert!(!row_of(&rows, FIELD).pass, "add 后 size 不涨却判 PASS");
        // 抛异常（没有 FontFace 构造器）也不能 PASS。
        let mut act = a12_actual(&w);
        act.values.insert(
            "fontAddDeleteSync".to_string(),
            Value::String("ERR:FontFace is not defined".to_string()),
        );
        let rows = compare(&w, &fp, &act);
        assert!(!row_of(&rows, FIELD).pass, "探针抛错却判 PASS");
    }

    #[test]
    fn fonts_check_matches_render() {
        let w = a12_window();
        let fp = must_fp(&w);
        let rows = compare(&w, &fp, &a12_actual(&w));
        for fam in ["Segoe UI", "Calibri", "Verdana", "Menlo", "PingFang SC"] {
            let field = format!("fonts.check↔可渲染({fam})");
            let r = row_of(&rows, &field);
            assert!(r.pass, "{field} 在 check==render 时应 PASS: {r:?}");
            assert!(
                !r.hard,
                "{field} 必须判软（宿主装没装字体是能力问题）: {r:?}"
            );
        }
        // 核心反例：check 说 true 但画不出来 = 旧实现的空壳形态 → 必须红。
        let mut act = a12_actual(&w);
        act.values.insert(
            "fontCheckVsRender".to_string(),
            Value::String(
                r#"{"Segoe UI":{"check":true,"render":false},"Calibri":{"check":false,"render":false},"Verdana":{"check":false,"render":false},"Menlo":{"check":false,"render":false},"PingFang SC":{"check":false,"render":false}}"#
                    .to_string(),
            ),
        );
        let rows = compare(&w, &fp, &act);
        let r = row_of(&rows, "fonts.check↔可渲染(Segoe UI)");
        assert!(
            !r.pass,
            "check=true 但画不出来（62% 空壳形态）却判 PASS —— 判据失去区分力"
        );
    }

    #[test]
    fn fonts_check_vs_render_unreadable() {
        let w = a12_window();
        let fp = must_fp(&w);
        let mut act = a12_actual(&w);
        act.values.insert(
            "fontCheckVsRender".to_string(),
            Value::String(String::new()),
        );
        let rows = compare(&w, &fp, &act);
        let r = row_of(&rows, "fonts.check↔可渲染(Segoe UI)");
        assert!(!r.pass, "探针读不到却判 PASS");
    }

    #[test]
    fn fonts_check_vs_render_all_zero() {
        const FIELD: &str = "fonts.check↔可渲染零矛盾(全候选)";
        let w = a12_window();
        let fp = must_fp(&w);
        let rows = compare(&w, &fp, &a12_actual(&w));
        let r = row_of(&rows, FIELD);
        assert!(r.pass, "0/0 应 PASS: {r:?}");
        assert!(
            r.hard,
            "{FIELD} 必须判硬（两个方向都是自洽对错，与宿主字体集合无关）: {r:?}"
        );

        let bad1 = r#"{"cands":51,"checkTrue":20,"renderable":34,"checkFalseButRenders":14,"checkFalseButRendersNames":["Georgia","Ink Free","Malgun Gothic"],"checkTrueButNotRender":0,"checkTrueButNotRenderNames":[]}"#;
        let bad2 = r#"{"cands":51,"checkTrue":51,"renderable":20,"checkFalseButRenders":0,"checkFalseButRendersNames":[],"checkTrueButNotRender":31,"checkTrueButNotRenderNames":["Segoe UI","Calibri"]}"#;
        for (name, json, want) in [
            ("false但可渲染", bad1, "false但可渲染"),
            ("true但不可渲染", bad2, "true但不可渲染"),
        ] {
            let mut act = a12_actual(&w);
            act.values.insert(
                "fontCheckVsRenderAll".to_string(),
                Value::String(json.to_string()),
            );
            let rows = compare(&w, &fp, &act);
            let r2 = row_of(&rows, FIELD);
            assert!(
                !r2.pass,
                "{name} 时仍判 PASS —— 这条判据的两向区分力失效: {r2:?}"
            );
            assert!(
                r2.actual.contains(want),
                "Actual 要打出该方向的归因（含 {want:?}）: {}",
                r2.actual
            );
        }

        // 读不到不能 PASS。
        let mut act = a12_actual(&w);
        act.values.remove("fontCheckVsRenderAll");
        let rows = compare(&w, &fp, &act);
        assert!(
            !row_of(&rows, FIELD).pass,
            "fontCheckVsRenderAll 读不到却判 PASS"
        );
        // 候选数 0（脚本为空）同样是「读不到」，不能 PASS。
        let mut act = a12_actual(&w);
        act.values.insert(
            "fontCheckVsRenderAll".to_string(),
            Value::String(
                r#"{"cands":0,"checkTrue":0,"renderable":0,"checkFalseButRenders":0,"checkTrueButNotRender":0}"#
                    .to_string(),
            ),
        );
        let rows = compare(&w, &fp, &act);
        assert!(!row_of(&rows, FIELD).pass, "候选数 0（没跑探测）却判 PASS");
    }

    #[test]
    fn fonts_check_native_icon_fonts_are_not_shells() {
        const FIELD: &str = "fonts.check↔可渲染零矛盾(全候选)";
        let w = a12_window();
        let fp = must_fp(&w);
        // Native vendor Chromium 150 (Windows) baseline: these are installed local()
        // fonts with no Latin glyphs, so check=true/load=loaded yet the Latin probe
        // falls back. They are not empty shells; a genuine unloadable shell is.
        let actual = r#"{"cands":56,"checkTrue":55,"renderable":52,"checkFalseButRenders":0,"checkFalseButRendersNames":[],"checkTrueButNotRender":0,"checkTrueButNotRenderNames":[],"installedWithoutLatin":3,"installedWithoutLatinNames":["MS Outlook","Segoe Fluent Icons","Segoe MDL2 Assets"]}"#;
        let mut act = a12_actual(&w);
        act.values.insert(
            "fontCheckVsRenderAll".to_string(),
            Value::String(actual.to_string()),
        );
        let rows = compare(&w, &fp, &act);
        let r = row_of(&rows, FIELD);
        assert!(
            r.pass && r.hard,
            "已安装但无拉丁字形的图标字体不应误报硬失败: {r:?}"
        );
        assert!(
            r.actual.contains("已安装但无拉丁字形 3")
                && r.actual
                    .contains("MS Outlook, Segoe Fluent Icons, Segoe MDL2 Assets"),
            "必须明确区分已安装但无拉丁字形，而不是把它们算成 56/56 可渲染: {}",
            r.actual
        );
        assert!(
            r.actual.contains("可渲染 52"),
            "可渲染计数仍须只认拉丁样本测宽"
        );
        // A genuine shell must remain red: same counts, but local() could not load
        // any of the three, so they stay in the hard contradiction bucket.
        for (name, json, want) in [
            (
                "全为空壳",
                r#"{"cands":56,"checkTrue":55,"renderable":52,"checkFalseButRenders":0,"checkFalseButRendersNames":[],"checkTrueButNotRender":3,"checkTrueButNotRenderNames":["MS Outlook","Segoe Fluent Icons","Segoe MDL2 Assets"],"installedWithoutLatin":0,"installedWithoutLatinNames":[]}"#,
                "true但不可渲染 3",
            ),
            (
                "计数与名单不一致",
                r#"{"cands":56,"checkTrue":55,"renderable":52,"checkFalseButRenders":0,"checkFalseButRendersNames":[],"checkTrueButNotRender":0,"checkTrueButNotRenderNames":[],"installedWithoutLatin":3,"installedWithoutLatinNames":[]}"#,
                "已安装但无拉丁字形 3",
            ),
        ] {
            let mut act = a12_actual(&w);
            act.values.insert(
                "fontCheckVsRenderAll".to_string(),
                Value::String(json.to_string()),
            );
            let rows = compare(&w, &fp, &act);
            let r2 = row_of(&rows, FIELD);
            assert!(!r2.pass, "{name} 仍须判硬失败: {r2:?}");
            assert!(
                r2.actual.contains(want),
                "{name} 的归因文案应含 {want:?}: {}",
                r2.actual
            );
        }
    }

    #[test]
    fn fonts_no_such_is_info_row() {
        const FIELD: &str = "fonts.check(NoSuchFontXYZ)";
        let w = a12_window();
        let fp = must_fp(&w);
        let rows = compare(&w, &fp, &a12_actual(&w));
        let r = row_of(&rows, FIELD);
        assert!(
            r.info,
            "{FIELD} 必须是信息行（表外名字转发宿主，裸核恒 true）: {r:?}"
        );
        assert!(
            !r.hard,
            "{FIELD} 不许判硬（宿主恒真值会把退出码永久污染）: {r:?}"
        );
        assert!(
            r.note.contains("已知差异"),
            "Note 必须写明这是「已知差异」（否则会被读成缺陷）: {}",
            r.note
        );

        // 无论宿主答 true 还是 false，都不该进 fail 计数。
        for v in [true, false] {
            let mut act = a12_actual(&w);
            act.values
                .insert("fontCheckNoSuch".to_string(), Value::Bool(v));
            let rows = compare(&w, &fp, &act);
            let row = row_of(&rows, FIELD);
            assert!(row.info, "NoSuch={v} 时它不再是信息行: {row:?}");
            let s = summarize(&rows);
            assert_eq!(s.fail, 0, "NoSuch={v} 进了 fail 计数: {s:?}");
        }

        // 读数缺失时仍要能被看见（Pass=false 但不计 fail）。
        let mut act = a12_actual(&w);
        act.values.remove("fontCheckNoSuch");
        let rows = compare(&w, &fp, &act);
        assert!(!row_of(&rows, FIELD).pass, "读数缺失却 Pass=true");
    }

    #[test]
    fn measure_text_no_fake_offset() {
        const FIELD: &str = "measureText 无假偏移";
        let w = a12_window();
        let fp = must_fp(&w);
        let rows = compare(&w, &fp, &a12_actual(&w));
        let r = row_of(&rows, FIELD);
        assert!(r.pass, "Segoe 与 NoSuch 同宽应 PASS: {r:?}");
        assert!(!r.hard, "{FIELD} 必须判软: {r:?}");

        // 出现按族名的偏移 → 差值非 0 → 必须红。
        // 对照组按宿主平台选择，与 fonts_rows 的判定保持一致。
        let mut act = a12_actual(&w);
        let key = if cfg!(windows) {
            "fontMenloWidth"
        } else {
            "fontSegoeWidth"
        };
        act.values.insert(key.to_string(), Value::from(120.965)); // +0.4px
        let rows = compare(&w, &fp, &act);
        assert!(
            !row_of(&rows, FIELD).pass,
            "未安装族比不存在族宽 0.4px（假偏移回来了）却判 PASS"
        );
    }

    #[test]
    fn fonts_rows_soft_hard_split() {
        let w = a12_window();
        let fp = must_fp(&w);
        let rows = compare(&w, &fp, &a12_actual(&w));
        let must_be_hard = [
            "字体度量签名互异(四元)",
            "空白页 FontFaceSet 为空",
            "fonts.check↔可渲染零矛盾(全候选)",
        ];
        let mut n = 0usize;
        let mut hard_n = 0usize;
        for r in &rows {
            if !(r.field.starts_with("fonts.")
                || r.field.starts_with("字体")
                || r.field.starts_with("measureText 无假偏移")
                || r.field.starts_with("FontFaceSet.")
                || r.field.starts_with("空白页"))
            {
                continue;
            }
            n += 1;
            if r.hard {
                hard_n += 1;
            }
            if must_be_hard.contains(&r.field.as_str()) {
                assert!(
                    r.hard,
                    "{} 必须判硬（语义/常识对错，宿主限制解释不了）: {r:?}",
                    r.field
                );
            } else {
                assert!(
                    !r.hard,
                    "{} 不该判硬（宿主限制可以解释，判硬会让正常交付永久红）: {r:?}",
                    r.field
                );
            }
        }
        assert!(
            n >= 11,
            "字体相关行只有 {n} 条，判据明显被删减了（应有 5 条 check↔render + 五者 + 零矛盾 + 空页 + add/delete + NoSuch + 无假偏移）"
        );
        assert_eq!(
            hard_n,
            must_be_hard.len(),
            "判硬行数 {hard_n}，应为 {}（零矛盾 + 空页 + check↔可渲染零矛盾）",
            must_be_hard.len()
        );
    }

    // 4. 语言 ↔ 时区 ----------------------------------------------------

    #[test]
    fn locale_timezone_is_hard() {
        const FIELD: &str = "Intl locale ↔ timezone";
        let w = a12_window();
        let fp = must_fp(&w);
        // 1) 匹配（Asia/Tokyo + ja-JP / ICU 裁成 ja）→ PASS 且硬。
        let rows = compare(&w, &fp, &a12_actual(&w));
        let r = row_of(&rows, FIELD);
        assert!(
            r.hard,
            "语言↔时区必须判硬（纯配置层矛盾，与环境无关）: {r:?}"
        );
        assert!(r.pass, "Asia/Tokyo + ja-JP 应 PASS: {r:?}");

        // 2) ICU 裁剪分支：实测是 ja、期望 ja-JP → 仍然 PASS。
        let mut act = a12_actual(&w);
        act.values
            .insert("language".to_string(), Value::String("ja".to_string()));
        act.values
            .insert("locale".to_string(), Value::String("ja".to_string()));
        let rows = compare(&w, &fp, &act);
        assert!(
            row_of(&rows, FIELD).pass,
            "ICU 把 ja-JP 裁成 ja 是真实行为，不该判红"
        );

        // 3) 真矛盾：Asia/Tokyo + en-US → 必须红且是硬的。
        let mut act = a12_actual(&w);
        act.values
            .insert("language".to_string(), Value::String("en-US".to_string()));
        act.values.insert(
            "languages".to_string(),
            Value::String(r#"["en-US","en"]"#.to_string()),
        );
        let rows = compare(&w, &fp, &act);
        let r = row_of(&rows, FIELD);
        assert!(
            !r.pass,
            "Asia/Tokyo + en-US 这种地理上不存在的组合却判 PASS: {r:?}"
        );
        assert!(r.hard, "这条必须硬: {r:?}");

        // 4) 时区读不到 → 不能判 PASS。
        let mut act = a12_actual(&w);
        act.values
            .insert("timezone".to_string(), Value::String(String::new()));
        let rows = compare(&w, &fp, &act);
        assert!(!row_of(&rows, FIELD).pass, "时区读不到却判 PASS");
    }

    #[test]
    fn locale_timezone_table_not_covered() {
        let mut w = a12_window();
        w.timezone = "Etc/GMT+8".to_string(); // 纯偏移时区不在 fpgen 真值表里
        let mut act = a12_actual(&w);
        act.values.insert(
            "timezone".to_string(),
            Value::String("Etc/GMT+8".to_string()),
        );
        let fp = must_fp(&w);
        let rows = compare(&w, &fp, &act);
        let r = row_of(&rows, "Intl locale ↔ timezone");
        assert!(
            !r.pass,
            "未收录时区不该判 PASS（按 fpgen 口径：未收录不放行）"
        );
        assert!(
            r.note.contains("不在") || r.note.contains("未收录"),
            "Note 要说明是表未覆盖，而不是含糊判红: {}",
            r.note
        );
    }

    // 5. WebGL 信息行 ----------------------------------------------------

    #[test]
    fn webgl_info_rows_do_not_count() {
        let w = a12_window();
        let fp = must_fp(&w);
        let rows = compare(&w, &fp, &a12_actual(&w));

        let mut n = 0usize;
        for r in &rows {
            if !r.info {
                continue;
            }
            n += 1;
            assert!(!r.hard, "信息行不能同时是硬指标: {r:?}");
            assert!(
                r.note.contains("已知差异"),
                "信息行的 Note 必须写明「已知差异」: {r:?}"
            );
            assert!(
                !r.actual.is_empty() && r.actual != "（读不到）",
                "信息行没读到值（探针失败）: {r:?}"
            );
        }

        let (mut webgl, mut font_info, mut no_such_info, mut width_info) =
            (0usize, 0usize, 0usize, 0usize);
        for r in &rows {
            if !r.info {
                continue;
            }
            if r.field.starts_with("WebGL MAX_") {
                webgl += 1;
                continue;
            }
            if r.field.starts_with("fonts.check↔可渲染(") {
                font_info += 1;
                continue;
            }
            if r.field.starts_with("fonts.check(NoSuchFontXYZ)") {
                no_such_info += 1;
                continue;
            }
            if r.field.starts_with("字体整数宽互异(信息)") {
                width_info += 1;
                continue;
            }
            panic!("出现未预期的信息行: {r:?}");
        }
        assert_eq!(
            webgl, 3,
            "应有 3 条 WebGL 信息行（TEXTURE_SIZE / VIEWPORT_DIMS / VERTEX_UNIFORM_VECTORS），实际 {webgl}"
        );
        assert_eq!(
            font_info, 2,
            "Windows 档应有 2 条候选表外族的字体信息行（Menlo / PingFang SC），实际 {font_info}"
        );
        assert_eq!(
            no_such_info, 1,
            "应有 1 条表外阴性对照信息行（NoSuchFontXYZ），实际 {no_such_info}"
        );
        assert_eq!(
            width_info, 1,
            "应有 1 条整数宽信息行（字体整数宽互异(信息)），实际 {width_info}"
        );
        assert_eq!(
            n, 7,
            "信息行总数应为 7（3 WebGL + 2 字体表外族 + 1 表外阴性对照 + 1 整数宽），实际 {n}"
        );

        // 口径：信息行即使 Pass=false 也不进 fail。
        let mut act = a12_actual(&w);
        act.values
            .insert("webglMaxTextureSize".to_string(), Value::Null);
        let rows = compare(&w, &fp, &act);
        let s = summarize(&rows);
        let info = rows.iter().filter(|r| r.info).count();
        assert_eq!(
            s.info, info,
            "Summarize 的 Info 计数不对: {} vs {info}",
            s.info
        );
        let got = summarize(&compare(&w, &fp, &a12_actual(&w)));
        assert_eq!(
            got.fail, 0,
            "全绿场景下 fail 应为 0（信息行不许计），实际 {got:?}"
        );
    }

    // 6. 汇总口径：total 与 rows ----------------------------------------

    #[test]
    fn summarize_rows_total_matches_len() {
        let w = a12_window();
        let fp = must_fp(&w);
        let rows = compare(&w, &fp, &a12_actual(&w));
        let s = summarize(&rows);

        assert_eq!(
            s.rows_total,
            rows.len(),
            "RowsTotal({}) != len(rows)({}) —— 同名不同义又回来了",
            s.rows_total,
            rows.len()
        );
        assert_eq!(
            s.hard_total,
            hard_total(),
            "HardTotal({}) 与 HardTotal()({}) 不一致",
            s.hard_total,
            hard_total()
        );
        assert!(
            s.hard_total < s.rows_total,
            "硬指标数({})居然 >= 总行数({})，口径明显错了",
            s.hard_total,
            s.rows_total
        );
        assert_eq!(s.fail, 0, "全绿场景 fail 应为 0，实际 {}", s.fail);
        assert_eq!(
            s.fail,
            count_fail(&rows),
            "Summarize.Fail({}) 与 CountFail({}) 不一致",
            s.fail,
            count_fail(&rows)
        );

        // 反例：塞一个真矛盾 → fail 必须 +1，且只 +1。
        let mut act = a12_actual(&w);
        // 只动 navigator.language，不动 languages。
        act.values
            .insert("language".to_string(), Value::String("en-US".to_string()));
        let rows2 = compare(&w, &fp, &act);
        let s2 = summarize(&rows2);
        let bad: Vec<&str> = rows2
            .iter()
            .filter(|r| !r.pass && !r.info)
            .map(|r| r.field.as_str())
            .collect();
        assert_eq!(
            s2.fail, 1,
            "一条真矛盾应只让 fail +1，实际 {}: {bad:?}",
            s2.fail
        );
        assert_eq!(
            s2.rows_total, s.rows_total,
            "行数不该因值变化而变: {} vs {}",
            s2.rows_total, s.rows_total
        );
    }

    #[test]
    fn hard_fields_new_entries_present() {
        for f in ["userAgentData.brands", "Intl locale ↔ timezone"] {
            assert!(
                HARD_FIELDS.contains(&f),
                "{f} 必须进 HardFields（否则 verify 看不见这层矛盾）"
            );
        }
        let w = a12_window();
        let fp = must_fp(&w);
        let rows = compare(&w, &fp, &a12_actual(&w));
        for f in HARD_FIELDS {
            if matches!(
                *f,
                "navigator.platform"
                    | "navigator.userAgent"
                    | "hardwareConcurrency"
                    | "deviceMemory"
                    | "languages"
                    | "timezone"
                    | "userAgentData.platformVersion"
            ) {
                continue;
            }
            let _ = row_of(&rows, f); // 缺行会 panic
        }
        // 硬指标总数：7 基础 + 2 派生 + brands + locale↔tz + fix-shape 两条 + fix-check 一条 = 14
        assert_eq!(
            hard_total(),
            14,
            "硬指标总数应为 14（7 基础 + 2 派生 + brands + locale↔tz + 名字-形状 + 空页 FontFaceSet + check↔可渲染零矛盾），实际 {}（HardFields={}）",
            hard_total(),
            HARD_FIELDS.len()
        );
    }

    /// 行的**全集契约**：字段名 / 顺序 / 软硬分类（Go `verify.go` 的 `Compare` + `fontsRows`
    /// + `infoRow` 逐行照抄）。
    ///
    /// 期望列表来自 Go 侧的行发射顺序，不是从 Rust 现状反推 —— 两边一旦漂移（少一行、
    /// 多一行、某行从软变硬），这条立刻红。
    #[test]
    fn rows_field_contract_matches_go() {
        let w = a12_window();
        let fp = must_fp(&w);
        let rows = compare(&w, &fp, &a12_actual(&w));

        let want_fields = [
            "navigator.platform",
            "navigator.userAgent",
            "hardwareConcurrency",
            "deviceMemory",
            "languages",
            "timezone",
            "userAgentData.platform",
            "userAgentData.platformVersion",
            "Intl locale",
            "Intl locale ↔ timezone",
            "userAgentData.brands",
            "tzOffset(min)",
            "时区自洽(offset vs Date.toString)",
            "tzOffset(2026-01)",
            "tzOffset(2026-07)",
            "screen.width",
            "screen.height",
            "screen.availHeight",
            "devicePixelRatio",
            "navigator.maxTouchPoints",
            "navigator.webdriver",
            "navigator.vendor",
            "WebGL vendor",
            "WebGL renderer",
            "fonts.check↔可渲染(Segoe UI)",
            "fonts.check↔可渲染(Calibri)",
            "fonts.check↔可渲染(Verdana)",
            "fonts.check↔可渲染(Menlo)",
            "fonts.check↔可渲染(PingFang SC)",
            "fonts.check↔可渲染零矛盾(全候选)",
            "字体度量签名互异(四元)",
            "字体整数宽互异(信息)",
            "字体名字-形状零矛盾",
            "空白页 FontFaceSet 为空",
            "FontFaceSet.add/delete 后 size 跟随",
            "fonts.check(NoSuchFontXYZ)",
            "measureText 无假偏移",
            "WebGL MAX_TEXTURE_SIZE",
            "WebGL MAX_VIEWPORT_DIMS",
            "WebGL MAX_VERTEX_UNIFORMS",
            "canvas hash",
            "canvas 矩形连读一致(fillRect)",
            "canvas 文字连读一致(fillText)",
            "canvas 两条绘制路径可读",
            "measureText.width",
            "getBoundingClientRect().top",
        ];
        let got_fields: Vec<&str> = rows.iter().map(|r| r.field.as_str()).collect();
        assert_eq!(
            got_fields, want_fields,
            "行集合/顺序与 Go Compare 不一致（缺行、多行或顺序漂移）"
        );

        // 顺序按 Go `Compare` 的**发射顺序**（不是 HardFields 的声明顺序）：
        // 零矛盾(全候选) 在 fontsRows 里先于 四元，四元先于 空白页。
        let want_hard = [
            "navigator.platform",
            "navigator.userAgent",
            "hardwareConcurrency",
            "deviceMemory",
            "languages",
            "timezone",
            "userAgentData.platformVersion",
            "Intl locale ↔ timezone",
            "userAgentData.brands",
            "tzOffset(min)",
            "时区自洽(offset vs Date.toString)",
            "fonts.check↔可渲染零矛盾(全候选)",
            "字体度量签名互异(四元)",
            "空白页 FontFaceSet 为空",
        ];
        let got_hard: Vec<&str> = rows
            .iter()
            .filter(|r| r.hard)
            .map(|r| r.field.as_str())
            .collect();
        assert_eq!(got_hard, want_hard, "硬指标行的集合/顺序与 Go 不一致");

        let want_info = [
            "fonts.check↔可渲染(Menlo)",
            "fonts.check↔可渲染(PingFang SC)",
            "字体整数宽互异(信息)",
            "fonts.check(NoSuchFontXYZ)",
            "WebGL MAX_TEXTURE_SIZE",
            "WebGL MAX_VIEWPORT_DIMS",
            "WebGL MAX_VERTEX_UNIFORMS",
        ];
        let got_info: Vec<&str> = rows
            .iter()
            .filter(|r| r.info)
            .map(|r| r.field.as_str())
            .collect();
        assert_eq!(got_info, want_info, "信息行的集合/顺序与 Go 不一致");

        // 软行 = 既不硬也不信息；它们仍进 fail 计数（CountFail 的口径）。
        let soft: Vec<&str> = rows
            .iter()
            .filter(|r| !r.hard && !r.info)
            .map(|r| r.field.as_str())
            .collect();
        assert_eq!(
            soft.len(),
            want_fields.len() - want_hard.len() - want_info.len(),
            "软行条数与「总行数 - 硬 - 信息」不符"
        );

        let s = summarize(&rows);
        assert_eq!(s.rows_total, want_fields.len());
        assert_eq!(s.hard_total, want_hard.len());
        assert_eq!(s.hard_pass, want_hard.len(), "全绿夹具下硬指标应全通过");
        assert_eq!(s.info, want_info.len());
        assert_eq!(s.fail, 0);
        assert_eq!(count_hard(&rows), (want_hard.len(), want_hard.len()));
    }
}
