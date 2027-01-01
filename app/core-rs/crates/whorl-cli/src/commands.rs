//! 已就绪子命令的移植：输出、错误和判定均对齐 Go `cmd/whorl`。

use std::fmt::Write as _;
use std::io::Write as _;

use anyhow::{Result, anyhow};
use whorl_fpgen::Fingerprint;
use whorl_kernel::Opts;
use whorl_model::Window;

use crate::app::{
    boot, boot_with_home, first_n, go_float_g, go_string_slice, port_range_for, proxy_of,
    resolve_window, screen_of, short_sha, trunc_display,
};
use crate::cli::{
    ApikeyArgs, CheckArgs, CreateArgs, ExplainArgs, FingerprintArgs, FpcanvasArgs,
    KernelBrandPatchArgs, KernelCommand, KernelInstallArgs, ListArgs, OpenArgs, VerifyArgs,
};
use crate::verify;

const VERIFY_DEBUG_MODE_NOTICE: &str =
    "调试形态 verify：本次以 --debug-cdp 起临时内核读回，不代表生产零 CDP 窗口的原生状态";

fn annotate_verify_debug_mode(mut payload: serde_json::Value) -> serde_json::Value {
    if let Some(obj) = payload.as_object_mut() {
        obj.insert(
            "verifyMode".to_string(),
            serde_json::Value::String("debug-cdp".to_string()),
        );
        obj.insert(
            "verifyModeNotice".to_string(),
            serde_json::Value::String(VERIFY_DEBUG_MODE_NOTICE.to_string()),
        );
    }
    payload
}

/// `apikey`：输出当前 key / 重置 / JSON。`--home` 等价于 WHORL_HOME。
pub fn cmd_apikey(args: &ApikeyArgs) -> Result<()> {
    let a = boot_with_home(Some(args.home.as_str()))?;
    let key = if args.reset {
        a.st.reset_api_key()?
    } else {
        a.st.ensure_api_key()?
    };
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({"value": key}))?
        );
    } else {
        println!("{key}");
    }
    Ok(())
}

/// `list` 的人类可读表格/JSON；与 Go 一致，运行态以 runtime.json 活 PID 为准。
pub fn cmd_list(args: &ListArgs) -> Result<()> {
    let a = boot()?;
    let list = a.st.list_windows();
    if args.json {
        let payload = serde_json::json!({"items": list, "total": list.len()});
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }
    if list.is_empty() {
        println!("（没有任何环境，用 `whorl create --name 测试 --os windows --count 3` 创建）");
        return Ok(());
    }
    println!(
        "{:<3} {:<24} {:<10} {:<8} {:<6} {:<8} {:<22} {:<9} 状态",
        "#", "ID", "名称", "系统", "核数", "内存", "时区", "语言"
    );
    println!("{:-<120}", "");
    for w in &list {
        let running = whorl_launcher::record_of(&a.home, &w.id)
            .filter(|rec| whorl_launcher::runtime::pid_alive(rec.pid));
        let status = match running {
            Some(rec) => format!("{}:{}", whorl_model::status::RUNNING, rec.port),
            None => whorl_model::status::IDLE.to_string(),
        };
        let exp = whorl_fpgen::expected_for(w);
        println!(
            "{:<3} {:<24} {:<10} {:<8} {:<6} {:<8} {:<22} {:<9} {}",
            w.seq,
            w.id,
            trunc_display(&w.name, 10),
            w.os_type,
            exp.cpu_cores,
            format!("{}G", exp.device_memory),
            exp.timezone,
            exp.locale,
            status
        );
    }
    println!("\n共 {} 个环境", list.len());
    Ok(())
}

/// `create`：批量生成并落盘。`--lang` / `--timezone` 先立 manual 再走 consistency.Align。
pub fn cmd_create(args: &CreateArgs) -> Result<()> {
    if !matches!(args.os_type.as_str(), "windows" | "macos" | "linux") {
        return Err(anyhow!("--os 必须是 windows|macos|linux"));
    }
    if !(1..=200).contains(&args.count) {
        return Err(anyhow!("--count 必须在 1..200"));
    }
    if !matches!(args.core_type.as_str(), "chrome" | "miniblink") {
        return Err(anyhow!("--core-type 必须是 chrome|miniblink"));
    }
    let preset = if args.preset.trim().is_empty() {
        None
    } else {
        Some(
            whorl_consistency::HighRiskPreset::parse(&args.preset).ok_or_else(|| {
                anyhow!(
                    "未知 --preset: {}（当前支持: {}）",
                    args.preset.trim(),
                    whorl_consistency::HIGH_RISK_WINDOWS_PRESET
                )
            })?,
        )
    };
    let hardware = args
        .persona
        .as_deref()
        .map(|path| {
            crate::persona::load_hardware(
                path,
                &args.os_type,
                args.cpu,
                args.memory,
                &args.screen_preset,
            )
        })
        .transpose()?;
    let a = boot()?;
    let count = usize::try_from(args.count).map_err(|_| anyhow!("--count 必须在 1..200"))?;
    let mut created: Vec<Window> = Vec::with_capacity(count);
    let mut aligns: Vec<whorl_consistency::AlignResult> = Vec::with_capacity(count);
    let base = whorl_model::now_millis();
    for i in 0..count {
        let mut w = whorl_model::defaults::default_window_fingerprint(&args.os_type);
        w.name = if count > 1 {
            format!("{} {}", args.name, i + 1)
        } else {
            args.name.clone()
        };
        w.remark = args.remark.clone();
        w.proxy_id = args.proxy.clone();
        w.core_type = args.core_type.clone();
        if w.core_type == whorl_model::core_type::MINIBLINK {
            w.core_version = whorl_miniblink::MINIBLINK_VERSION.to_string();
        }
        let mut s = args.seed;
        if s == 0 {
            s = base + i64::try_from(i).unwrap_or(i64::MAX).saturating_mul(7919);
        } else if count > 1 {
            s += i64::try_from(i).unwrap_or(i64::MAX);
        }
        let fp = whorl_fpgen::generate(&args.os_type, s);
        whorl_fpgen::apply(&mut w, &fp);
        if let Some(p) = preset {
            p.apply(&mut w);
        }
        if args.seed == 0 {
            let (nw, nh) = whorl_fpgen::natural_window_dims(
                s,
                fp.screen_width,
                fp.screen_height,
                fp.avail_height,
            );
            w.window_width = nw;
            w.window_height = nh;
        }
        if !args.locale.is_empty() {
            w.language_view = args.locale.clone();
            w.language_manual = true;
        }
        if !args.timezone.is_empty() {
            w.timezone = args.timezone.clone();
            w.timezone_manual = true;
        }
        if !args.screen_preset.is_empty() {
            w.screen_preset = Some(args.screen_preset.clone());
        }
        if !args.web_rtc.is_empty() {
            w.web_rtc = args.web_rtc.clone();
        }
        if let Some(h) = args.headless {
            w.headless = Some(h);
        }
        if args.cpu > 0 {
            w.device_cpu = args.cpu;
        }
        if args.memory > 0 {
            w.device_memory = args.memory;
        }
        if let Some(hardware) = &hardware {
            w.device_cpu = hardware.cpu;
            w.device_memory = hardware.memory_gib;
        }
        if let Some(n) = args.noise {
            w.fingerprint_noise = n;
        }
        if args.host_gpu {
            w.host_gpu = true;
        }
        if args.geolocation.is_some() {
            w.geolocation_override = args.geolocation;
        }
        if !args.allowed_local_fonts.is_empty() {
            w.allowed_local_fonts.clone_from(&args.allowed_local_fonts);
        }
        if args.hide_media_devices {
            w.hide_media_devices = true;
        }
        if !w.allowed_local_fonts.is_empty() || w.hide_media_devices {
            w.fingerprint_noise = false;
        }
        let proxy = proxy_of(&a.st, &w);
        let align = whorl_consistency::align(&mut w, proxy.as_ref());
        w.normalize_defaults();
        if let Err(e) = w.validate() {
            return Err(anyhow!("第 {} 个环境校验失败: {e}", i + 1));
        }
        let saved = a.st.add_window(w)?;
        created.push(saved);
        aligns.push(align);
    }
    if args.json {
        println!("{}", serde_json::to_string_pretty(&created)?);
        return Ok(());
    }
    println!("已创建 {} 个环境：\n", created.len());
    for (i, w) in created.iter().enumerate() {
        let exp = whorl_fpgen::expected_for(w);
        println!("  #{}  {}", w.seq, w.id);
        println!(
            "      名称={} 系统={} 平台={} 核数={} 内存={}G 屏幕={} 时区={} 语言={}",
            w.name,
            w.os_type,
            exp.platform,
            exp.cpu_cores,
            exp.device_memory,
            screen_of(w),
            exp.timezone,
            exp.locale
        );
        println!(
            "      种子={} GPU={}",
            w.seed,
            trunc_display(&exp.gpu_renderer, 60)
        );
        if let Some(al) = aligns.get(i) {
            if al.applied {
                println!(
                    "      时区对齐: 按代理出口改为 {}（原 {}）",
                    al.new_timezone, al.old_timezone
                );
            } else if al.timezone_mismatch {
                println!(
                    "      ⚠ 时区不一致: 窗口 {} ≠ 出口 {}（按用户显式值保留，未覆盖）",
                    w.timezone, al.proxy_timezone
                );
            } else if al.proxy_timezone.is_empty() {
                println!(
                    "      时区对齐: 代理未检测，保持 {}（检测后会自动对齐）",
                    w.timezone
                );
            }
        }
    }
    println!("\n数据目录: {}", a.home);
    Ok(())
}

