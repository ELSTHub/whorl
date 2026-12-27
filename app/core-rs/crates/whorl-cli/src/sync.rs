use std::fs::File;
use std::io::{Read as _, Seek as _, Write as _};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use clap::{Args, Subcommand};
use reqwest::{Url, blocking};
use whorl_server::bundle_crypto::{MAX_BUNDLE_BYTES, MAX_BUNDLE_HEADER_BYTES, parse_header_prefix};
use whorl_server::sync::{self, Revision, Revisions};

#[derive(Clone, Debug, Subcommand)]
pub enum SyncCommand {
    /// 启动独立的回环同步服务。访问令牌来自 WHORL_SYNC_TOKEN。
    Serve {
        #[arg(long, default_value = "127.0.0.1:52802")]
        listen: SocketAddr,
        #[arg(long)]
        data_dir: PathBuf,
    },
    /// 上传加密归档，保留其他设备提交的版本。
    Push {
        #[command(flatten)]
        remote: Remote,
        file: PathBuf,
        #[arg(long)]
        parent: Option<String>,
    },
    /// 列出版本和各分支的最新版本。
    List {
        #[command(flatten)]
        remote: Remote,
    },
    /// 下载指定版本到一个新文件。
    Pull {
        #[command(flatten)]
        remote: Remote,
        version: String,
        output: PathBuf,
    },
}

#[derive(Args, Clone, Debug)]
pub struct Remote {
    collection: String,
    #[arg(long, env = "WHORL_SYNC_URL", default_value = "http://127.0.0.1:52802")]
    url: Url,
}

impl Remote {
    fn endpoint(&self, version: Option<&str>) -> Result<Url> {
        ensure!(
            sync::valid_collection(&self.collection),
            "集合名称只允许 1 至 64 个小写字母、数字或连字符"
        );
        ensure!(
            self.url.host().is_some()
                && (self.url.scheme() == "https"
                    || (self.url.scheme() == "http"
                        && self
                            .url
                            .host_str()
                            .is_some_and(whorl_server::app::is_loopback_host)))
                && self.url.username().is_empty()
                && self.url.password().is_none()
                && self.url.query().is_none()
                && self.url.fragment().is_none(),
            "同步 URL 必须使用 HTTPS 或本机回环 HTTP，且不能包含凭据、查询或片段"
        );
        let mut endpoint = self.url.clone();
        {
            let mut path = endpoint
                .path_segments_mut()
                .map_err(|()| anyhow::anyhow!("无效的同步 URL"))?;
            path.pop_if_empty()
                .extend(["v1", "collections", &self.collection, "versions"]);
            if let Some(version) = version {
                ensure!(sync::valid_revision(version), "无效的同步版本 ID");
                path.push(version);
            }
        }
        Ok(endpoint)
    }
}

pub async fn run(command: &SyncCommand) -> Result<()> {
    if let SyncCommand::Serve { listen, data_dir } = command {
        sync::serve(*listen, data_dir.clone(), sync_token()?).await?;
        return Ok(());
    }
    // The CLI sends files with a Content-Length and reads them incrementally.
    let command = command.clone();
    tokio::task::spawn_blocking(move || run_client(&command)).await?
}

fn sync_token() -> Result<String> {
    let token = std::env::var("WHORL_SYNC_TOKEN").context("请设置独立的 WHORL_SYNC_TOKEN")?;
    ensure!(
        sync::valid_token(&token),
        "WHORL_SYNC_TOKEN 必须为 32 至 512 个可见 ASCII 字符"
    );
    Ok(token)
}

fn run_client(command: &SyncCommand) -> Result<()> {
    let token = sync_token()?;
    let client = blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(30 * 60))
        .build()?;
    match command {
        SyncCommand::Serve { .. } => unreachable!("handled by the async server"),
        SyncCommand::Push {
            remote,
            file,
            parent,
        } => {
            let mut endpoint = remote.endpoint(None)?;
            if let Some(parent) = parent {
                ensure!(sync::valid_revision(parent), "无效的父版本 ID");
                endpoint.query_pairs_mut().append_pair("parent", parent);
            }
            let mut file = File::open(file).context("无法打开本地 .whorl 文件")?;
            let size = validate_file(&mut file)?;
            let response: Revision = client
                .post(endpoint)
                .bearer_auth(&token)
                .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
                .body(blocking::Body::sized(file, size))
                .send()?
                .error_for_status()?
                .json()?;
            println!("{}", serde_json::to_string_pretty(&response)?);
        }
        SyncCommand::List { remote } => {
            let response: Revisions = client
                .get(remote.endpoint(None)?)
                .bearer_auth(&token)
                .send()?
                .error_for_status()?
                .json()?;
            println!("{}", serde_json::to_string_pretty(&response)?);
        }
        SyncCommand::Pull {
            remote,
            version,
            output,
        } => {
            let response = client
                .get(remote.endpoint(Some(version))?)
                .bearer_auth(&token)
                .send()?
                .error_for_status()?;
            save_download(response, version, output)?;
        }
    }
    Ok(())
}

fn validate_file(file: &mut File) -> Result<u64> {
    let size = file.metadata()?.len();
    ensure!(size <= MAX_BUNDLE_BYTES as u64, "加密包超过 512 MiB");
    let mut prefix = Vec::with_capacity(MAX_BUNDLE_HEADER_BYTES);
    (&mut *file)
        .take(MAX_BUNDLE_HEADER_BYTES as u64)
        .read_to_end(&mut prefix)?;
    parse_header_prefix(&prefix, size as usize)?;
    file.rewind()?;
    Ok(size)
}

fn save_download(response: blocking::Response, version: &str, output: &Path) -> Result<()> {
    let parent = response
        .headers()
        .get(sync::PARENT_HEADER)
        .context("同步下载缺少父版本信息")?
        .to_str()?;
    ensure!(
        parent.is_empty() || sync::valid_revision(parent),
        "同步下载的父版本无效"
    );
    let parent = (!parent.is_empty()).then(|| parent.to_owned());
    let dir = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temporary = tempfile::NamedTempFile::new_in(dir)?;
    std::io::copy(
        &mut response.take(MAX_BUNDLE_BYTES as u64 + 1),
        &mut temporary,
    )?;
    temporary.flush()?;
    temporary.as_file_mut().rewind()?;
    validate_file(temporary.as_file_mut())?;
    let actual = sync::revision_id(parent.as_deref(), temporary.as_file_mut())?;
    ensure!(actual == version, "同步下载的内容与请求版本不匹配");
    temporary.as_file().sync_all()?;
    temporary
        .persist_noclobber(output)
        .context("无法写入目标文件。目标须尚不存在")?;
    Ok(())
}
