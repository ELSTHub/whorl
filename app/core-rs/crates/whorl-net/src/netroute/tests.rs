//! `internal/netroute/netroute_test.go` 的直译（+ Ensure 的 fallback/规范化补充用例）。

use super::*;
use std::collections::HashMap;

/// envMap 造一个假 getenv：显式注入环境变量，测试不碰宿主环境。
fn env_map<'a>(kv: &'a HashMap<&'static str, &'static str>) -> impl Fn(&str) -> String + 'a {
    move |k: &str| kv.get(k).copied().unwrap_or("").to_string()
}

fn relay_state(host: &str, port: i64, proto: &str) -> NetworkState {
    NetworkState {
        mode: network::RELAY.to_string(),
        relay: Relay {
            id: "t-relay".into(),
            host: host.into(),
            port,
            protocol: proto.into(),
            ..Relay::default()
        },
        ..NetworkState::default()
    }
}

fn target_proxy() -> Proxy {
    Proxy {
        id: "p1".into(),
        protocol: "http".into(),
        host: "9.9.9.9".into(),
        port: 8080,
        ..Proxy::default()
    }
}

/// TestPlanDirect 验证 direct：忽略 target，输出 NoProxy。
#[test]
fn plan_direct() {
    let kv = HashMap::from([("HTTP_PROXY", "http://1.1.1.1:3128")]);
    let getenv = |k: &str| kv.get(k).copied().unwrap_or("").to_string();
    let st = NetworkState {
        mode: network::DIRECT.to_string(),
        ..NetworkState::default()
    };
    let r = plan(&st, Some(&target_proxy()), Some(&getenv));
    assert!(
        r.no_proxy,
        "direct 必须 no_proxy=true（否则内核会去读系统代理）"
    );
    assert_eq!(r.source, "direct");
    assert_eq!(
        r.proxy_server, "",
        "direct 不该有 proxyServer（绑了代理也要忽略）"
    );
    let kr = r.kernel_route();
    assert_eq!(kr.mode, network::DIRECT);
    assert!(kr.no_proxy);
    assert_eq!(kr.proxy_server, "");
    assert!(r.warnings.is_empty());
}

/// TestPlanSystemEnv 验证 system + 环境代理（含 socks5h 与裸 host:port 规范化）。
#[test]
fn plan_system_env() {
    struct C {
        name: &'static str,
        env: HashMap<&'static str, &'static str>,
        want: &'static str,
        key: &'static str,
    }
    let cases = [
        C {
            name: "大写下划线",
            env: HashMap::from([("HTTP_PROXY", "http://1.1.1.1:3128")]),
            want: "http://1.1.1.1:3128",
            key: "HTTP_PROXY",
        },
        C {
            name: "小写优先",
            env: HashMap::from([("http_proxy", "http://2.2.2.2:8080")]),
            want: "http://2.2.2.2:8080",
            key: "http_proxy",
        },
        C {
            name: "socks5h 规范化",
            env: HashMap::from([("ALL_PROXY", "socks5h://3.3.3.3:1080")]),
            want: "socks5://3.3.3.3:1080",
            key: "ALL_PROXY",
        },
        C {
            name: "裸 host:port 补 scheme",
            env: HashMap::from([("HTTPS_PROXY", "4.4.4.4:8443")]),
            want: "http://4.4.4.4:8443",
            key: "HTTPS_PROXY",
        },
    ];
    for c in &cases {
        let st = NetworkState {
            mode: network::SYSTEM.to_string(),
            ..NetworkState::default()
        };
        let r = plan(&st, None, Some(&env_map(&c.env)));
        assert_eq!(r.proxy_server, c.want, "{}: proxyServer", c.name);
        assert_eq!(r.source, format!("env:{}", c.key), "{}: source", c.name);
        assert!(!r.no_proxy, "{}: 有环境代理时不该 noProxy", c.name);
        assert_eq!(r.env_key, c.key);
        let kr = r.kernel_route();
        assert_eq!(kr.proxy_server, c.want);
        assert!(!kr.no_proxy);
        assert_eq!(kr.source, r.source);
        assert_eq!(kr.mode, network::SYSTEM);
    }
}