/// Go `printFingerprint` 的纯输出函数：所有期望值走 ExpectedFor，fp 仅供派生明细。
///
/// # Errors
/// 写入 out 失败时返回。
pub fn print_fingerprint(
    out: &mut dyn std::io::Write,
    w: &Window,
    fp: &Fingerprint,
) -> std::io::Result<()> {
    let exp = whorl_fpgen::expected_for(w);
    let mut text = String::new();
    let _ = writeln!(text, "种子          {}", fp.seed);
    let _ = writeln!(
        text,
        "OS / 平台     {} / {}（UA-CH: {} {}）",
        fp.os_type, exp.platform, exp.ua_platform, fp.platform_version
    );
    let _ = writeln!(text, "UA            {}", exp.user_agent);
    let _ = writeln!(text, "品牌          {} {}", fp.brand, fp.brand_version);
    let _ = writeln!(
        text,
        "CPU / 内存    {} 核 / {} GB（deviceMemory={}）",
        exp.cpu_cores, fp.memory_gb, exp.device_memory
    );
    let _ = writeln!(
        text,
        "屏幕          {}x{} @{}（可用区 {}x{}，色深 {}）",
        exp.screen_width,
        exp.screen_height,
        go_float_g(exp.device_pixel_ratio),
        exp.avail_width,
        exp.avail_height,
        fp.color_depth
    );
    let _ = writeln!(text, "触控点        {}", exp.max_touch_points);
    let _ = writeln!(
        text,
        "时区 / 语言   {} / {}（{}，offset={}）",
        exp.timezone,
        exp.locale,
        go_string_slice(&exp.languages),
        exp.tz_offset
    );
    if exp.timezone != fp.timezone || exp.locale != fp.locale {
        let _ = writeln!(
            text,
            "              ↳ 期望值来自窗口显式字段；seed 派生值为 {} / {}（未生效，仅作对照）",
            fp.timezone, fp.locale
        );
    }
    let _ = writeln!(text, "GPU vendor    {}", exp.gpu_vendor);
    let _ = writeln!(text, "GPU renderer  {}", exp.gpu_renderer);
    let _ = writeln!(text, "WebGL 镜像    {}", fp.gpu.mirror);
    let _ = writeln!(
        text,
        "注入种子      canvas={} audio={} rects={} cookie={}",
        fp.canvas_seed, fp.audio_seed, fp.rects_seed, fp.cookie_seed
    );
    let _ = writeln!(
        text,
        "字体 {} 个     {}…",
        fp.fonts.len(),
        first_n(&fp.fonts, 5).join(", ")
    );
    let _ = writeln!(
        text,
        "语音 {} 个     {}…",
        fp.speech_voices.len(),
        first_n(&fp.speech_voices, 3).join(", ")
    );
    let _ = writeln!(
        text,
        "光照/能力     {}…",
        first_n(&fp.lighting, 3).join(", ")
    );
    let _ = writeln!(
        text,
        "窗口          {}x{} @ ({},{}) {}",
        w.window_width, w.window_height, w.window_x, w.window_y, w.screen_location
    );
    let _ = writeln!(text, "WebRTC        {}", w.web_rtc);
    let problems = whorl_fpgen::validate(fp);
    if !problems.is_empty() {
        let _ = writeln!(
            text,
            "\n⚠ 该窗口的 seed 派生指纹有 {} 处内部矛盾（不影响期望值，但 regenerate 后会落到窗口上）：",
            problems.len()
        );
        for p in problems {
            let _ = writeln!(text, "  - {p}");
        }
    }
    out.write_all(text.as_bytes())
}

fn print_network_route(
    out: &mut dyn std::io::Write,
    st: &whorl_model::NetworkState,
    res: &whorl_net::Resolution,
    err: Option<&str>,
    core: &[String],
) -> std::io::Result<()> {
    let mut text = String::new();
    let _ = writeln!(text, "\n=== 网络链路 ===");
    let _ = writeln!(text, "  mode          {}（store 值 {}）", res.mode, st.mode);
    if res.proxy_server.is_empty() {
        let _ = writeln!(text, "  proxyServer   （不设）");
    } else {
        let _ = writeln!(text, "  proxyServer   {}", res.proxy_server);
    }
    let _ = writeln!(text, "  source        {}", res.source);
    if res.no_proxy {
        let _ = writeln!(text, "  noProxy       true（内核会收到 --no-proxy-server）");
    } else {
        let _ = writeln!(text, "  noProxy       false");
    }
    if !res.relay_host.is_empty() {
        let _ = writeln!(
            text,
            "  relay         {}（{}，id={}）",
            res.relay_host, res.relay_protocol, st.relay.id
        );
    }
    if res.target.is_empty() {
        let _ = writeln!(text, "  target        （无：链路末端直连）");
    } else {
        let _ = writeln!(text, "  target        {}", res.target);
    }
    if !res.env_key.is_empty() {
        let _ = writeln!(text, "  envKey        {}", res.env_key);
    }
    for warn in &res.warnings {
        let _ = writeln!(text, "  ⚠ {warn}");
    }
    if let Some(e) = err {
        let _ = writeln!(text, "  ⚠ 解析错误: {e}");
    }
    let names = [
        "--proxy-server",
        "--no-proxy-server",
        "--dns-over-https-mode",
        "--test-type",
        "--host-resolver-rules",
        "--disable-non-proxied-udp",
    ];
    let got: Vec<&String> = core
        .iter()
        .filter(|s| {
            let head = match s.find('=') {
                Some(i) if i > 0 => &s[..i],
                _ => s.as_str(),
            };
            names.contains(&head)
        })
        .collect();
    if got.is_empty() {
        let _ = writeln!(text, "  ArgsCore 代理参数  （无）");
    } else {
        let _ = writeln!(text, "  ArgsCore 代理参数");
        for s in got {
            let _ = writeln!(text, "    {s}");
        }
    }
    out.write_all(text.as_bytes())
}

fn network_json(res: &whorl_net::Resolution, err: Option<&str>) -> serde_json::Value {
    let mut raw = res.effective();
    if let Some(e) = err {
        raw.insert(
            "error".to_string(),
            serde_json::Value::String(e.to_string()),
        );
    }
    // whorl-net 的 map 按语义顺序插入；Go map 编码按 key 排序，这里归一成字典序。
    let mut m = serde_json::Map::new();
    let mut keys: Vec<String> = raw.keys().cloned().collect();
    keys.sort();
    for k in keys {
        if let Some(v) = raw.remove(&k) {
            m.insert(k, v);
        }
    }
    serde_json::Value::Object(m)
}

