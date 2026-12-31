//! 二进制级集成测试：用真实 `whorl` 可执行文件 + 独立临时 WHORL_HOME 跑各子命令。
//! 不依赖真实内核或网络；apikey/list/create/fingerprint/explain/kernel list/detectprobe 全覆盖。

use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;
use whorl_cli::cli::VERSION;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_whorl")
}

fn run_in(home: &Path, args: &[&str]) -> Output {
    Command::new(bin())
        .args(args)
        .env("WHORL_HOME", home)
        .env_remove("WHORL_KERNEL_DIR")
        .output()
        .expect("启动 whorl 二进制失败")
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

/// 显式钉死"本机没有内核"的调用：把二进制拷到仓库外的临时目录再跑。
///
/// `resolve_kernel` 会从**二进制所在目录**与工作目录向上找 `vendor/*/chrome.exe`；
/// 直接跑仓库里的测试二进制时总能命中仓库根的 vendor/，所以这里换一个
/// 不在仓库祖先链上的 exe 副本，并让 WHORL_KERNEL / WHORL_KERNEL_DIR 指向
/// 不存在的路径，`<home>/kernel` 也是空的 → 解析结果为空路径。
fn run_in_without_kernel(home: &Path, args: &[&str]) -> Output {
    let iso_dir = home.join("iso-bin");
    std::fs::create_dir_all(&iso_dir).unwrap();
    let iso = iso_dir.join(if cfg!(windows) { "whorl.exe" } else { "whorl" });
    if !iso.exists() {
        std::fs::copy(bin(), &iso).expect("copy whorl binary");
    }
    let mut attempts = 0;
    loop {
        let mut cmd = Command::new(&iso);
        cmd.args(args)
            .current_dir(home)
            .env("WHORL_HOME", home)
            .env("WHORL_KERNEL", home.join("definitely-missing-kernel.exe"))
            .env("WHORL_KERNEL_DIR", home.join("missing-kernel-dir"))
            .env_remove("PLAYWRIGHT_BROWSERS_PATH");
        #[cfg(unix)]
        cmd.env("HOME", home);
        match cmd.output() {
            Ok(out) => return out,
            Err(err) if err.kind() == std::io::ErrorKind::ExecutableFileBusy && attempts < 20 => {
                attempts += 1;
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(err) => panic!("启动 whorl 二进制失败: {err:?}"),
        }
    }
}

fn ok_json(o: &Output) -> Value {
    assert!(
        o.status.success(),
        "命令失败 code={:?}\nstdout={}\nstderr={}",
        o.status.code(),
        stdout(o),
        stderr(o)
    );
    serde_json::from_str(&stdout(o)).expect("stdout 应为纯 JSON")
}

#[test]
fn version_help_and_errors_top_level() {
    let tmp = tempfile::tempdir().unwrap();
    for alias in ["version", "-v", "--version"] {
        let o = run_in(tmp.path(), &[alias]);
        assert_eq!(o.status.code(), Some(0));
        assert_eq!(stdout(&o), format!("whorl {VERSION}\n"));
        assert!(stderr(&o).is_empty());
    }
    for alias in ["help", "-h", "--help"] {
        let o = run_in(tmp.path(), &[alias]);
        assert_eq!(o.status.code(), Some(0));
        assert!(stdout(&o).is_empty());
        let err = stderr(&o);
        assert!(err.starts_with(&format!(
            "whorl {VERSION} —— 指纹浏览器环境管理器\n\n用法: whorl <命令> [参数]\n"
        )));
        assert!(err.contains("统一可执行文件 Whorl 默认进入桌面模式"));
        assert!(err.contains("Whorl CLI <命令> [参数]"));
        assert!(err.contains("WHORL_KERNEL_DIR 内核目录（含 chrome 或 <版本>/chrome），次高"));
    }
    let o = run_in(tmp.path(), &[]);
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(stderr(&o), {
        let mut s = format!("whorl {VERSION} —— 指纹浏览器环境管理器");
        let full = stderr(&run_in(tmp.path(), &["--help"]));
        assert!(full.contains(&s));
        s = full;
        s
    });
    let o = run_in(tmp.path(), &["bogus"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(stderr(&o).starts_with(&format!(
        "未知子命令: bogus\n\nwhorl {VERSION} —— 指纹浏览器环境管理器"
    )));
    assert!(stdout(&o).is_empty());
}

#[test]
fn kernel_help_errors_and_manifest_list() {
    let tmp = tempfile::tempdir().unwrap();
    let o = run_in(tmp.path(), &["kernel", "help"]);
    assert_eq!(o.status.code(), Some(0));
    assert!(stdout(&o).starts_with("whorl kernel —— 内核定位与安装\n"));
    assert!(stdout(&o).contains("--force     已存在则覆盖"));
    let o = run_in(tmp.path(), &["kernel"]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(
        stderr(&o),
        "错误: 用法: whorl kernel <path|list|install|brand-patch> [...]\n"
    );
    let o = run_in(tmp.path(), &["kernel", "bogus"]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(
        stderr(&o),
        "错误: 未知的 kernel 子命令: bogus（可用 path/list/install/brand-patch）\n"
    );
    let o = run_in(tmp.path(), &["kernel", "list"]);
    assert_eq!(o.status.code(), Some(0));
    let out = stdout(&o);
    assert!(out.starts_with(
        "版本               大小         目录名                                            "
    ));
    let def_ver = whorl_kernel::default_version();
    assert!(out.contains(def_ver));
    assert!(out.contains(&format!("安装：whorl kernel install {def_ver}")));
    // 清单行数 = 表头 + 本平台条目 + 空行 + 安装提示。
    let entries = whorl_kernel::entries().len();
    assert_eq!(out.lines().count(), entries + 3);
}

#[test]
fn kernel_path_honours_env_file() {
    let tmp = tempfile::tempdir().unwrap();
    let fake = tmp.path().join("fake-chrome.exe");
    std::fs::write(&fake, b"MZ").unwrap();
    let o = Command::new(bin())
        .args(["kernel", "path"])
        .env("WHORL_HOME", tmp.path())
        .env("WHORL_KERNEL", &fake)
        .output()
        .unwrap();
    assert!(o.status.success(), "stderr={}", stderr(&o));
    let got = stdout(&o);
    assert_eq!(got.trim_end(), fake.to_string_lossy());
    assert!(stderr(&o).is_empty());
}

#[test]
fn serve_prints_key_only_when_requested() {
    let tmp = tempfile::tempdir().unwrap();
    let key = stdout(&run_in(tmp.path(), &["apikey"]));
    let key = key.trim();
    assert!(key.starts_with("whorl_"));
    // 非回环地址在启动信息输出后被拒绝，避免真的开端口或等待服务退出。
    let mut args = vec!["serve", "--addr", "0.0.0.0:52800"];
    let default = run_in(tmp.path(), &args);
    assert!(!default.status.success());
    assert!(stdout(&default).contains("whorl serve"));
    assert!(!stdout(&default).contains(key));
    assert!(!stderr(&default).contains(key));
    args.push("--print-key");
    let explicit = run_in(tmp.path(), &args);
    assert_eq!(stdout(&explicit).matches(key).count(), 1);
}

#[test]
fn apikey_home_generate_reset_and_json() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("isolated-home");
    let h = home.to_string_lossy().into_owned();
    let o = run_in(tmp.path(), &["apikey", "--home", &h]);
    assert!(o.status.success(), "stderr={}", stderr(&o));
    let key1 = stdout(&o).trim().to_string();
    assert!(key1.starts_with("whorl_"), "key={key1}");
    assert_eq!(key1.len(), 6 + 48);
    assert!(stderr(&o).is_empty());
    // 不带 --home 时读 WHORL_HOME 指向的默认目录——此处仍是 tmp.path()，不应与 isolated-home 相同。
    let o = run_in(tmp.path(), &["apikey"]);
    assert!(o.status.success());
    let other = stdout(&o).trim().to_string();
    assert_ne!(key1, other, "两个 home 不应共享 key");
    // 同一 home 幂等。
    let o = run_in(tmp.path(), &["apikey", "--home", &h]);
    assert_eq!(stdout(&o).trim(), key1);
    // Windows 上密钥由 DPAPI 保护（main-store.key.dpapi），磁盘上不留 32 字节明文；
    // 其余平台仍是明文 main-store.key。
    #[cfg(windows)]
    {
        assert!(home.join("main-store.key.dpapi").is_file());
        assert!(
            !home.join("main-store.key").exists(),
            "DPAPI 保护后不应残留明文密钥文件"
        );
    }
    #[cfg(not(windows))]
    {
        assert!(home.join("main-store.key").is_file());
        assert_eq!(
            std::fs::metadata(home.join("main-store.key"))
                .unwrap()
                .len(),
            32
        );
    }
    // --json 输出 {"value": key}。
    let v = ok_json(&run_in(tmp.path(), &["apikey", "--home", &h, "--json"]));
    assert_eq!(v["value"], key1);
    // --reset 旧 key 失效。
    let o = run_in(tmp.path(), &["apikey", "--home", &h, "--reset", "--json"]);
    let v = ok_json(&o);
    let key2 = v["value"].as_str().unwrap();
    assert!(key2.starts_with("whorl_") && key2.len() == 54 && key2 != key1);
    let o = run_in(tmp.path(), &["apikey", "--home", &h]);
    assert_eq!(stdout(&o).trim(), key2);
}

#[test]
fn create_list_fingerprint_roundtrip() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    // 空库提示。
    let o = run_in(home, &["list"]);
    assert!(o.status.success());
    assert_eq!(
        stdout(&o),
        "（没有任何环境，用 `whorl create --name 测试 --os windows --count 3` 创建）\n"
    );
    let v = ok_json(&run_in(
        home,
        &[
            "create", "--name", "alpha", "--os", "windows", "--count", "3", "--seed", "424242",
            "--json",
        ],
    ));
    let items = v.as_array().expect("create --json 为数组");
    assert_eq!(items.len(), 3);
    assert_eq!(items[0]["seq"], 1);
    assert_eq!(items[2]["seq"], 3);
    assert_eq!(items[0]["name"], "alpha 1");
    assert_eq!(items[1]["name"], "alpha 2");
    assert_eq!(items[0]["seed"], 424242);
    assert_eq!(items[1]["seed"], 424243);
    assert_eq!(items[2]["seed"], 424244);
    let id1 = items[0]["id"].as_str().unwrap().to_string();
    assert!(
        id1.starts_with("win_") && id1.ends_with("_0001"),
        "id={id1}"
    );
    // list 文本表。
    let o = run_in(home, &["list"]);
    assert!(o.status.success());
    let text = stdout(&o);
    assert!(text.starts_with("#   ID                       名称         系统       核数     内存       时区                     语言        状态\n"));
    assert!(text.contains("------------------------------------------------------------------------------------------------------------------------\n"));
    assert!(text.contains("alpha 1"));
    assert!(text.contains("idle"));
    assert!(text.ends_with("\n共 3 个环境\n"));
    // list --json。
    let v = ok_json(&run_in(home, &["list", "--json"]));
    assert_eq!(v["total"], 3);
    assert_eq!(v["items"].as_array().unwrap().len(), 3);
    // 空 WWPROXY 状态：手动清目标字段不适用；只核对 idle。
    // fingerprint：按 seq、按 id、按唯一前缀等价。
    let by_seq = ok_json(&run_in(home, &["fingerprint", "1", "--json"]));
    let by_id = ok_json(&run_in(home, &["fingerprint", &id1, "--json"]));
    let prefix = &id1[..id1.len() - 1];
    let by_prefix = ok_json(&run_in(home, &["fingerprint", prefix, "--json"]));
    assert_eq!(by_seq["window"]["id"], id1);
    assert_eq!(by_id["window"]["id"], id1);
    assert_eq!(by_prefix["window"]["id"], id1);
    for k in [
        "argsCore",
        "argsNoProxy",
        "env",
        "expected",
        "fingerprint",
        "network",
        "problems",
        "proxy",
        "window",
    ] {
        assert!(by_seq.get(k).is_some(), "fingerprint JSON 缺键 {k}");
    }
    assert!(
        by_seq["problems"].is_null(),
        "无矛盾时 problems 必须为 null（Go nil slice）"
    );
    assert!(by_seq["proxy"].is_null(), "未绑定代理时 proxy 为 null");
    assert!(by_seq["argsCore"].as_array().unwrap().len() >= 18);
    assert!(
        by_seq["argsCore"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a.as_str().is_some_and(|s| {
                s.starts_with("--user-data-dir=")
                    && s.ends_with(&format!("{sep}{id1}", sep = std::path::MAIN_SEPARATOR))
            })),
        "argsCore 应带 profile_dir 归一后的 --user-data-dir: {by_seq}"
    );
    assert_eq!(by_seq["expected"]["Timezone"], by_seq["window"]["timezone"]);
    assert_eq!(by_seq["fingerprint"]["seed"], 424242);
    // 文本版按 seed 派生值走 ExpectedFor。
    let o = run_in(home, &["fingerprint", "1"]);
    assert!(o.status.success());
    let fp_text = stdout(&o);
    assert!(fp_text.starts_with(&format!(
        "=== 环境 {id1}（#1 alpha 1）===\n\n种子          424242\n"
    )));
    assert!(fp_text.contains("=== 启动参数（"));
    assert!(fp_text.contains("=== 参数说明（标注是否实测生效）===\n"));
    assert!(fp_text.contains("=== 环境变量 ===\n"));
    assert!(fp_text.contains("=== 网络链路 ===\n"));
    assert!(fp_text.contains("  fingerprint=424242"));
    assert!(
        !fp_text.contains("--fingerprint=424242                       ✓"),
        "Arg.String 不带 -- 前缀"
    );
    // 多匹配与不存在。
    let o = run_in(home, &["fingerprint", "win_"]);
    assert_eq!(o.status.code(), Some(1));
    let err = stderr(&o);
    assert!(
        err.starts_with("错误: id 前缀 \"win_\" 匹配到多个: win_"),
        "err={err}"
    );
    let o = run_in(home, &["fingerprint", "nope"]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(stderr(&o), "错误: 找不到窗口 \"nope\"\n");
    let o = run_in(home, &["fingerprint"]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(stderr(&o), "错误: 请给出窗口 id（用 whorl list 查看）\n");
}

#[test]
fn create_validation_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let o = run_in(home, &["create", "--os", "solaris"]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(stderr(&o), "错误: --os 必须是 windows|macos|linux\n");
    for bad in ["0", "201", "-1"] {
        let o = run_in(home, &["create", "--count", bad]);
        assert_eq!(o.status.code(), Some(1), "count={bad}");
        assert_eq!(stderr(&o), "错误: --count 必须在 1..200\n");
    }
    let o = run_in(home, &["create", "--name", ""]);
    assert_eq!(o.status.code(), Some(1));
    assert!(
        stderr(&o).starts_with("错误: 第 1 个环境校验失败: "),
        "err={}",
        stderr(&o)
    );
    // 参数错误：未知 flag / 非数字。
    let o = run_in(home, &["create", "--bogus"]);
    assert_eq!(o.status.code(), Some(2));
    let o = run_in(home, &["create", "--count", "abc"]);
    assert_eq!(o.status.code(), Some(2));
}

#[test]
fn create_human_and_manual_fields_drive_fingerprint() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let o = run_in(
        home,
        &[
            "create",
            "--name",
            "mix",
            "--os",
            "macos",
            "--count",
            "2",
            "--seed",
            "777",
            "--lang",
            "zh-CN",
            "--timezone",
            "Asia/Shanghai",
        ],
    );
    assert!(o.status.success(), "stderr={}", stderr(&o));
    let text = stdout(&o);
    assert!(text.starts_with("已创建 2 个环境：\n\n"));
    assert!(text.contains("名称=mix 1 系统=macos 平台=MacIntel"));
    assert!(text.contains("时区=Asia/Shanghai 语言=zh-CN"));
    assert!(text.contains("时区对齐: 代理未检测，保持 Asia/Shanghai（检测后会自动对齐）"));
    assert!(text.ends_with(&format!("\n数据目录: {}\n", home.display())));
    // 手工值被 fingerprint 采用，并标注来源。
    let v = ok_json(&run_in(home, &["fingerprint", "1", "--json"]));
    assert_eq!(v["expected"]["Timezone"], "Asia/Shanghai");
    assert_eq!(v["expected"]["Locale"], "zh-CN");
    assert_eq!(v["expected"]["TZOffset"], -480);
    assert_eq!(v["window"]["timezoneManual"], true);
    assert_eq!(v["window"]["languageManual"], true);
    let o = run_in(home, &["fingerprint", "1"]);
    let fp_text = stdout(&o);
    assert!(
        fp_text.contains("Asia/Shanghai / zh-CN"),
        "显式时区/语言未生效:\n{fp_text}"
    );
    if fp_text.contains("时区 / 语言") {
        let line = fp_text
            .lines()
            .find(|l| l.trim_start().starts_with("时区 / 语言"))
            .unwrap();
        assert!(
            !line.contains(&format!(
                "{} / {}",
                v["fingerprint"]["timezone"].as_str().unwrap(),
                v["fingerprint"]["locale"].as_str().unwrap()
            )),
            "时区/语言行不应包含 seed 派生值: {line}"
        );
    }
}

#[test]
fn inject_subcommand_is_removed() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    assert!(
        run_in(home, &["create", "--seed", "42", "--json"])
            .status
            .success()
    );
    for argv in [
        &["inject", "1"][..],
        &["inject", "1", "--preview"][..],
        &["open", "--compat", "1"][..],
    ] {
        let o = run_in(home, argv);
        assert_eq!(o.status.code(), Some(2), "argv={argv:?}");
        assert!(stdout(&o).is_empty(), "argv={argv:?}");
    }
}

#[test]
fn explain_table_and_live_filter() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let o = run_in(home, &["explain"]);
    assert!(o.status.success());
    let all = stdout(&o);
    assert!(all.starts_with("flag                                   状态           说明\n"));
    assert!(all.contains("------------------------------------------------------------------------------------------------------------------------\n"));
    assert!(all.contains("--accept-lang                          ✓ 生效        "));
    assert!(all.contains("--fingerprint-locale"));
    assert!(all.ends_with(&format!("\n共 {} 条\n", whorl_kernel::explain_all().len())));
    let o = run_in(home, &["explain", "--live"]);
    let live = stdout(&o);
    assert!(!live.contains("✗ 非本 flavor"));
    let all_n: usize = all
        .lines()
        .find_map(|l| l.strip_prefix("共 "))
        .and_then(|s| s.strip_suffix(" 条"))
        .unwrap()
        .parse()
        .unwrap();
    let live_n: usize = live
        .lines()
        .find_map(|l| l.strip_prefix("共 "))
        .and_then(|s| s.strip_suffix(" 条"))
        .unwrap()
        .parse()
        .unwrap();
    assert!(live_n > 0 && live_n <= all_n, "live={live_n} all={all_n}");
    let o = run_in(home, &["explain", "--flavor", "aliasmode-chromium"]);
    assert!(o.status.success());
    let aliasmode = stdout(&o);
    assert!(aliasmode.contains("--fingerprint-locale"));
    let o = run_in(home, &["explain", "--flavor", "stock"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("未知内核 flavor"));
    let o = run_in(home, &["explain", "--flavor", "adryfish"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("未知内核 flavor"));
}

#[test]
fn check_prints_all_sections_and_returns_match() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let o = Command::new(bin())
        .args(["check"])
        .env("WHORL_HOME", home)
        .env("WHORL_KERNEL", home.join("definitely-missing-kernel.exe"))
        .env("WHORL_KERNEL_DIR", home.join("missing-kernel-dir"))
        .output()
        .unwrap();
    let out = stdout(&o);
    assert!(out.starts_with(&format!("whorl {VERSION} 自检\n\n内核:\n")));
    for section in [
        "内核:",
        "\n数据目录:",
        "\n依赖:",
        "\nCDP / 运行态:",
        "\n结果: ",
    ] {
        assert!(out.contains(section), "缺章节 {section}:\n{out}");
    }
    assert!(
        out.contains("  [ OK ] home                   "),
        "home 行:\n{out}"
    );
    assert!(out.contains("[ OK ] 可写 . "), "{out}");
    assert!(out.contains("[ OK ] 可写 profiles"), "{out}");
    assert!(out.contains("[ OK ] 可写 logs"), "{out}");
    assert!(
        out.contains("store 内容               windows=0 proxies=0 groups=0 seq=0"),
        "{out}"
    );
    assert!(out.contains("[ OK ] CPU                    "), "{out}");
    #[cfg(windows)]
    assert!(out.contains("[ OK ] 有头模式              "), "{out}");
    assert!(out.contains(" cpu 核") || out.contains(" 核"), "{out}");
    // 若本机确实没有内核：fail=1 → 退出 1，且错误文案带计数；有内核则退出 0。
    let n: i64 = out
        .lines()
        .find_map(|l| l.strip_prefix("结果: "))
        .and_then(|s| s.strip_suffix(" 项失败"))
        .unwrap()
        .parse()
        .unwrap();
    if n > 0 {
        assert_eq!(o.status.code(), Some(1));
        assert_eq!(
            stderr(&o).lines().last().unwrap(),
            &format!("错误: {n} 项自检失败")
        );
    } else {
        assert_eq!(o.status.code(), Some(0));
    }
}

#[test]
fn error_and_pending_paths() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    assert!(
        run_in(home, &["create", "--seed", "1", "--json"])
            .status
            .success()
    );
    // verify/close 对不存在窗口的错误与 Go 一致。
    let o = run_in(home, &["verify", "--json", "nope"]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(stderr(&o), "错误: 找不到窗口 \"nope\"\n");
    let o = run_in(home, &["close", "nope"]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(stderr(&o), "错误: 找不到窗口 \"nope\"\n");
    // close 有窗口但未运行：launcher 文案透传。
    let o = run_in(home, &["close", "1"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).starts_with("错误: 窗口 "), "err={}", stderr(&o));
    assert!(stderr(&o).contains("未在运行"), "err={}", stderr(&o));
    // close --all 无运行实例：0。
    let o = run_in(home, &["close", "--all"]);
    assert!(o.status.success());
    assert_eq!(stdout(&o), "没有运行中的实例\n");
    // --detach 已交付：不再报"待接"。这里显式钉死"无内核环境"（WHORL_KERNEL /
    // WHORL_KERNEL_DIR 指向不存在的路径）：与前台 open 一样在启动阶段失败；
    // 只钉"不是待接、也不是成功"，不锁具体错误文案。
    let o = run_in_without_kernel(home, &["open", "1", "--detach"]);
    assert_ne!(o.status.code(), Some(0), "无内核环境不应启动成功");
    assert!(
        !stderr(&o).contains("待接"),
        "detach 已实现，不应再报待接: err={}",
        stderr(&o)
    );
    assert_eq!(
        stderr(&run_in(home, &["open", "nope", "--detach"])),
        "错误: 找不到窗口 \"nope\"\n"
    );
    // kernel install 已接真实 whorl_kernel::install：未知版本在本地清单校验就失败（不联网）。
    let o = run_in(
        home,
        &[
            "kernel",
            "install",
            "999.0.0.0",
            "--root",
            "D:/nonexistent-root",
        ],
    );
    assert_eq!(o.status.code(), Some(1));
    assert!(stdout(&o).starts_with("安装内核 999.0.0.0 → D:/nonexistent-root\n"));
    assert!(
        stderr(&o).starts_with("错误: 清单里没有版本"),
        "err={}",
        stderr(&o)
    );
    // serve --ui 不存在：启动前失败。
    let o = run_in(home, &["serve", "--ui", "Z:/definitely/not/a/dir"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("--ui 目录不可用"), "err={}", stderr(&o));
    // serve 非回环地址：whorl-server 拒绝。
    let o = run_in(home, &["serve", "--addr", "0.0.0.0:52800"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("回环"), "err={}", stderr(&o));
}

#[test]
fn detectprobe_passthrough_keeps_child_exit_code() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let o = run_in(home, &["detectprobe", "--help"]);
    assert_eq!(o.status.code(), Some(0));
    // whorl-detectprobe 自己的契约：--help 写 stderr 且退出 0（Go fs.Usage 同形）。
    let out = stderr(&o);
    assert!(
        out.starts_with("detectprobe 0.1.0 —— 独立检测自评探针"),
        "stderr={out}"
    );
    assert!(out.contains("--port"));
    assert!(stdout(&o).is_empty());
    let o = run_in(home, &["detectprobe"]);
    assert_eq!(
        o.status.code(),
        Some(2),
        "无参数应返回子工具的错误码 2；stderr={}",
        stderr(&o)
    );
    // 用法错误文案由 whorl-detectprobe 自己输出（它也会写 "错误: ..." + usage）；
    // 外层不得再包一层 "错误: 错误: ..."。
    assert_eq!(
        stderr(&o).matches("错误: ").count(),
        1,
        "stderr={}",
        stderr(&o)
    );
    let o = run_in(home, &["detectprobe", "--bogus"]);
    assert_ne!(o.status.code(), Some(0));
    assert!(!stderr(&o).contains("待接"));
}

#[test]
fn cli_open_and_verify_fail_closed_on_missing_proxy_and_relay_error() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let created = ok_json(&run_in(
        home,
        &[
            "create",
            "--name",
            "failclosed",
            "--os",
            "windows",
            "--count",
            "1",
            "--seed",
            "7",
            "--json",
        ],
    ));
    let id = created[0]["id"].as_str().expect("id").to_string();

    let st = whorl_store::Store::open(home).expect("open store");
    st.patch_window(&id, |w| w.proxy_id = "px_missing_cli".to_string())
        .expect("patch proxy_id");

    for args in [
        vec!["open", id.as_str(), "--detach"],
        vec!["verify", id.as_str(), "--timeout", "3s"],
    ] {
        let o = run_in_without_kernel(home, &args);
        assert_eq!(
            o.status.code(),
            Some(1),
            "args={args:?} stderr={}",
            stderr(&o)
        );
        assert!(
            stderr(&o).contains("窗口绑定的代理不存在: px_missing_cli"),
            "args={args:?} stderr={}",
            stderr(&o)
        );
    }

    // 悬空 proxyId 清掉，切到 relay 模式但 relay 无 host/port → 同样拒绝启动。
    st.patch_window(&id, |w| w.proxy_id.clear())
        .expect("clear proxy_id");
    st.put_network(whorl_model::NetworkState {
        mode: whorl_model::network::RELAY.to_string(),
        relay: whorl_model::Relay {
            host: String::new(),
            port: 0,
            protocol: "socks5".to_string(),
            ..whorl_model::Relay::default()
        },
        updated_at: String::new(),
    })
    .expect("put_network");
    for args in [
        vec!["open", id.as_str(), "--detach"],
        vec!["verify", id.as_str(), "--timeout", "3s"],
    ] {
        let o = run_in_without_kernel(home, &args);
        assert_eq!(
            o.status.code(),
            Some(1),
            "args={args:?} stderr={}",
            stderr(&o)
        );
        assert!(
            stderr(&o).contains("网络链路未就绪，拒绝启动以防泄露真实 IP"),
            "args={args:?} stderr={}",
            stderr(&o)
        );
    }
}

#[test]
fn fingerprint_ignored_fields_and_check_similarity_warnings() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let mut created: Vec<Value> = Vec::new();
    for _ in 0..2 {
        let arr = ok_json(&run_in(
            home,
            &["create", "--name", "sim", "--seed", "880303", "--json"],
        ));
        for v in arr.as_array().unwrap() {
            created.push(v.clone());
        }
    }
    assert_eq!(created.len(), 2);
    let id1 = created[0]["id"].as_str().unwrap().to_string();

    let st = whorl_store::Store::open(home).expect("open store");
    st.patch_window(&id1, |w| {
        w.user_agent = "Custom UA/1.0".into();
        w.user_agent_manual = true;
        w.brand = "Edge".into();
    })
    .expect("patch manual fields");

    let o = run_in(home, &["fingerprint", "1"]);
    assert!(o.status.success(), "{}", stderr(&o));
    let text = stdout(&o);
    assert!(
        text.contains("内核忽略字段告警:"),
        "缺忽略字段小节:\n{text}"
    );
    assert!(text.contains("userAgent"), "缺 userAgent 告警:\n{text}");
    assert!(text.contains("brand"), "缺 brand 告警:\n{text}");

    let v = ok_json(&run_in(home, &["fingerprint", "1", "--json"]));
    let ignored = v["ignoredFields"].as_array().expect("ignoredFields array");
    assert!(
        ignored
            .iter()
            .any(|s| s.as_str().unwrap_or("").contains("userAgent"))
    );
    assert!(
        ignored
            .iter()
            .any(|s| s.as_str().unwrap_or("").contains("brand"))
    );

    let clean = ok_json(&run_in(home, &["fingerprint", "2", "--json"]));
    assert_eq!(clean["ignoredFields"], serde_json::json!([]));

    let chk = run_in_without_kernel(home, &["check"]);
    let chk_out = stdout(&chk);
    assert!(
        chk_out.contains("[WARN] 指纹相似度"),
        "缺指纹相似度告警:\n{chk_out}"
    );
    assert!(
        chk_out.contains("same_seed=true"),
        "告警未含 same_seed=true:\n{chk_out}"
    );

    st.patch_window(&id1, |w| {
        w.seed = 123456;
        w.user_agent_manual = false;
        w.brand = "Chrome".into();
        w.max_touch_points = whorl_fpgen::generate("windows", 123456).max_touch_points;
        w.max_touch_points_set = false;
        w.timezone = "Asia/Tokyo".into();
        w.language_view = "ja-JP".into();
        w.device_cpu = 8;
        w.web_rtc = "webRtcDisabled".into();
    })
    .expect("patch clean");
    let clean2 = ok_json(&run_in(home, &["fingerprint", "1", "--json"]));
    assert_eq!(clean2["ignoredFields"], serde_json::json!([]));
    let chk2 = run_in_without_kernel(home, &["check"]);
    let chk2_out = stdout(&chk2);
    assert!(
        !chk2_out.contains("[WARN] 指纹相似度"),
        "清除同 seed 后不应报相似度 WARN:\n{chk2_out}"
    );
}

#[test]
fn create_without_seed_uses_natural_window_dims() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let created = ok_json(&run_in(
        home,
        &["create", "--name", "nat", "--count", "6", "--json"],
    ));
    let mut dims = std::collections::HashSet::new();
    for item in created.as_array().unwrap() {
        let seed = item["seed"].as_i64().unwrap();
        let w = item["windowWidth"].as_i64().unwrap();
        let h = item["windowHeight"].as_i64().unwrap();
        let fp = whorl_fpgen::generate("windows", seed);
        let (nw, nh) = whorl_fpgen::natural_window_dims(
            seed,
            fp.screen_width,
            fp.screen_height,
            fp.avail_height,
        );
        assert_eq!((w, h), (nw, nh), "非显式 seed 应使用自然窗宽");
        dims.insert((w, h));
    }
    assert!(
        dims.len() > 1,
        "多窗口自然窗宽不应全部为 1280x800: {dims:?}"
    );
}