#[test]
fn env_key_priority_and_trim() {
    let kv = HashMap::from([
        ("HTTP_PROXY", "  http://1.1.1.1:3128  "),
        ("http_proxy", "http://2.2.2.2:8080"),
        ("HTTPS_PROXY", "http://3.3.3.3:8080"),
        ("ALL_PROXY", "socks5://4.4.4.4:1080"),
    ]);
    let st = NetworkState {
        mode: network::SYSTEM.to_string(),
        ..NetworkState::default()
    };
    let r = plan(&st, None, Some(&env_map(&kv)));
    assert_eq!(
        r.env_key, "HTTP_PROXY",
        "HTTP_PROXY 优先级最高，且值应 trim"
    );
    assert_eq!(r.proxy_server, "http://1.1.1.1:3128");
    // 只有 HTTPS_PROXY + ALL_PROXY → 先 HTTPS_PROXY
    let kv = HashMap::from([
        ("HTTPS_PROXY", "http://3.3.3.3:8080"),
        ("ALL_PROXY", "socks5://4.4.4.4:1080"),
    ]);
    let r = plan(&st, None, Some(&env_map(&kv)));
    assert_eq!(r.env_key, "HTTPS_PROXY");
    // 空值跳过
    let kv = HashMap::from([
        ("HTTP_PROXY", "   "),
        ("ALL_PROXY", "socks5://4.4.4.4:1080"),
    ]);
    let r = plan(&st, None, Some(&env_map(&kv)));
    assert_eq!(r.env_key, "ALL_PROXY");
    // 环境代理优先于绑定代理
    let r = plan(&st, Some(&target_proxy()), Some(&env_map(&kv)));
    assert_eq!(r.source, "env:ALL_PROXY");
    assert_eq!(r.target, "");
}

#[test]
fn system_env_proxy_overrides_bound_proxy_warns() {
    let st = NetworkState {
        mode: network::SYSTEM.to_string(),
        ..NetworkState::default()
    };
    let kv = HashMap::from([("HTTP_PROXY", "http://1.1.1.1:3128")]);
    let r = plan(&st, Some(&target_proxy()), Some(&env_map(&kv)));
    // 路由结果不变
    assert_eq!(r.proxy_server, "http://1.1.1.1:3128");
    assert_eq!(r.source, "env:HTTP_PROXY");
    assert!(!r.no_proxy);
    assert!(
        r.warnings.iter().any(|w| w.contains("窗口绑定了代理")
            && w.contains("system 模式优先使用环境代理 HTTP_PROXY"))
    );

    // 绑定代理 host 为空时不告警
    let empty_host = Proxy {
        host: String::new(),
        port: 8080,
        ..Proxy::default()
    };
    let r = plan(&st, Some(&empty_host), Some(&env_map(&kv)));
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);

    // 无绑定代理时不告警
    let r = plan(&st, None, Some(&env_map(&kv)));
    assert!(r.warnings.is_empty());
}

/// TestPlanSystemBoundProxy 验证 system 且环境无代理时回落到窗口绑定的代理。
#[test]
fn plan_system_bound_proxy() {
    let st = NetworkState {
        mode: network::SYSTEM.to_string(),
        ..NetworkState::default()
    };
    let r = plan(&st, Some(&target_proxy()), Some(&|_k| String::new()));
    assert_eq!(r.source, "bound-proxy");
    assert_eq!(r.proxy_server, "http://9.9.9.9:8080");
    assert!(!r.no_proxy);
    assert_eq!(r.target, "http://9.9.9.9:8080");
}

/// TestPlanSystemNoEnvNoProxy 验证 system 且两者都没有 → NoProxy + env:none。
#[test]
fn plan_system_no_env_no_proxy() {
    let st = NetworkState {
        mode: network::SYSTEM.to_string(),
        ..NetworkState::default()
    };
    let r = plan(&st, None, Some(&|_k| String::new()));
    assert!(r.no_proxy);
    assert_eq!(r.source, "env:none");
    assert_eq!(r.proxy_server, "");
    assert!(r.kernel_route().no_proxy);
}