/// `fingerprint`：真实调用 fpgen / kernel / netroute，打印 JSON 或分节文本。
pub async fn cmd_fingerprint(args: &FingerprintArgs) -> Result<()> {
    let a = boot()?;
    let w = resolve_window(&a.st, args.query.first().map(String::as_str).unwrap_or(""))?;
    let fp = whorl_fpgen::from_window(&w);
    let px = proxy_of(&a.st, &w);
    let st = a.st.network_state();
    let reg = whorl_net::default_registry();
    let (res, net_err) = match reg.ensure(st.clone(), px.as_ref(), None).await {
        Ok(r) => (r, None),
        Err((r, e)) => (r, Some(e.to_string())),
    };
    let route = res.kernel_route();
    let (start_port, _) = port_range_for(a.st.settings().start_port);
    let mut opts = Opts {
        user_data_dir: whorl_launcher::launchargs::profile_dir(
            std::path::Path::new(&a.home),
            &w.id,
        ),
        port: start_port,
        headless: true,
        route: Some(route),
        ..Opts::default()
    };
    let flavor = if a.kernel.is_empty() {
        whorl_kernel::KernelFlavor::default()
    } else {
        whorl_kernel::detect_flavor_from_path(std::path::Path::new(&a.kernel))
    };
    let flavor = if w.core_type == whorl_model::core_type::MINIBLINK {
        whorl_kernel::KernelFlavor::MiniBlink
    } else {
        flavor
    };
    opts.flavor = flavor;
    opts.fingerprint_noise = whorl_launcher::resolve_fingerprint_noise(w.fingerprint_noise);
    opts.swiftshader = whorl_launcher::resolve_swiftshader(args.swiftshader);
    opts.host_cpu_cores = whorl_proc::host_cpu_cores();
    opts.host_memory_bytes = whorl_proc::host_memory_bytes();
    let core = if flavor == whorl_kernel::KernelFlavor::MiniBlink {
        // MiniBlink 无 Chromium 命令行：列出宿主实际被拉起的 argv。
        vec![
            "__miniblink-host".to_string(),
            "--config".to_string(),
            std::path::Path::new(&a.home)
                .join(whorl_launcher::DIR_PROFILES)
                .join(&w.id)
                .join("miniblink-host.json")
                .to_string_lossy()
                .into_owned(),
        ]
    } else {
        whorl_kernel::args(&w, px.as_ref(), &opts)
    };
    let mut no_route_opts = opts.clone();
    no_route_opts.route = None;
    let core_no_proxy = if flavor == whorl_kernel::KernelFlavor::MiniBlink {
        core.clone()
    } else {
        whorl_kernel::args(&w, None, &no_route_opts)
    };
    let env = whorl_kernel::env(&w, &opts);
    let native_persona = if flavor == whorl_kernel::KernelFlavor::AliasModeChromium
        && !a.kernel.is_empty()
        && std::path::Path::new(&a.kernel).is_file()
    {
        let fp_args: Vec<String> = core
            .iter()
            .filter(|x| x.starts_with("--fingerprint"))
            .cloned()
            .collect();
        whorl_kernel::query_native_persona(std::path::Path::new(&a.kernel), &fp_args).ok()
    } else {
        None
    };
    let ignored_fields = if flavor == whorl_kernel::KernelFlavor::AliasModeChromium {
        whorl_kernel::ignored_window_fields_for_aliasmode(&w)
    } else {
        Vec::new()
    };
    let effective_persona = if flavor == whorl_kernel::KernelFlavor::AliasModeChromium {
        Some(whorl_kernel::resolve_effective_persona_with_opts(
            &w,
            Some(&opts),
            native_persona.as_ref(),
        ))
    } else {
        None
    };
    let drift_warnings = if flavor == whorl_kernel::KernelFlavor::AliasModeChromium {
        whorl_kernel::kernel_drift_warnings(&w, native_persona.as_ref())
    } else {
        Vec::new()
    };
    let result = if args.json {
        let mut payload = serde_json::Map::new();
        payload.insert("argsCore".to_string(), serde_json::to_value(&core)?);
        payload.insert(
            "ignoredFields".to_string(),
            serde_json::to_value(&ignored_fields)?,
        );
        if let Some(eff) = &effective_persona {
            payload.insert("effectivePersona".to_string(), serde_json::to_value(eff)?);
        }
        if !drift_warnings.is_empty() {
            payload.insert(
                "kernelDriftWarnings".to_string(),
                serde_json::to_value(&drift_warnings)?,
            );
        }
        if let Some(p) = &native_persona {
            payload.insert("nativePersona".to_string(), serde_json::to_value(p)?);
        }
        payload.insert(
            "argsNoProxy".to_string(),
            serde_json::to_value(&core_no_proxy)?,
        );
        payload.insert("env".to_string(), serde_json::to_value(&env)?);
        payload.insert(
            "expected".to_string(),
            serde_json::to_value(whorl_fpgen::expected_for(&w))?,
        );
        payload.insert("fingerprint".to_string(), serde_json::to_value(&fp)?);
        payload.insert(
            "network".to_string(),
            network_json(&res, net_err.as_deref()),
        );
        payload.insert("problems".to_string(), {
            let problems = whorl_fpgen::validate(&fp);
            if problems.is_empty() {
                // Go fpgen.Validate 无矛盾时返回 nil slice，encoding/json 编成 null。
                serde_json::Value::Null
            } else {
                serde_json::to_value(&problems)?
            }
        });
        payload.insert(
            "proxy".to_string(),
            serde_json::to_value(px.as_ref()).unwrap_or(serde_json::Value::Null),
        );
        payload.insert("window".to_string(), serde_json::to_value(&w)?);
        let payload = serde_json::Value::Object(payload);
        let text = serde_json::to_string_pretty(&payload)?;
        println!("{text}");
        Ok(())
    } else {
        let stdout = std::io::stdout();
        let mut out = stdout.lock();
        let mut text: Vec<u8> =
            format!("=== 环境 {}（#{} {}）===\n\n", w.id, w.seq, w.name).into_bytes();
        print_fingerprint(&mut text, &w, &fp)?;
        text.push(b'\n');
        // 后续各节继续写入同一内存缓冲，最后一次性输出。
        let _ = writeln!(text, "=== 启动参数（{} 条）===", core.len());
        for s in &core {
            let _ = writeln!(text, "  {s}");
        }
        let _ = write!(
            text,
            "\n=== ArgsCore（无代理，{} 条）===\n",
            core_no_proxy.len()
        );
        for s in &core_no_proxy {
            let _ = writeln!(text, "  {s}");
        }
        let _ = writeln!(text, "\n=== 参数说明（标注是否实测生效）===");
        for arg in whorl_kernel::explain_for(flavor, &core) {
            let mark = if arg.live {
                "✓ 生效"
            } else {
                "✗ 未标记生效"
            };
            // Go kernel.Arg.String() 的形态是 `name=value`（无 `--`），与 Display 不同。
            let label = if arg.value.is_empty() {
                arg.name.clone()
            } else {
                format!("{}={}", arg.name, arg.value)
            };
            let _ = writeln!(text, "  {:<42} {}  {}", label, mark, arg.note);
        }
        if let Some(p) = &native_persona {
            let _ = writeln!(text, "\n=== 原生 persona（--fingerprint-explain）===");
            if !p.chromium.is_empty() {
                let _ = writeln!(text, "  chromium      {}", p.chromium);
            }
            if !p.platform_persona.is_empty() {
                let _ = writeln!(
                    text,
                    "  平台          {}（宿主 {}）",
                    p.platform_persona, p.host_platform
                );
            }
            if p.seed != 0 {
                let _ = writeln!(text, "  seed          {}", p.seed);
            }
            if !p.webgl_hint().is_empty() {
                let _ = writeln!(text, "  GPU           {}", p.webgl_hint());
            }
            if p.cpu_cores > 0 || p.memory_gib > 0 {
                let _ = writeln!(
                    text,
                    "  CPU / 内存    {} 核 / {} GiB",
                    p.cpu_cores, p.memory_gib
                );
            }
            if p.screen_width > 0 {
                let _ = writeln!(
                    text,
                    "  屏幕          {}x{}",
                    p.screen_width, p.screen_height
                );
            }
            if !p.locale_application.is_empty() || !p.locale_timezone.is_empty() {
                let _ = writeln!(
                    text,
                    "  语言 / 时区   {} / {}",
                    p.locale_application, p.locale_timezone
                );
            }
            if !p.limitations.is_empty() {
                let _ = writeln!(text, "  限制          {}", p.limitations.join("；"));
            }
        }
        if !ignored_fields.is_empty() {
            let _ = writeln!(text, "\n内核忽略字段告警:");
            for item in &ignored_fields {
                let _ = writeln!(text, "  - {item}");
            }
        }
        let extra_drifts: Vec<&String> = drift_warnings
            .iter()
            .filter(|w| !ignored_fields.iter().any(|ig| ig == *w))
            .collect();
        if !extra_drifts.is_empty() {
            let _ = writeln!(text, "\n内核对齐漂移告警:");
            for item in extra_drifts {
                let _ = writeln!(text, "  - {item}");
            }
        }
        let _ = writeln!(text, "\n=== 环境变量 ===");
        for e in &env {
            let _ = writeln!(text, "  {e}");
        }
        out.write_all(&text)?;
        print_network_route(&mut out, &st, &res, net_err.as_deref(), &core)?;
        Ok(())
    };
    reg.close_all().await;
    result
}

/// `explain`：kernel.ExplainAll 按 Name 排序，`--live` 只留生效项。
pub fn cmd_explain(args: &ExplainArgs) -> Result<()> {
    let flavor = if args.flavor.trim().is_empty() {
        whorl_kernel::KernelFlavor::AliasModeChromium
    } else {
        let probe = std::path::Path::new(&args.flavor);
        if probe.exists() {
            whorl_kernel::detect_flavor_from_path(probe)
        } else {
            args.flavor
                .parse::<whorl_kernel::KernelFlavor>()
                .map_err(|e| anyhow!("{e}"))?
        }
    };
    let mut all = whorl_kernel::explain_all_for(flavor);
    all.sort_by(|a, b| a.name.cmp(&b.name));
    println!("{:<38} {:<12} 说明", "flag", "状态");
    println!("{:-<120}", "");
    let mut n = 0usize;
    for a in &all {
        if args.live && !a.live {
            continue;
        }
        let mark = if a.live {
            "✓ 生效"
        } else {
            "✗ 非本 flavor"
        };
        println!("{:<38} {:<12} {}", format!("--{}", a.name), mark, a.note);
        n += 1;
    }
    println!("\n共 {n} 条");
    Ok(())
}

/// Go `kernelVersion`：执行内核 `--version`，空输出视为失败。
pub fn kernel_version(path: &str) -> Result<String, String> {
    whorl_kernel::query_version(path)
}

