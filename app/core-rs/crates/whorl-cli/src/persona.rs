use std::io::{BufReader, Write};
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail, ensure};
use tokio::time::{Instant, sleep, timeout};
use whorl_cdp::Client;
use whorl_consistency::{PersonaBaseline, PersonaHardware, PersonaObservation};
use whorl_proc::{ChildGuard, ChildSpec};

use crate::cli::PersonaCommand;

const OBSERVE: &str = include_str!("persona_capture.js");
const STARTUP_TIMEOUT: Duration = Duration::from_secs(20);
const CAPTURE_TIMEOUT: Duration = Duration::from_secs(20);

pub async fn run(command: &PersonaCommand) -> Result<()> {
    let PersonaCommand::Capture {
        chrome,
        output,
        headless,
    } = command;
    let baseline = capture(chrome, *headless).await?;
    let mut json = serde_json::to_vec_pretty(&baseline)?;
    json.push(b'\n');
    if let Some(path) = output {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut file = tempfile::NamedTempFile::new_in(parent)
            .with_context(|| format!("无法在 {} 创建临时输出文件", parent.display()))?;
        file.write_all(&json)?;
        file.persist_noclobber(path)
            .with_context(|| format!("无法写入 Persona 文件 {}", path.display()))?;
    } else {
        std::io::stdout().lock().write_all(&json)?;
    }
    Ok(())
}

pub fn load_hardware(
    path: &Path,
    os: &str,
    cpu: i64,
    memory: i64,
    screen_preset: &str,
) -> Result<PersonaHardware> {
    let file = std::fs::File::open(path)
        .with_context(|| format!("无法打开 Persona 文件 {}", path.display()))?;
    let baseline: PersonaBaseline = serde_json::from_reader(BufReader::new(file))
        .with_context(|| format!("无效的 Persona 文件 {}", path.display()))?;
    let hardware = baseline
        .hardware_for(
            os,
            whorl_proc::host_cpu_cores(),
            whorl_proc::host_memory_bytes(),
            cpu,
            memory,
        )
        .map_err(|error| anyhow!(error))?;
    baseline
        .check_screen_preset(screen_preset)
        .map_err(|error| anyhow!(error))?;
    Ok(hardware)
}

pub(crate) async fn capture(chrome: &Path, headless: bool) -> Result<PersonaBaseline> {
    let executable = chrome
        .canonicalize()
        .with_context(|| format!("找不到 Chrome 可执行文件 {}", chrome.display()))?;
    ensure!(executable.is_file(), "--chrome 必须指向 Chrome 可执行文件");
    let profile = tempfile::Builder::new()
        .prefix("whorl-persona-")
        .tempdir()?;
    let page = whorl_detectprobe::ProbePage::start().await?;
    let mut args = vec![
        format!("--user-data-dir={}", profile.path().display()),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-background-networking".into(),
        "--disable-sync".into(),
        "--no-proxy-server".into(),
    ];
    if headless {
        args.push("--headless".into());
    }
    args.push("about:blank".into());
    let mut child = ChildGuard::spawn(
        ChildSpec::new(executable.to_string_lossy(), args),
        Duration::from_secs(1),
    )
    .await?;
    let client = wait_for_browser(&mut child, profile.path()).await?;
    let collected = timeout(CAPTURE_TIMEOUT, collect(&client, &page.url, headless)).await;
    // Chrome can close the websocket before acknowledging Browser.close.
    let _close = client
        .send_with_timeout(
            None,
            "Browser.close",
            serde_json::Value::Null,
            Duration::from_secs(2),
        )
        .await;
    client.close();
    child.wait_timeout(Duration::from_secs(3)).await;
    collected.context("Chrome Persona 采集超时")?
}

async fn wait_for_browser(child: &mut ChildGuard, profile: &Path) -> Result<Client> {
    let path = profile.join("DevToolsActivePort");
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    loop {
        match tokio::fs::read_to_string(&path).await {
            Ok(address) => {
                let mut lines = address.lines();
                if let (Some(Ok(port)), Some(path)) =
                    (lines.next().map(str::parse::<u16>), lines.next())
                    && port != 0
                    && path.starts_with("/devtools/browser/")
                {
                    return timeout(
                        Duration::from_secs(5),
                        Client::connect(&format!("ws://127.0.0.1:{port}{path}")),
                    )
                    .await
                    .context("连接本机 Chrome 超时")?
                    .context("无法连接本机 Chrome");
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).context("无法读取临时 Chrome 调试端口"),
        }
        if child.wait_timeout(Duration::from_millis(75)).await {
            bail!("Chrome 在建立采集会话前退出");
        }
        if Instant::now() >= deadline {
            bail!("等待 Chrome 启动超时");
        }
    }
}

async fn collect(client: &Client, url: &str, headless: bool) -> Result<PersonaBaseline> {
    let version = client
        .send(None, "Browser.getVersion", serde_json::Value::Null)
        .await?;
    let browser = version["product"]
        .as_str()
        .context("Chrome 未返回浏览器版本")?
        .to_owned();
    let target = client.new_page(url).await?;
    let session = client.attach(&target).await?;
    let url_json = serde_json::to_string(url)?;
    let ready = format!(
        "location.href === {url_json} && document.readyState === 'complete' && isSecureContext"
    );
    while !client
        .eval(&session, &ready)
        .await?
        .as_bool()
        .unwrap_or(false)
    {
        sleep(Duration::from_millis(50)).await;
    }
    let observed: PersonaObservation =
        serde_json::from_value(client.eval(&session, OBSERVE).await?)?;
    observed.validate().map_err(|error| anyhow!(error))?;
    Ok(PersonaBaseline {
        version: PersonaBaseline::VERSION,
        os: std::env::consts::OS.to_owned(),
        browser,
        headless,
        observed,
    })
}