#[test]
fn system_bound_proxy_incomplete_is_ignored() {
    let st = NetworkState {
        mode: network::SYSTEM.to_string(),
        ..NetworkState::default()
    };
    let no_host = Proxy {
        protocol: "http".into(),
        host: String::new(),
        port: 8080,
        ..Proxy::default()
    };
    let r = plan(&st, Some(&no_host), Some(&|_k| String::new()));
    assert_eq!(r.source, "env:none");
    assert!(r.no_proxy);
    let no_port = Proxy {
        protocol: "http".into(),
        host: "1.2.3.4".into(),
        port: 0,
        ..Proxy::default()
    };
    let r = plan(&st, Some(&no_port), Some(&|_k| String::new()));
    assert_eq!(r.source, "env:none");
    // 空 mode → 按 system 处理且不留 warning（Go: mode != st.Mode 条件要求 st.Mode 非空）
    let st = NetworkState::default();
    let r = plan(&st, None, Some(&|_k| String::new()));
    assert_eq!(r.mode, "system");
    assert!(
        r.warnings.is_empty(),
        "空 mode 是默认值，不算非法: {:?}",
        r.warnings
    );
}

/// TestPlanRelay 验证 relay 的 Plan（不监听）形状。
#[test]
fn plan_relay() {
    let r = plan(
        &relay_state("5.5.5.5", 443, "socks5"),
        Some(&target_proxy()),
        Some(&|_k| String::new()),
    );
    assert_eq!(r.source, "relay-local");
    assert_eq!(r.proxy_server, "socks5://127.0.0.1:auto");
    assert_eq!(r.relay_host, "5.5.5.5:443");
    assert_eq!(r.relay_protocol, "socks5");
    assert_eq!(r.target, "http://9.9.9.9:8080");
    assert!(!r.no_proxy);
    let kr = r.kernel_route();
    assert_eq!(kr.mode, network::RELAY);
    assert!(kr.proxy_server.ends_with(":auto"));
    // 空协议 → 按 socks5 展示；IPv6 relayHost 带方括号
    let r = plan(
        &relay_state("::1", 1080, ""),
        None,
        Some(&|_k| String::new()),
    );
    assert_eq!(r.relay_host, "[::1]:1080");
    assert_eq!(r.relay_protocol, "socks5");
    assert_eq!(r.target, "");
    // JSON 形状：空字段省略
    let v = serde_json::to_value(&r).expect("serialize");
    assert!(v.get("envKey").is_none());
    assert!(v.get("target").is_none());
    assert!(v.get("warnings").is_none());
    assert_eq!(v["relayHost"], "[::1]:1080");
    assert_eq!(v["relayProtocol"], "socks5");
}

/// TestPlanRelayMissingNode 验证 relay 没配 host：有 target 回落 bound，没有则 NoProxy。
#[test]
fn plan_relay_missing_node() {
    let st = NetworkState {
        mode: network::RELAY.to_string(),
        relay: Relay {
            id: "nope".into(),
            ..Relay::default()
        },
        ..NetworkState::default()
    };
    let r = plan(&st, Some(&target_proxy()), Some(&|_k| String::new()));
    assert_eq!(r.source, "relay-error");
    assert_eq!(r.proxy_server, "http://9.9.9.9:8080");
    assert!(
        !r.warnings.is_empty(),
        "回落必须带 warnings（不能静默降级）"
    );
    assert!(
        r.warnings[0].contains("relay 节点缺少 host/port（id=nope）"),
        "{:?}",
        r.warnings
    );
    assert_eq!(r.target, "http://9.9.9.9:8080");
    let r2 = plan(&st, None, Some(&|_k| String::new()));
    assert_eq!(r2.source, "relay-error");
    assert!(r2.no_proxy);
    assert_eq!(r2.proxy_server, "");
    assert!(!r2.warnings.is_empty());
    // 端口为 0 / 负数同样视为缺节点
    let r3 = plan(
        &relay_state("5.5.5.5", 0, "socks5"),
        None,
        Some(&|_k| String::new()),
    );
    assert_eq!(r3.source, "relay-error");
    // target 只有 host 没端口：按 Go `t.Host != ""` 仍算有 target（回落形状保留）
    let t = Proxy {
        host: "8.8.8.8".into(),
        port: 0,
        ..Proxy::default()
    };
    let r4 = plan(&st, Some(&t), Some(&|_k| String::new()));
    assert_eq!(r4.source, "relay-error");
    assert_eq!(r4.proxy_server, "http://8.8.8.8:0");
}