/// `check`：内核 / 数据目录 / 依赖 / CDP。CDP 永远尝试本地 /json/version。
pub async fn cmd_check(_args: &CheckArgs) -> Result<()> {
    let a = boot()?;
    let mut fail = 0i64;
    let ok = |label: &str, detail: &str| println!("  [ OK ] {:<22} {}", label, detail);
    let bad = |label: &str, detail: &str, fail: &mut i64| {
        *fail += 1;
        println!("  [FAIL] {:<22} {}", label, detail);
    };
    let warn = |label: &str, detail: &str| println!("  [WARN] {:<22} {}", label, detail);
    println!("whorl {} 自检\n", crate::cli::VERSION);
    println!("内核:");
    let kp = std::path::Path::new(&a.kernel);
    if a.kernel.is_empty() {
        bad("kernel 路径", "未找到内核", &mut fail);
        eprintln!(
            "{}",
            whorl_launcher::kernelpath::kernel_search_help_with_home(&a.home)
        );
    } else if std::fs::metadata(kp).map(|m| !m.is_file()).unwrap_or(true) {
        bad(
            "kernel 路径",
            &format!("{} 不存在或不是文件", a.kernel),
            &mut fail,
        );
        eprintln!(
            "{}",
            whorl_launcher::kernelpath::kernel_search_help_with_home(&a.home)
        );
    } else if whorl_kernel::detect_flavor_from_path(kp) == whorl_kernel::KernelFlavor::MiniBlink {
        ok(
            "内核 flavor",
            "miniblink（Windows 嵌入式 DLL，由 whorl 宿主加载）",
        );
        ok("kernel 版本", whorl_miniblink::MINIBLINK_VERSION);
        ok("kernel 路径", &a.kernel);
        if let Ok(st) = std::fs::metadata(kp) {
            ok(
                "kernel 大小",
                &format!("{:.0} MB", st.len() as f64 / 1024.0 / 1024.0),
            );
        }
        let explicit = std::env::var("WHORL_MINIBLINK_DLL").unwrap_or_default();
        if let Some(dll) = whorl_miniblink::find_dll(&explicit, kp, std::path::Path::new(&a.home)) {
            ok("MiniBlink DLL", &dll.to_string_lossy());
        } else {
            warn(
                "MiniBlink DLL",
                "未找到 mb132_x64.dll（WHORL_MINIBLINK_DLL 或 <home>/kernel）",
            );
        }
    } else {
        match kernel_version(&a.kernel) {
            Ok(ver) => ok("kernel --version", &ver),
            Err(e) => bad("kernel --version", &e, &mut fail),
        }
        ok("kernel 路径", &a.kernel);
        if let Ok(st) = std::fs::metadata(kp) {
            ok(
                "kernel 大小",
                &format!("{:.0} MB", st.len() as f64 / 1024.0 / 1024.0),
            );
        }
    }
    println!("\n数据目录:");
    ok("home", &a.home);
    for sub in ["", whorl_launcher::DIR_PROFILES, whorl_launcher::DIR_LOGS] {
        let p = if sub.is_empty() {
            std::path::PathBuf::from(&a.home)
        } else {
            std::path::Path::new(&a.home).join(sub)
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            let mut b = std::fs::DirBuilder::new();
            b.recursive(true).mode(0o700);
            match b.create(&p) {
                Ok(()) => ok(
                    &format!("可写 {}", crate::app::or_dot(sub)),
                    &p.to_string_lossy(),
                ),
                Err(e) => bad(&format!("目录 {}", p.display()), &e.to_string(), &mut fail),
            }
        }
        #[cfg(not(unix))]
        {
            match std::fs::create_dir_all(&p) {
                Ok(()) => ok(
                    &format!("可写 {}", crate::app::or_dot(sub)),
                    &p.to_string_lossy(),
                ),
                Err(e) => bad(&format!("目录 {}", p.display()), &e.to_string(), &mut fail),
            }
        }
    }
    for f in [
        whorl_store::FILE_STORE,
        whorl_store::FILE_KEY,
        whorl_store::FILE_PREVIOUS,
    ] {
        let p = std::path::Path::new(&a.home).join(f);
        if let Ok(st) = std::fs::metadata(&p) {
            let t = st
                .modified()
                .map(|m| {
                    chrono::DateTime::<chrono::Local>::from(m)
                        .format("%H:%M:%S")
                        .to_string()
                })
                .unwrap_or_default();
            ok(f, &format!("{} bytes, mtime {}", st.len(), t));
        } else {
            warn(f, "尚未生成（首次写入后才会有）");
        }
    }
    let data = a.st.data();
    ok(
        "store 内容",
        &format!(
            "windows={} proxies={} groups={} seq={}",
            data.windows.len(),
            data.proxies.len(),
            data.groups.len(),
            data.seq
        ),
    );
    let sim = a.st.with_data(|d| {
        whorl_consistency::check_window_similarity(
            &d.windows,
            whorl_consistency::DEFAULT_SIMILARITY_THRESHOLD,
        )
    });
    if !sim.high_risk_pairs.is_empty() {
        let details: Vec<String> = sim
            .high_risk_pairs
            .iter()
            .take(5)
            .map(|p| {
                format!(
                    "{}↔{}(score={:.2}, same_seed={}, shared_axes=[{}])",
                    p.window_a,
                    p.window_b,
                    p.score,
                    p.same_seed,
                    p.shared_axes.join(",")
                )
            })
            .collect();
        let more = if sim.high_risk_pairs.len() > 5 {
            format!(" 等 {} 对", sim.high_risk_pairs.len())
        } else {
            String::new()
        };
        warn(
            "指纹相似度",
            &format!(
                "发现 {} 对高相似环境（阈值 {:.2}）: {}{}",
                sim.high_risk_pairs.len(),
                sim.threshold,
                details.join("; "),
                more
            ),
        );
    } else if sim.checked_pairs > 0 {
        ok(
            "指纹相似度",
            &format!(
                "已检 {} 对，无高风险对，最大相似度 {:.2}（阈值 {:.2}）",
                sim.checked_pairs, sim.max_similarity, sim.threshold
            ),
        );
    }
    println!("\n依赖:");
    match crate::app::look_path("node") {
        Some(p) => ok("node", &p.to_string_lossy()),
        None => warn("node", "未找到（JS 语法检查工具需要它）"),
    }
    #[cfg(windows)]
    ok(
        "有头模式",
        "可直接使用（Windows 原生窗口，无需 DISPLAY / xvfb-run）",
    );
    #[cfg(target_os = "linux")]
    {
        if let Some(p) = crate::app::look_path("xvfb-run") {
            ok("xvfb-run", &p.to_string_lossy());
        } else {
            warn("xvfb-run", "未找到（headful 验证需要它）");
        }
        if let Ok(d) = std::env::var("DISPLAY")
            && !d.is_empty()
        {
            ok("DISPLAY", &d);
        } else {
            ok("DISPLAY", "未设置 → 默认走 headless");
        }
    }
    #[cfg(target_os = "macos")]
    ok(
        "有头模式",
        "可直接使用（macOS 原生窗口，无需 DISPLAY / xvfb-run）",
    );
    let n = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(0);
    if n > 0 {
        ok("CPU", &format!("{n} 核"));
    }
    println!("\nCDP / 运行态:");
    let recs = whorl_launcher::runtime::list_runtime(&a.home);
    if recs.is_empty() {
        ok("runtime.json", "无运行中实例");
    } else {
        for r in &recs {
            let alive = if r.pid <= 0 {
                false
            } else {
                u32::try_from(r.pid).is_ok_and(whorl_proc::is_alive)
            };
            if !alive {
                warn(
                    "残留记录",
                    &format!(
                        "{} pid={} 已死（whorl close --all 可清理）",
                        r.window_id, r.pid
                    ),
                );
                continue;
            }
            let label = format!("{} CDP:{}", r.window_id, r.port);
            match version_at_port(r.port).await {
                Ok(vi) => ok(&label, &vi.browser),
                Err(e) => warn(&label, &e.to_string()),
            }
        }
    }
    println!("\n结果: {fail} 项失败");
    if fail > 0 {
        return Err(anyhow!("{fail} 项自检失败"));
    }
    Ok(())
}

/// Go `launcher.Version(ctx, port)`：GET /json/version，超时 3s，读最多 8192 byte。
pub async fn version_at_port(port: i64) -> Result<whorl_cdp::VersionInfo> {
    let port = u16::try_from(port).map_err(|_| anyhow!("端口不合法: {port}"))?;
    whorl_cdp::http_json_version(port)
        .await
        .map_err(|e| anyhow!(e.to_string()))
}

/// 固定测试表达式：不要改（跨环境对比靠它）。
const FPCANVAS_EXPR: &str = r#"(function(){
  var c=document.createElement('canvas');c.width=280;c.height=60;
  var x=c.getContext('2d');
  x.textBaseline='alphabetic';x.font='16px "Arial"';
  x.fillStyle='#123456';x.fillText('Whorl canvas test 0123456789', 4, 30);
  x.strokeStyle='rgba(20,90,200,0.8)';x.strokeText('stroke-sample', 8, 52);
  var d=x.getImageData(0,0,280,60).data;
  var h=0;for(var i=0;i<d.length;i+=4){h=(h*31+d[i]+d[i+1]*7+d[i+2]*13)|0}
  return h;
})()"#;

/// `fpcanvas`（Go `cmd/fpcanvas/main.go`）：在某个已运行环境的第一页上算文字 canvas 哈希。
///
/// 退出码对齐 Go：缺 `-port` → 2；任何一步失败 → 1（stderr 文案逐字）；成功 → 0。
pub async fn cmd_fpcanvas(args: &FpcanvasArgs) -> Result<i32> {
    let port = args.port;
    if port <= 0 {
        eprintln!("需要 -port");
        return Ok(2);
    }
    // Go：`context.WithTimeout(context.Background(), 40*time.Second)` 罩住整条链路。
    let work = async {
        let vi = version_at_port(port)
            .await
            .map_err(|e| format!("读 CDP 版本失败: {e}"))?;
        let c = whorl_cdp::Client::connect(&vi.web_socket_debugger_url)
            .await
            .map_err(|e| format!("连 CDP 失败: {e}"))?;
        let page = c
            .first_page()
            .await
            .map_err(|e| format!("取页面失败: {e}"))?;
        let sid = c
            .attach(&page.target_id)
            .await
            .map_err(|e| format!("attach 失败: {e}"))?;
        let raw = c
            .eval(&sid, FPCANVAS_EXPR)
            .await
            .map_err(|e| format!("eval 失败: {e}"))?;
        c.close();
        // Go：`var n int64; _ = json.Unmarshal(raw, &n)` —— 解不出就留 0。
        Ok::<i64, String>(raw.as_i64().unwrap_or(0))
    };
    match tokio::time::timeout(std::time::Duration::from_secs(40), work).await {
        Ok(Ok(n)) => {
            println!("port={port} textCanvasHash={n}");
            Ok(0)
        }
        Ok(Err(msg)) => {
            eprintln!("{msg}");
            Ok(1)
        }
        Err(_) => {
            eprintln!("fpcanvas 超时（40 秒）");
            Ok(1)
        }
    }
}