/// TestEnsureRelayStartsAndReuses 验证 Ensure 真的起了本地入口，且同配置复用同一个 listener。
#[tokio::test]
async fn relay_isolates_credentials_on_both_hops() {
    let g = new_registry();
    let mut st = relay_state("127.0.0.1", 1, "socks5");
    let mut target = target_proxy();
    st.relay.username = "relay".into();
    st.relay.password = "first".into();
    target.username = "target".into();
    target.password = "first".into();
    let mut listeners = std::collections::HashSet::new();
    for change in 0..5 {
        match change {
            1 => target.username.push('2'),
            2 => target.password.push('2'),
            3 => st.relay.username.push('2'),
            4 => st.relay.password.push('2'),
            _ => {}
        }
        let route = g.ensure(st.clone(), Some(&target), None).await.unwrap();
        assert!(
            listeners.insert(route.proxy_server.clone()),
            "change {change}"
        );
        let repeated = g.ensure(st.clone(), Some(&target), None).await.unwrap();
        assert_eq!(route.proxy_server, repeated.proxy_server);
    }
    g.close_all().await;
}

#[tokio::test]
async fn ensure_relay_starts_and_reuses() {
    let g = new_registry();
    // 起一个永远不会被拨通的"节点"地址：Ensure 只做 bind + 缓存，不拨号。
    let st = relay_state("127.0.0.1", 1, "socks5");
    let r1 = g
        .ensure(st.clone(), None, Some(&|_k| String::new()))
        .await
        .expect("Ensure");
    assert_eq!(r1.source, "relay-local");
    assert!(
        r1.proxy_server.starts_with("socks5://127.0.0.1:"),
        "{}",
        r1.proxy_server
    );
    assert!(
        !r1.proxy_server.ends_with(":auto"),
        "Ensure 必须返回真实端口"
    );
    assert_eq!(r1.relay_host, "127.0.0.1:1");
    assert_eq!(r1.relay_protocol, "socks5");
    assert!(!r1.no_proxy);
    let r2 = g
        .ensure(st.clone(), None, Some(&|_k| String::new()))
        .await
        .expect("Ensure 2");
    assert_eq!(
        r1.proxy_server, r2.proxy_server,
        "同配置应复用同一个 listener"
    );
    assert_eq!(r1, r2, "复用时的完整 Resolution 应一致");

    // 不同 target 必须另起一个（链末端不同，不能共用）。
    let r3 = g
        .ensure(st.clone(), Some(&target_proxy()), Some(&|_k| String::new()))
        .await
        .expect("Ensure 3");
    assert_ne!(
        r3.proxy_server, r1.proxy_server,
        "target 不同应起不同 listener"
    );
    assert_eq!(r3.target, "http://9.9.9.9:8080");
    assert_eq!(r3.source, "relay-local");
    // 同 target 再 ensure 复用同一个
    let r3b = g
        .ensure(st.clone(), Some(&target_proxy()), Some(&|_k| String::new()))
        .await
        .expect("Ensure 3b");
    assert_eq!(r3b.proxy_server, r3.proxy_server);

    // 协议不同也是不同 key（cacheKey 含 protocol）
    let rp = g
        .ensure(
            relay_state("127.0.0.1", 1, "http"),
            None,
            Some(&|_k| String::new()),
        )
        .await
        .expect("Ensure proto");
    assert_ne!(rp.proxy_server, r1.proxy_server);
    assert_eq!(rp.relay_protocol, "http");

    g.close_all().await;
    // CloseAll 之后缓存必须清空：否则下一次会返回一个已关闭的端口。
    let r4 = g
        .ensure(st.clone(), None, Some(&|_k| String::new()))
        .await
        .expect("Ensure after CloseAll");
    assert_ne!(
        r4.proxy_server, r1.proxy_server,
        "CloseAll 后不应复用已关闭的 listener"
    );
    assert_eq!(r4.source, "relay-local");
    // 旧 listener 确实已死
    let old = r1.proxy_server.trim_start_matches("socks5://").to_string();
    assert!(
        tokio::net::TcpStream::connect(old).await.is_err(),
        "CloseAll 后旧端口应拒绝连接"
    );
    g.close_all().await;
}

/// TestEnsureRelayUnconfigured 验证 relay 缺 host 时 Ensure 返回错误 + 回落结论。
#[tokio::test]
async fn ensure_relay_unconfigured() {
    let g = new_registry();
    let st = NetworkState {
        mode: network::RELAY.to_string(),
        ..NetworkState::default()
    };
    let (res, err) = g
        .ensure(st.clone(), Some(&target_proxy()), Some(&|_k| String::new()))
        .await
        .expect_err("缺 host 应报错");
    assert!(
        matches!(err, NetrouteError::RelayMissingHost { .. }),
        "{err:?}"
    );
    assert_eq!(err.to_string(), "relay 节点缺少 host/port（id=\"\"）");
    assert_eq!(res.source, "relay-error");
    assert_eq!(res.proxy_server, "http://9.9.9.9:8080");
    assert!(!res.no_proxy);
    assert!(!res.warnings.is_empty());
    // 无 target → NoProxy
    let (res, err) = g
        .ensure(st, None, Some(&|_k| String::new()))
        .await
        .expect_err("缺 host 应报错");
    assert!(res.no_proxy);
    assert_eq!(res.source, "relay-error");
    assert!(matches!(err, NetrouteError::RelayMissingHost { ref id } if id.is_empty()));
    g.close_all().await;
}

/// TestEnsureDirectIgnoresTarget 验证 Ensure 的 direct 也不碰 target。
#[tokio::test]
async fn ensure_direct_ignores_target() {
    let g = new_registry();
    let kv = HashMap::from([("ALL_PROXY", "socks5://7.7.7.7:1080")]);
    let st = NetworkState {
        mode: network::DIRECT.to_string(),
        ..NetworkState::default()
    };
    let res = g
        .ensure(st, Some(&target_proxy()), Some(&env_map(&kv)))
        .await
        .expect("direct Ensure 不该报错");
    assert!(res.no_proxy);
    assert_eq!(res.proxy_server, "");
    assert_eq!(res.source, "direct");
    assert_eq!(res.mode, "direct");
    g.close_all().await;
}

/// TestEnsureUsesOSEnvWhenGetterNil 验证 getenv=None 时读真实环境。
#[test]
fn ensure_uses_os_env_when_getter_nil() {
    // 不用 set_var（Rust 2024 中是 unsafe 且会污染并行测试进程）：直接用真实存在的环境变量。
    // PATH 必然存在；借 HTTP_PROXY 键无法保证宿主有值，因此这里验证 lookup 的真实读取路径：
    let path = lookup(None, "PATH");
    assert!(!path.is_empty(), "getenv=None 时应读 std::env::var");
    // 同时验证规范化：把 PATH 值当代理练一遍 normalize 不 panic 且带 :// 或补齐 http://
    let (norm, _) = normalize_proxy("socks5h://8.8.8.8:1080");
    assert_eq!(norm, "socks5://8.8.8.8:1080");
    let st = NetworkState {
        mode: network::SYSTEM.to_string(),
        ..NetworkState::default()
    };
    let r = plan(&st, None, None);
    // 宿主可能有/没有 *_PROXY；无论哪种结果都必须落在三类合法 source 之一
    assert!(
        r.source == "env:none" || r.source.starts_with("env:") || r.source == "bound-proxy",
        "unexpected source {}",
        r.source
    );
    if r.source == "env:none" {
        assert!(r.no_proxy);
    } else {
        assert!(
            r.proxy_server.contains("://"),
            "规范化后必须带 scheme: {}",
            r.proxy_server
        );
    }
}