/// `kernel path|list|install`。
pub async fn cmd_kernel(command: &KernelCommand) -> Result<()> {
    match command {
        KernelCommand::Path(_) => {
            let p = whorl_launcher::kernelpath::resolve_kernel();
            if p.as_os_str().is_empty() {
                eprint!("{}", whorl_launcher::kernelpath::kernel_search_help());
                std::process::exit(1);
            }
            println!("{}", p.to_string_lossy());
            Ok(())
        }
        KernelCommand::List(_) => {
            let entries = whorl_kernel::entries();
            println!("{:<16} {:<10} {:<46} 校验", "版本", "大小", "目录名");
            for e in &entries {
                println!(
                    "{:<16} {:<10} {:<46} {}",
                    e.version,
                    format!("{:.1} MB", e.size_bytes as f64 / 1024.0 / 1024.0),
                    e.dir_name,
                    short_sha(&e.sha256)
                );
            }
            if let Some(first) = entries.first() {
                println!("\n安装：whorl kernel install {}", first.version);
            }
            Ok(())
        }
        KernelCommand::Install(args) => cmd_kernel_install(args).await,
        KernelCommand::BrandPatch(args) => cmd_kernel_brand_patch(args).await,
    }
}

fn resolve_kernel_dir(dir_arg: &str) -> Result<std::path::PathBuf> {
    let raw = if dir_arg.trim().is_empty() {
        whorl_launcher::kernelpath::resolve_kernel()
    } else {
        std::path::PathBuf::from(dir_arg.trim())
    };
    if !raw.exists() {
        return Err(anyhow!("内核路径不存在: {}", raw.display()));
    }
    if raw.is_file() {
        return raw
            .parent()
            .map(std::path::Path::to_path_buf)
            .ok_or_else(|| anyhow!("无法解析内核父目录: {}", raw.display()));
    }
    // 目录下没有 locales 时检查是否为 <home>/kernel 根目录，取最新版本子目录。
    if !raw.join("locales").is_dir() {
        let mut candidates: Vec<std::path::PathBuf> = std::fs::read_dir(&raw)?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir() && p.join("locales").is_dir())
            .collect();
        candidates.sort();
        if let Some(pick) = candidates.pop() {
            return Ok(pick);
        }
    }
    Ok(raw)
}

async fn cmd_kernel_brand_patch(args: &KernelBrandPatchArgs) -> Result<()> {
    let dir = resolve_kernel_dir(&args.dir)?;
    if args.restore {
        let rep = tokio::task::spawn_blocking(move || whorl_kernel::restore_brand_patch(&dir))
            .await
            .map_err(|e| anyhow!("还原任务异常: {e}"))??;
        println!(
            "已还原 {} 个 pak 文件（从备份恢复官方原版）",
            rep.patched_files.len()
        );
        return Ok(());
    }

    let mut cfg = whorl_kernel::BrandPatchConfig::from_env().unwrap_or_default();
    if !args.name.trim().is_empty() {
        cfg.brand_name = args.name.trim().to_string();
    }
    if !args.from_name.trim().is_empty() {
        cfg.from_name = args.from_name.trim().to_string();
    }
    if !args.logo_24.trim().is_empty() {
        let bytes = std::fs::read(args.logo_24.trim())?;
        cfg.logo_24 = Some(bytes);
    }
    if !args.logo_64.trim().is_empty() {
        let bytes = std::fs::read(args.logo_64.trim())?;
        cfg.logo_64 = Some(bytes);
    }
    cfg.validate()?;
    let brand = cfg.brand_name.clone();
    let rep = tokio::task::spawn_blocking(move || whorl_kernel::apply_brand_patch(&dir, &cfg))
        .await
        .map_err(|e| anyhow!("补丁任务异常: {e}"))??;
    if rep.skipped {
        println!("品牌「{brand}」补丁已生效，无需重复修改");
    } else {
        println!(
            "品牌补丁完成：{}（修改 {} 个 pak，替换 {} 处文本；原文件备份为 *.whorl-bak）",
            brand,
            rep.patched_files.len(),
            rep.strings_replaced
        );
    }
    println!("请重启浏览器窗口以加载新资源；还原执行: whorl kernel brand-patch --restore");
    Ok(())
}

async fn cmd_kernel_install(args: &KernelInstallArgs) -> Result<()> {
    let ver = match args.version.first() {
        Some(v) if !v.is_empty() => v.clone(),
        _ => {
            let entries = whorl_kernel::entries();
            let Some(first) = entries.first() else {
                return Err(anyhow!("内置清单为空，无法确定要装的版本"));
            };
            first.version.clone()
        }
    };
    let root = if args.root.is_empty() {
        std::path::Path::new(&whorl_launcher::kernelpath::default_home())
            .join("kernel")
            .to_string_lossy()
            .into_owned()
    } else {
        args.root.clone()
    };
    println!("安装内核 {ver} → {root}");
    let start_time = std::time::Instant::now();
    // Go：signal.NotifyContext(os.Interrupt, SIGTERM)；Ctrl-C 时置 Cancel，安装流程在每个阶段前检查并清理半截目录。
    let cancel = std::sync::Arc::new(whorl_kernel::Cancel::new());
    let cancel_sig = cancel.clone();
    let _sig_task = tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            cancel_sig.cancel();
        }
    });
    let on_stage: whorl_kernel::StageFn = std::sync::Arc::new(|stage: &str| {
        let names = [
            ("downloading", "下载中"),
            ("verifying", "校验 sha256"),
            ("extracting", "解压中"),
            ("finalizing", "落盘"),
        ];
        match names.iter().find(|(k, _)| *k == stage) {
            Some((_, label)) => println!("  [{label}] {stage}"),
            None => println!("  [{stage}]"),
        }
    });
    let last_pct = std::sync::atomic::AtomicI64::new(0);
    let on_progress: whorl_kernel::ProgressFn =
        std::sync::Arc::new(move |done: i64, total: i64| {
            if total <= 0 {
                return;
            }
            let pct = done * 100 / total;
            let last = last_pct.load(std::sync::atomic::Ordering::Relaxed);
            if pct >= last + 10 || done == total {
                last_pct.store(pct, std::sync::atomic::Ordering::Relaxed);
                println!(
                    "    {pct:3}%  {:.1} MB / {:.1} MB",
                    done as f64 / 1024.0 / 1024.0,
                    total as f64 / 1024.0 / 1024.0
                );
            }
        });
    let mut opts = whorl_kernel::InstallOptions::new(ver.clone(), root.clone());
    opts.force = args.force;
    opts.on_stage = Some(on_stage);
    opts.on_progress = Some(on_progress);
    opts.cancel = Some(cancel);
    let opts_for_task = opts;
    // install 是阻塞的（reqwest::blocking + 同步解压），放到 blocking 线程里，避免堵住 tokio 运行时（Ctrl-C 任务要能跑）。
    let res = tokio::task::spawn_blocking(move || whorl_kernel::install(&opts_for_task))
        .await
        .map_err(|e| anyhow!("安装任务异常退出: {e}"))?;
    let res = match res {
        Ok(r) => r,
        Err(whorl_kernel::KernelError::AlreadyInstalled(target)) => {
            return Err(anyhow!(
                "{}: {target}\n（要覆盖加 --force；正在被窗口使用的内核不要原地覆盖）",
                whorl_kernel::KernelError::AlreadyInstalled(target.clone())
            ));
        }
        Err(e) => return Err(anyhow!("{e}")),
    };
    println!(
        "\n完成：{}\n  chrome  {}\n  sha256  {}\n  耗时    {}",
        res.dir,
        res.chrome_path,
        crate::app::short_sha(&res.sha256),
        crate::app::go_duration_ms(start_time.elapsed())
    );
    if let Some(cfg) = whorl_kernel::BrandPatchConfig::from_env() {
        let dir = std::path::PathBuf::from(&res.dir);
        match whorl_kernel::apply_brand_patch(&dir, &cfg) {
            Ok(rep) if !rep.skipped => println!(
                "  品牌补丁 {}（{} 个 pak）",
                cfg.brand_name,
                rep.patched_files.len()
            ),
            Ok(_) => {}
            Err(e) => println!("  品牌补丁跳过（不影响启动）: {e}"),
        }
    }
    println!("\n下一个进程启动时会自动用上（<home>/kernel 是 ResolveKernel 的第 3 优先级）。");
    Ok(())
}

/// 校验窗口绑定的代理真实存在（悬空 `proxyId` 拒绝无代理降级直连）。
fn ensure_proxy_binding(w: &Window, px: &Option<whorl_model::Proxy>) -> Result<()> {
    if !w.proxy_id.is_empty() && px.is_none() {
        return Err(anyhow!(
            "窗口绑定的代理不存在: {}，拒绝无代理启动以防泄露真实 IP",
            w.proxy_id
        ));
    }
    Ok(())
}

/// `reg.ensure` 失败时 fail-closed：relay 模式或绑了代理一律拒绝启动，绝不退回直连。
fn ensure_network_ready(
    st_net: &whorl_model::NetworkState,
    px: &Option<whorl_model::Proxy>,
    net_err: Option<&dyn std::fmt::Display>,
) -> Result<()> {
    if let Some(e) = net_err
        && (st_net.mode == whorl_model::network::RELAY || px.is_some())
    {
        return Err(anyhow!("网络链路未就绪，拒绝启动以防泄露真实 IP: {e}"));
    }
    Ok(())
}