/// TestEffectiveFields 验证 Effective() 是对外可读的完整视图（含 warnings）。
#[test]
fn effective_fields() {
    let st = NetworkState {
        mode: network::RELAY.to_string(),
        relay: Relay {
            id: "x".into(),
            ..Relay::default()
        },
        ..NetworkState::default()
    };
    let r = plan(&st, None, Some(&|_k| String::new()));
    let m = r.effective();
    for k in ["mode", "proxyServer", "source", "noProxy", "warnings"] {
        assert!(m.contains_key(k), "Effective 缺少 {k:?} 字段");
    }
    assert_eq!(m["source"], "relay-error");
    assert_eq!(m["mode"], "relay");
    // 无 target 的 relay-error 回落是直连（NoProxy=true）
    assert_eq!(m["noProxy"], true);
    assert_eq!(m["proxyServer"], "");
    assert!(
        m["warnings"].as_array().is_some_and(|a| a.len() == 1),
        "warnings 应为非空数组: {:?}",
        m["warnings"]
    );
}

#[test]
fn effective_none_warnings_is_null_and_optional_fields() {
    let st = NetworkState {
        mode: network::SYSTEM.to_string(),
        ..NetworkState::default()
    };
    let r = plan(&st, None, Some(&|_k| String::new()));
    let m = r.effective();
    assert_eq!(
        m["warnings"],
        serde_json::Value::Null,
        "Go nil slice → JSON null"
    );
    assert!(!m.contains_key("relayHost"));
    assert!(!m.contains_key("relayProtocol"));
    assert!(!m.contains_key("envKey"));
    assert!(!m.contains_key("target"));
    let kv = HashMap::from([("ALL_PROXY", "socks5h://3.3.3.3:1080")]);
    let r = plan(&st, None, Some(&env_map(&kv)));
    let m = r.effective();
    assert_eq!(m["envKey"], "ALL_PROXY");
    assert_eq!(m["proxyServer"], "socks5://3.3.3.3:1080");
    assert_eq!(m["warnings"], serde_json::Value::Null);
    // relay-local 视图带 relayHost/relayProtocol/target
    let r = plan(
        &relay_state("5.5.5.5", 443, "socks5"),
        Some(&target_proxy()),
        Some(&|_k| String::new()),
    );
    let m = r.effective();
    assert_eq!(m["relayHost"], "5.5.5.5:443");
    assert_eq!(m["relayProtocol"], "socks5");
    assert_eq!(m["target"], "http://9.9.9.9:8080");
    assert_eq!(m["source"], "relay-local");
}

/// TestNormalizeUnknownMode 验证非法 mode 收敛到 system 并留 warning。
#[test]
fn normalize_unknown_mode() {
    let st = NetworkState {
        mode: "vpn".into(),
        ..NetworkState::default()
    };
    let r = plan(&st, None, Some(&|_k| String::new()));
    assert_eq!(r.mode, "system", "非法 mode 应归到 system");
    assert_eq!(r.warnings.len(), 1);
    assert_eq!(r.warnings[0], "mode=\"vpn\" 非法，按 system 处理");
    assert_eq!(r.source, "env:none");
    // Plan 与 Ensure 对非法 mode 给出一致结论
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("rt");
    let g = new_registry();
    let res = rt
        .block_on(g.ensure(st, None, Some(&|_k| String::new())))
        .expect("ensure");
    assert_eq!(res.mode, "system");
    assert_eq!(res.warnings, r.warnings);
    // normalize_mode 本身
    assert_eq!(normalize_mode("direct"), "direct");
    assert_eq!(normalize_mode("relay"), "relay");
    assert_eq!(normalize_mode("system"), "system");
    assert_eq!(normalize_mode(""), "system");
    assert_eq!(normalize_mode("DIRECT"), "system");
    assert_eq!(normalize_mode("vpn"), "system");
}