/// CLI 侧 `ip_location_pause_switch` 归属地前置闸门（与服务端 open 路径同一套探测与基线记录）。
#[cfg(feature = "server-runtime")]
async fn cli_ip_location_gate(
    st: &whorl_store::Store,
    w: &Window,
    px: Option<&whorl_model::Proxy>,
    mode: &str,
) -> Result<Option<whorl_launcher::risk::PendingBaseline>> {
    if !w.ip_location_pause_switch || px.is_none() || mode == whorl_model::network::DIRECT {
        return Ok(None);
    }
    let mut cfg = whorl_server::Config::new(st.clone(), String::new());
    cfg.kernel_path.clear();
    let app = whorl_server::App::new(cfg);
    let risk_res = whorl_server::risk::risk_detect_with_timeout(&app, w, px).await;
    if !risk_res.error.is_empty() {
        return Err(anyhow!(
            "出口归属地探测失败，已暂停打开以防泄露真实 IP: {}",
            risk_res.error
        ));
    }
    if !risk_res.baseline && risk_res.warning.is_some() {
        return Err(anyhow!(
            "出口发生变化（{} {} → {} {}），已暂停打开以防泄露真实 IP",
            risk_res.from,
            risk_res.prev_exit_ip,
            risk_res.to,
            risk_res.exit_ip
        ));
    }
    Ok(risk_res.pending_baseline)
}

#[cfg(not(feature = "server-runtime"))]
async fn cli_ip_location_gate(
    _st: &whorl_store::Store,
    w: &Window,
    px: Option<&whorl_model::Proxy>,
    mode: &str,
) -> Result<Option<whorl_launcher::risk::PendingBaseline>> {
    if w.ip_location_pause_switch && px.is_some() && mode != whorl_model::network::DIRECT {
        return Err(anyhow!(
            "此构建未启用 server-runtime，无法执行出口归属地探测，拒绝启动以防泄露真实 IP"
        ));
    }
    Ok(None)
}

/// `open`：真实接 whorl_launcher::Manager::open（超时、端口段、路由、代理出口 IP）。
pub async fn cmd_open(args: &OpenArgs) -> Result<()> {
    let a = boot()?;
    let w = resolve_window(&a.st, args.query.first().map(String::as_str).unwrap_or(""))?;
    a.st.with_data(|data| whorl_launcher::check_profile(&data.windows, &w.id))
        .map_err(anyhow::Error::msg)?;
    let px = proxy_of(&a.st, &w);
    ensure_proxy_binding(&w, &px)?;
    let st_net = a.st.network_state();
    let reg = whorl_net::default_registry();
    let (res, net_err) = match reg.ensure(st_net.clone(), px.as_ref(), None).await {
        Ok(r) => (r, None),
        Err((r, e)) => (r, Some(e)),
    };
    ensure_network_ready(
        &st_net,
        &px,
        net_err.as_ref().map(|e| e as &dyn std::fmt::Display),
    )?;
    if let Some(e) = &net_err {
        println!("警告（网络链路）: {e}");
    }
    let pending_baseline = cli_ip_location_gate(&a.st, &w, px.as_ref(), &st_net.mode).await?;
    #[cfg(feature = "server-runtime")]
    let w = {
        let mut cfg = whorl_server::Config::new(a.st.clone(), String::new());
        cfg.kernel_path.clear();
        cfg.preopen_locale_align = true;
        let app = whorl_server::App::new(cfg);
        whorl_server::risk::align_for_launch_checked(&app, &w, px.as_ref(), Some(&res), None)
            .await
            .map_err(|e| anyhow!("{e}"))?
    };
    #[cfg(not(feature = "server-runtime"))]
    let w = {
        let mut w = w.clone();
        let endpoint = std::env::var("WHORL_IPCHECK_URL")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| whorl_net::exit_probe::DEFAULT_EXIT_PROBE_URL.to_string());
        let route_proxy = if res.no_proxy || res.proxy_server.trim().is_empty() {
            None
        } else {
            Some(res.proxy_server.trim())
        };
        let details = whorl_net::exit_probe::probe_exit_details(
            route_proxy,
            px.as_ref().map(|p| p.username.as_str()),
            px.as_ref().map(|p| p.password.as_str()),
            &endpoint,
            std::time::Duration::from_millis(3200),
        )
        .await;
        if let Some(d) = &details {
            let base_px = px.clone().unwrap_or_default();
            let probe_px = whorl_model::Proxy {
                timezone: d.timezone.clone(),
                exit_ip: d.exit_ip.clone(),
                country: d.country.clone(),
                city: d.city.clone(),
                isp: d.isp.clone(),
                ..base_px
            };
            let _ = whorl_consistency::align(&mut w, Some(&probe_px));
        }
        let exit_coords = details.as_ref().and_then(|d| d.latitude.zip(d.longitude));
        let has_proxy_exit = route_proxy.is_some();
        w.geolocation_override =
            whorl_model::location::launch_geolocation(&w, has_proxy_exit, exit_coords);
        w
    };
    let (start, end) = port_range_for(a.st.settings().start_port);
    let mut opts = whorl_launcher::OpenOptions::default()
        .with_headless(!args.headful)
        .with_ready_timeout(args.timeout.as_std().unwrap_or(std::time::Duration::ZERO))
        .with_port_range(start, end);
    // detach：内核不挂 Job，CLI 退出后继续存活（注入由扩展维持）。
    opts = opts.with_detach(args.detach);
    opts = opts.with_debug_cdp(args.debug_cdp);
    opts = opts.with_swiftshader(whorl_launcher::resolve_swiftshader(args.swiftshader));
    opts = opts.with_strict_consistency_gate(args.strict_consistency_gate);
    opts.route = Some(res.kernel_route());
    if !args.display.is_empty() && !cfg!(windows) {
        opts = opts.with_display(args.display.clone());
    }
    println!("启动中…  窗口={} 系统={} 种子={}", w.id, w.os_type, w.seed);
    let start_time = std::time::Instant::now();
    let mgr = crate::app::manager(&a);
    let sess = mgr
        .open(&w, px.as_ref(), opts)
        .await
        .map_err(|e| anyhow!("{e}"))?;
    let elapsed = start_time.elapsed();
    if let Some(baseline) = pending_baseline {
        baseline.commit();
    }
    let _ = a.st.patch_window(&w.id, |x| {
        x.status = whorl_model::status::RUNNING.to_string();
        x.last_open_at = whorl_model::now_millis();
    });
    let host_mode = sess.inject_mode() == whorl_launcher::InjectionMode::Host;
    println!("已启动  耗时={}", crate::app::go_duration_ms(elapsed));
    if host_mode {
        println!("  pid={}  引擎=MiniBlink（宿主进程，无 CDP）", sess.pid);
    } else {
        println!("  pid={}  CDP 端口={}", sess.pid, sess.port);
    }
    println!("  版本={}", sess.version);
    println!("  数据目录={}", sess.user_data_dir);
    println!("  日志={}", sess.log_path);
    if !host_mode {
        println!("  CDP: http://127.0.0.1:{}/json/version", sess.port);
    }
    for warn in &sess.warnings {
        println!("  警告: {warn}");
    }

    // --detach：起进程后立即返回，内核留在后台。
    //
    // 注入的主机制是扩展（document_start，渲染器自己跑），**不依赖 CDP 连接**，
    // 所以本进程退出后注入依然有效 —— detach 是完全可用的。
    //
    // 只有一种情况需要警告：扩展没装成（内核禁扩展 / 脚本写盘失败），此时只剩
    // CDP 兜底，而 CDP 连接会随本进程消失。那种情况必须把话说死，不能静默降级。
    if args.detach {
        if host_mode {
            println!("\n后台运行中（MiniBlink 宿主持续运行，文档就绪时重新应用引导脚本）。");
            println!("  pid={}  注入=host（引导脚本回读已确认）", sess.pid);
            println!("  关闭: whorl close {}", w.id);
            return Ok(());
        }
        if sess.ext_active() {
            println!("\n后台运行中（扩展注入已生效，本进程退出后继续有效）。");
            println!(
                "  pid={}  端口={}  注入=扩展(document_start)",
                sess.pid, sess.port
            );
            println!("  关闭: whorl close {}", w.id);
            return Ok(());
        }
        if sess.injection_mode == "native" {
            let line = "原生 persona 生效（无 JS monkey-patch）";
            println!("\n后台运行中（{line}，本进程退出后继续有效）。");
            println!("  pid={}  端口={}  注入=native", sess.pid, sess.port);
            println!("  关闭: whorl close {}", w.id);
            return Ok(());
        }
        eprintln!(
            "\n⚠ detach 模式且扩展注入未生效：本进程退出后注入链会断。\n  \
             后续导航 / 新弹窗会读到真实指纹（已打开的页面脚本副本还在，但那不覆盖新 document）。\n  \
             请检查内核是否支持 --load-extension，或改用 `whorl serve` + POST /windows/{}/open。",
            w.id
        );
        println!("\n关闭: whorl close {}", w.id);
        return Ok(());
    }

    run_foreground(&mgr, &w, &sess).await
}

/// Go `runForeground`：等内核退出（mgr.wait 清理 runtime）或 Ctrl-C（mgr.close）。
async fn run_foreground(
    mgr: &whorl_launcher::Manager,
    w: &Window,
    sess: &whorl_launcher::Session,
) -> Result<()> {
    println!("\n前台运行中（注入连接已保持）。退出：Ctrl-C 或关掉浏览器窗口");
    tokio::select! {
        _ = sess.wait_exit() => {
            mgr.wait(sess).await;
            println!("内核进程已退出。");
            Ok(())
        }
        _ = tokio::signal::ctrl_c() => {
            println!("\n收到信号，正在关闭…");
            let result = mgr.close(&w.id).await;
            if let Err(e) = result {
                return Err(anyhow!("关闭失败: {e}"));
            }
            println!("已关闭。");
            Ok(())
        }
    }
}

/// `close`：确认关闭后才将窗口状态改为 idle。
pub async fn cmd_close(all: bool, query: &str) -> Result<()> {
    let a = boot()?;
    let mgr = crate::app::manager(&a);
    if all {
        let recs = whorl_launcher::runtime::list_runtime(&a.home);
        if recs.is_empty() {
            println!("没有运行中的实例");
            return Ok(());
        }
        for r in &recs {
            let start = std::time::Instant::now();
            if let Err(e) = mgr.close(&r.window_id).await {
                println!("  {}: {e}", r.window_id);
                continue;
            }
            let _ = a.st.patch_window(&r.window_id, |x| {
                x.status = whorl_model::status::IDLE.to_string();
            });
            println!(
                "  已关闭 {} (pid {})，耗时 {}",
                r.window_id,
                r.pid,
                crate::app::go_duration_ms(start.elapsed())
            );
        }
        return Ok(());
    }
    let w = resolve_window(&a.st, query)?;
    let start = std::time::Instant::now();
    mgr.close(&w.id).await.map_err(|e| anyhow!("{e}"))?;
    let _ = a.st.patch_window(&w.id, |x| {
        x.status = whorl_model::status::IDLE.to_string();
    });
    println!(
        "已关闭 {}，耗时 {}",
        w.id,
        crate::app::go_duration_ms(start.elapsed())
    );
    Ok(())
}

/// `verify`：真实走 launcher 的 adopt_or_open / verify_session / compare_with_proxy /
/// close_owned；文本与 JSON 两种输出共用同一硬指标退出判据。
pub async fn cmd_verify(args: &VerifyArgs) -> Result<i32> {
    let a = boot()?;
    let w = resolve_window(&a.st, args.query.first().map(String::as_str).unwrap_or(""))?;
    a.st.with_data(|data| whorl_launcher::check_profile(&data.windows, &w.id))
        .map_err(anyhow::Error::msg)?;
    if w.core_type == whorl_model::core_type::MINIBLINK {
        return Err(anyhow!(
            "MiniBlink 无 CDP 读回通道，`whorl verify` 无法做指纹读回比对；请在窗口内用检测页人工核对，或切换回 aliasmode-chromium 内核验证"
        ));
    }
    let fp = whorl_fpgen::from_window(&w);
    let px = proxy_of(&a.st, &w);
    ensure_proxy_binding(&w, &px)?;
    let progress = |line: &str| {
        if args.json {
            eprint!("{line}");
        } else {
            print!("{line}");
        }
    };
    progress(&format!(
        "验证环境 {}（#{} {}）种子={}\n",
        w.id, w.seq, w.name, w.seed
    ));
    progress(&format!("（{VERIFY_DEBUG_MODE_NOTICE}）\n"));
    let st_net = a.st.network_state();
    let reg = whorl_net::default_registry();
    let (res, net_err) = match reg.ensure(st_net.clone(), px.as_ref(), None).await {
        Ok(r) => (r, None),
        Err((r, e)) => (r, Some(e)),
    };
    ensure_network_ready(
        &st_net,
        &px,
        net_err.as_ref().map(|e| e as &dyn std::fmt::Display),
    )?;
    if let Some(e) = &net_err {
        progress(&format!("警告（网络链路）: {e}\n"));
    }
    // 窗口当前未运行（无存活运行态记录）时，verify 会临时起核，同样执行归属地闸门。
    let is_running = whorl_launcher::record_of(&a.home, &w.id)
        .is_some_and(|rec| whorl_launcher::runtime::pid_alive(rec.pid));
    let pending_baseline = if !is_running {
        cli_ip_location_gate(&a.st, &w, px.as_ref(), &st_net.mode).await?
    } else {
        None
    };
    let (start, end) = port_range_for(a.st.settings().start_port);
    let timeout_ns = args.timeout.nanos();
    let timeout = if timeout_ns <= 0 {
        std::time::Duration::ZERO
    } else {
        std::time::Duration::from_nanos(timeout_ns as u64)
    };
    // verify 靠 CDP 读回，是显式验收入口，必须带调试端口。
    let mut opts = whorl_launcher::OpenOptions::default()
        .with_headless(true)
        .with_debug_cdp(true)
        .with_ready_timeout(timeout)
        .with_port_range(start, end);
    opts.route = Some(res.kernel_route());
    let mgr = crate::app::manager(&a);
    let open_start = std::time::Instant::now();
    let open_future = mgr.adopt_or_open(&w, px.as_ref(), opts);
    let (sess, own, open_warn) = tokio::time::timeout(timeout, open_future)
        .await
        .map_err(|_| anyhow!("启动超时（{}）", crate::app::go_duration_ms(timeout)))?
        .map_err(|e| anyhow!("{e}"))?;
    let open_ms = open_start.elapsed().as_millis() as i64;
    if let Some(baseline) = pending_baseline {
        baseline.commit();
    }
    if let Some(warn) = &open_warn {
        progress(&format!("警告（注入）: {warn}\n"));
    }
    let mode = if own.owned {
        "新建"
    } else {
        "复用已开实例"
    };
    let _ = (fp.timezone.as_str(), fp.locale.as_str());
    progress(&format!(
        "启动完成 {} {}ms  pid={}  CDP 端口={}  版本={}\n\n",
        mode, open_ms, sess.pid, sess.port, sess.version
    ));

    // 收尾（与 Go defer 同语义）：本进程新建且非 --keep → CloseOwned；否则保留并提示。
    let verify_result: Result<(Vec<whorl_launcher::verify::Row>, whorl_launcher::Actual)> =
        tokio::time::timeout(timeout, async {
            let actual = whorl_launcher::verify_session(&sess)
                .await
                .map_err(|e| anyhow!("读回失败: {e}"))?;
            let proxy_tz = px.as_ref().map(|p| p.timezone.clone()).unwrap_or_default();
            let rows = whorl_launcher::compare_with_proxy(&w, &fp, &actual, &proxy_tz);
            Ok((rows, actual))
        })
        .await
        .unwrap_or_else(|_| {
            Err(anyhow!(
                "读回超时（{}）",
                crate::app::go_duration_ms(timeout)
            ))
        });
    let cleanup_line = if own.owned && !args.keep {
        let close_start = std::time::Instant::now();
        let _ = mgr.close_owned(&w.id, own).await;
        format!("\n已关闭实例（{}ms）\n", close_start.elapsed().as_millis())
    } else if own.owned {
        format!(
            "\n保留实例：CDP http://127.0.0.1:{}/json/version\n",
            sess.port
        )
    } else {
        "\n复用会话，未关闭（环境本来就在运行；runtime.json 记录未动）\n".to_string()
    };
    let (mut rows, actual) = match verify_result {
        Ok(v) => v,
        Err(e) => {
            progress(&cleanup_line);
            return Err(e);
        }
    };
    if let Some(chrome) = &args.control_chrome {
        let control = crate::persona::capture(chrome, true).await?;
        rows.push(verify::cpu_control(
            &w,
            &fp,
            &actual,
            control.observed.hardware_concurrency,
        ));
    }
    let (hard_pass, total) = whorl_launcher::count_hard(&rows);
    let fail_n = total.saturating_sub(hard_pass);
    let sum = whorl_launcher::summarize(&rows);
    let screen_warns = verify::verify_screen_warnings(&w, &fp);
    if args.json {
        let payload = verify::verify_json_payload(
            &w.id,
            i64::from(sess.pid),
            i64::from(sess.port),
            open_ms,
            &rows,
            fail_n,
            total,
            &sum,
            &screen_warns,
            &actual,
        );
        let payload = annotate_verify_debug_mode(payload);
        println!("{}", serde_json::to_string_pretty(&payload)?);
        verify::verify_soft_hint(&mut std::io::stderr(), fail_n, &sum)?;
        progress(&cleanup_line);
        return match verify::verify_exit_error(fail_n) {
            Ok(()) => Ok(0),
            Err(e) => Err(anyhow!("{e}")),
        };
    }
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    verify::print_verify_rows(&mut out, &rows)?;
    if !screen_warns.is_empty() {
        verify::print_screen_warnings(&mut out, &screen_warns)?;
    }
    writeln!(
        out,
        "\n硬指标（platform/UA/核数/内存/语言/时区）：{}/{} 通过（表 {} 行，fail {}，信息行 {}）",
        sum.hard_pass, sum.hard_total, sum.rows_total, sum.fail, sum.info
    )?;
    drop(out);
    verify::verify_soft_hint(&mut std::io::stderr(), fail_n, &sum)?;
    print!("{cleanup_line}");
    match verify::verify_exit_error(fail_n) {
        Ok(()) => Ok(0),
        Err(e) => Err(anyhow!("{e}")),
    }
}

#[cfg(feature = "server-runtime")]
fn serve_app(
    mut cfg: whorl_server::Config,
) -> (std::sync::Arc<whorl_server::App>, whorl_launcher::Manager) {
    let runtime = whorl_server::runtime::LauncherRuntime::new(
        cfg.store.home(),
        &cfg.kernel_path,
        cfg.store.clone(),
    );
    let mgr = runtime.manager().clone();
    cfg.runtime = Some(std::sync::Arc::new(runtime));
    (std::sync::Arc::new(whorl_server::App::new(cfg)), mgr)
}