#[test]
fn normalize_proxy_rules() {
    assert_eq!(
        normalize_proxy("http://1.1.1.1:3128"),
        ("http://1.1.1.1:3128".to_string(), String::new())
    );
    assert_eq!(
        normalize_proxy("SOCKS5H://9.9.9.9:1080"),
        ("socks5://9.9.9.9:1080".to_string(), String::new())
    );
    assert_eq!(
        normalize_proxy("socks5://9.9.9.9:1080"),
        ("socks5://9.9.9.9:1080".to_string(), String::new())
    );
    assert_eq!(
        normalize_proxy("4.4.4.4:8443"),
        ("http://4.4.4.4:8443".to_string(), String::new())
    );
    assert_eq!(
        normalize_proxy("socks5h://3.3.3.3:1080"),
        ("socks5://3.3.3.3:1080".to_string(), String::new())
    );
    // 带认证：保留原样 + warning
    let (v, w) = normalize_proxy("http://u:p@1.2.3.4:8080");
    assert_eq!(v, "http://u:p@1.2.3.4:8080");
    assert_eq!(
        w,
        "环境代理 http://u:p@1.2.3.4:8080 带认证信息，Chromium 的 --proxy-server 不支持 in-URL 认证（需 CDP 407 拦截）"
    );
    // socks5h + 认证：先规范化再加 warning
    let (v, w) = normalize_proxy("socks5h://u:p@1.2.3.4:1080");
    assert_eq!(v, "socks5://u:p@1.2.3.4:1080");
    assert!(w.contains("带认证信息"));
    // @ 在路径里不算 userinfo
    let (_, w) = normalize_proxy("http://host:80/path@x");
    assert!(w.is_empty(), "路径中的 @ 不是 userinfo: {w}");
    let (_, w) = normalize_proxy("http://host:80?x=a@b");
    assert!(w.is_empty());
    assert!(url_has_userinfo("http://u@host"));
    assert!(!url_has_userinfo("host:80"));
    // warning 进入 Plan 结果
    let kv = HashMap::from([("ALL_PROXY", "http://u:p@1.2.3.4:8080")]);
    let st = NetworkState {
        mode: network::SYSTEM.to_string(),
        ..NetworkState::default()
    };
    let r = plan(&st, None, Some(&env_map(&kv)));
    assert_eq!(r.source, "env:ALL_PROXY");
    assert_eq!(r.warnings.len(), 1);
    assert!(r.warnings[0].contains("带认证信息"));
    // 非法 mode + 带认证 env → 两条 warning，顺序：mode 先
    let st = NetworkState {
        mode: "vpn".into(),
        ..NetworkState::default()
    };
    let r = plan(&st, None, Some(&env_map(&kv)));
    assert_eq!(r.warnings.len(), 2);
    assert!(r.warnings[0].contains("非法"));
    assert!(r.warnings[1].contains("带认证信息"));
}

#[test]
fn kernel_route_json_shape() {
    let st = relay_state("5.5.5.5", 443, "socks5");
    let kr = plan(&st, Some(&target_proxy()), Some(&|_k| String::new())).kernel_route();
    let v = serde_json::to_value(&kr).expect("serialize");
    assert_eq!(v["mode"], "relay");
    assert_eq!(v["proxyServer"], "socks5://127.0.0.1:auto");
    assert_eq!(v["source"], "relay-local");
    assert_eq!(v["noProxy"], false);
    let back: Route = serde_json::from_value(v).expect("roundtrip");
    assert_eq!(back, kr);
}