#[cfg(feature = "server-runtime")]
/// `serve`：基础 HTTP API 真启动 + 死实例清理 + 存活窗口后台接管 + Ctrl-C 关闭全部。
pub async fn cmd_serve(args: &crate::cli::ServeArgs) -> Result<()> {
    let a = boot_with_home(Some(args.home.as_str()))?;
    let addr = if let Some(ipc_http_addr) = args.ipc_http_addr.as_deref() {
        whorl_server::loopback_addr(ipc_http_addr)
            .map_err(|e| anyhow!(e))?
            .to_string()
    } else if args.addr == "127.0.0.1:52800" && args.port > 0 {
        format!("127.0.0.1:{}", args.port)
    } else {
        args.addr.clone()
    };
    if !args.ui.is_empty() && !std::path::Path::new(&args.ui).is_dir() {
        return Err(anyhow!("--ui 目录不可用: {}", args.ui));
    }
    let key = a.st.ensure_api_key()?;
    let env_origins = std::env::var("WHORL_ALLOW_ORIGINS").ok();
    let allowed_origins =
        crate::cli::resolve_allowed_origins(&args.allow_origin, env_origins.as_deref())
            .map_err(|e| anyhow!(e))?;
    let mut cfg = whorl_server::Config::new(a.st.clone(), key.clone());
    cfg.follow_store_api_key = true;
    cfg.addr = addr.clone();
    cfg.kernel_path = a.kernel.clone();
    cfg.ui_dir = args.ui.clone();
    cfg.debug_cdp = args.debug_cdp;
    cfg.preopen_locale_align = true;
    cfg.allowed_origins = allowed_origins;
    let allowed_origins_display = cfg.allowed_origins.clone();
    let (app, mgr) = serve_app(cfg);
    println!("  鉴权      仅 Bearer api-key（单用户本机模式）");
    // 接管上一个 serve 遗留的存活窗口（后台执行，不阻塞监听）。
    let reattach_mgr = mgr.clone();
    let reattach_app = app.clone();
    let reattach = tokio::spawn(async move {
        let start = std::time::Instant::now();
        let (ok_list, lost_list) = reattach_mgr.reattach_all().await;
        let lost_items: Vec<_> = lost_list
            .iter()
            .map(|item| whorl_server::runtime::InjectionLost {
                window_id: item.window_id.clone(),
                pid: item.pid,
                port: item.port,
                reason: item.reason.clone(),
            })
            .collect();
        // 内存清单：`GET /windows` 的 `injectionLost` 字段（Go `SetInjectionLost`）。
        // 少了这一步，存活的裸指纹窗口在 UI / Agent 侧是**静默降级**。
        if !lost_items.is_empty() {
            reattach_app.set_injection_lost(lost_items);
        }
        if !ok_list.is_empty() {
            println!(
                "  已接管    {} 个存活窗口（注入链已恢复）: {}",
                ok_list.len(),
                go_string_slice(&ok_list)
            );
        }
        if !lost_list.is_empty() {
            eprintln!(
                "\n⚠ {} 个存活窗口的注入链无法恢复（injectionLost）:",
                lost_list.len()
            );
            for item in &lost_list {
                eprintln!("  - {}: {}", item.window_id, item.reason);
            }
            eprintln!("  这些窗口仍在运行，但**后续导航会读到真实指纹**。建议关掉重开。\n");
        }
        if !ok_list.is_empty() || !lost_list.is_empty() {
            println!(
                "  接管耗时  {}",
                crate::app::go_duration_ms(start.elapsed())
            );
        }
    });
    if !allowed_origins_display.is_empty() {
        println!(
            "  CORS 白名单  {}",
            go_string_slice(&allowed_origins_display)
        );
    }
    if args.print_key {
        println!("{key}");
    }
    println!("whorl serve {}", crate::cli::VERSION);
    if args.ipc.is_some() {
        println!("  地址      本地 IPC");
        if args.ipc_http_addr.is_some() {
            println!("  本地 API  http://{addr}");
            println!("  MCP 端点  http://{addr}/mcp");
        }
    } else {
        println!("  地址      http://{addr}");
        println!("  MCP 端点  http://{addr}/mcp");
    }
    println!("  数据目录  {}", a.home);
    if !a.kernel.is_empty() {
        println!("  内核      {}", a.kernel);
    } else {
        println!(
            "  内核      {}",
            whorl_launcher::kernelpath::kernel_hint_line()
        );
        eprintln!(
            "\n{}",
            whorl_launcher::kernelpath::kernel_search_help_with_home(&a.home)
        );
    }
    if !args.ui.is_empty() {
        println!("  静态站点  {}", args.ui);
        println!("            （非 API 路径免鉴权托管；API 优先）");
    }
    if args.ipc.is_none() {
        println!("\n  curl -H 'Authorization: Bearer <api-key>' http://{addr}/windows\n");
    }
    let serving = async {
        match args.ipc.as_deref() {
            Some(endpoint) => {
                whorl_server::serve::serve_ipc(app, endpoint, args.ipc_http_addr.is_some()).await
            }
            None => whorl_server::serve::serve(app).await,
        }
    };
    let serve_result = tokio::select! {
        r = serving => r.map_err(|e| anyhow!("{e}")),
        _ = tokio::signal::ctrl_c() => {
            println!("\n收到信号，关闭所有实例…");
            Ok(())
        }
    };
    reattach.abort();
    if let Err(e) = reattach.await
        && !e.is_cancelled()
    {
        eprintln!("接管任务异常退出: {e}");
    }
    mgr.close_all().await;
    serve_result
}

#[cfg(not(feature = "server-runtime"))]
/// `serve`：关闭 `server-runtime` 特征时不引入 whorl-server。
pub async fn cmd_serve(args: &crate::cli::ServeArgs) -> Result<()> {
    let _ = args;
    Err(anyhow!(
        "待接: serve（此构建关闭了 server-runtime 特征，不含 whorl-server；重新启用默认特征即可起 HTTP API）"
    ))
}

// detectprobe 在 run_main 中直接调用 `whorl_detectprobe::cli::main_with_args` 并返回其退出码。

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "server-runtime")]
    #[tokio::test]
    async fn serve_uses_the_same_manager_for_api_reattach_and_shutdown() {
        let d = tempfile::tempdir().unwrap();
        let store = whorl_store::Store::open(d.path()).unwrap();
        let (app, mgr) = serve_app(whorl_server::Config::new(store, "test"));
        let path = d.path().join("new-chrome");
        app.set_kernel_path(path.to_string_lossy());
        assert_eq!(mgr.kernel_path(), path);
    }

    #[test]
    fn cli_fail_closed_gates_reject_dangling_proxy_and_relay_failure() {
        let mut w = Window {
            id: "win_cli1".into(),
            proxy_id: "px_missing".into(),
            ..Window::default()
        };
        let err = ensure_proxy_binding(&w, &None).unwrap_err().to_string();
        assert!(err.contains("窗口绑定的代理不存在: px_missing"), "{err}");
        assert!(err.contains("拒绝无代理启动"), "{err}");

        w.proxy_id.clear();
        ensure_proxy_binding(&w, &None).expect("未绑代理允许");
        let px = whorl_model::Proxy {
            id: "px_1".into(),
            host: "127.0.0.1".into(),
            port: 8080,
            ..whorl_model::Proxy::default()
        };
        ensure_proxy_binding(&w, &Some(px.clone())).expect("代理存在时放行");

        let relay_st = whorl_model::NetworkState {
            mode: whorl_model::network::RELAY.into(),
            ..whorl_model::NetworkState::default()
        };
        let e = std::io::Error::other("relay 节点缺少 host/port");
        let msg = ensure_network_ready(&relay_st, &None, Some(&e))
            .unwrap_err()
            .to_string();
        assert!(
            msg.contains("网络链路未就绪，拒绝启动以防泄露真实 IP"),
            "{msg}"
        );

        // 系统代理模式绑了代理但链路失败：同样拒绝。
        let sys_st = whorl_model::NetworkState {
            mode: whorl_model::network::SYSTEM.into(),
            ..whorl_model::NetworkState::default()
        };
        assert!(ensure_network_ready(&sys_st, &Some(px), Some(&e)).is_err());
        // 系统模式未绑代理：仅告警降级，不阻断。
        ensure_network_ready(&sys_st, &None, Some(&e)).expect("无代理 system 模式不阻断");
        ensure_network_ready(&relay_st, &None, None).expect("relay 就绪时放行");
    }

    #[test]
    fn verify_debug_mode_annotation_is_explicit() {
        let payload = serde_json::json!({
            "windowId": "w1",
            "warnings": [],
            "rows": []
        });
        let out = annotate_verify_debug_mode(payload);
        assert_eq!(out["verifyMode"], "debug-cdp");
        assert_eq!(
            out["verifyModeNotice"],
            "调试形态 verify：本次以 --debug-cdp 起临时内核读回，不代表生产零 CDP 窗口的原生状态"
        );
        assert_eq!(out["windowId"], "w1");
        assert!(out["rows"].is_array());
        assert!(out["warnings"].is_array());
        assert_eq!(
            VERIFY_DEBUG_MODE_NOTICE,
            "调试形态 verify：本次以 --debug-cdp 起临时内核读回，不代表生产零 CDP 窗口的原生状态"
        );
    }
}