#[test]
fn relay_key_uses_effective_protocols() {
    let r = Relay {
        host: "5.5.5.5".into(),
        port: 443,
        protocol: "socks5".into(),
        ..Relay::default()
    };
    let r2 = Relay {
        host: "5.5.5.5".into(),
        port: 443,
        ..Relay::default()
    };
    // target 协议空 → Proxy::url 默认 http
    let t = Proxy {
        host: "9.9.9.9".into(),
        port: 8080,
        ..Proxy::default()
    };
    assert_eq!(upstream_of(&r), upstream_of(&r2));
    assert_eq!(target_upstream(&target_proxy()), target_upstream(&t));
}

#[test]
fn upstream_conversions() {
    let u = upstream_of(&Relay {
        host: "h".into(),
        port: 1080,
        protocol: String::new(),
        username: "u".into(),
        password: "p".into(),
        ..Relay::default()
    });
    assert_eq!(u.protocol, "socks5", "空协议按 socks5");
    assert_eq!(
        (
            u.host.as_str(),
            u.port,
            u.username.as_str(),
            u.password.as_str()
        ),
        ("h", 1080, "u", "p")
    );
    let u = upstream_of(&Relay {
        host: "h".into(),
        port: 443,
        protocol: "https".into(),
        ..Relay::default()
    });
    assert_eq!(u.protocol, "https");
    assert_eq!(u.addr(), "h:443");
    let p = Proxy {
        protocol: String::new(),
        host: "9.9.9.9".into(),
        port: 8080,
        username: "a".into(),
        password: "b".into(),
        ..Proxy::default()
    };
    let t = target_upstream(&p);
    assert_eq!(t.protocol, "http");
    assert_eq!((t.username.as_str(), t.password.as_str()), ("a", "b"));
    assert!(
        !target_upstream(&Proxy::default()).valid(),
        "空 host/port 的目标代理不构成一跳"
    );
    assert_eq!(target_url(None), "");
    assert_eq!(
        target_url(Some(&Proxy {
            host: "h".into(),
            ..Proxy::default()
        })),
        "http://h:0"
    );
    assert_eq!(target_url(Some(&Proxy::default())), "");
}

#[test]
fn default_registry_is_singleton() {
    let a = default_registry();
    let b = default_registry();
    assert!(std::ptr::eq(a, b), "default_registry 应为进程级单例");
}

/// Ensure 在 relay 正常但 target 不完整（缺端口）时不把 target 当一跳：只起一跳转发器，
/// 而 fallback（relay 缺 host）时仍按 target.Host 非空回落到该代理 —— 与 Go 行为一致。
#[tokio::test]
async fn ensure_incomplete_target_is_treated_as_single_hop() {
    let g = new_registry();
    let st = relay_state("127.0.0.1", 1, "socks5");
    let t = Proxy {
        protocol: "http".into(),
        host: "9.9.9.9".into(),
        port: 0,
        ..Proxy::default()
    };
    let r = g
        .ensure(st.clone(), Some(&t), Some(&|_k| String::new()))
        .await
        .expect("ensure");
    assert_eq!(r.source, "relay-local");
    // target 字段仍按 target_url 填写（host 非空）
    assert_eq!(r.target, "http://9.9.9.9:0");
    // Go 的 cacheKey 只按 target != nil 决定是否拼 target 的 URL：带「不完整 target」与不带
    // target 是两个不同的 key → 各起一个 listener，但两者都只做一跳。
    let r0 = g
        .ensure(st, None, Some(&|_k| String::new()))
        .await
        .expect("ensure0");
    assert_ne!(
        r0.proxy_server, r.proxy_server,
        "target 非 None 时 cacheKey 不同"
    );
    assert_eq!(r0.target, "");
    // 不完整 target 的第二次 ensure 复用同一个 listener
    let again = g
        .ensure(
            relay_state("127.0.0.1", 1, "socks5"),
            Some(&t),
            Some(&|_k| String::new()),
        )
        .await
        .expect("again");
    assert_eq!(again.proxy_server, r.proxy_server);
    g.close_all().await;
}
