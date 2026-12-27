//! whorl 二进制入口。
#![forbid(unsafe_code)]

#[tokio::main]
async fn main() {
    #[cfg(feature = "server-runtime")]
    if let Ok(filter) = tracing_subscriber::EnvFilter::try_from_default_env() {
        let _ = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_writer(std::io::stderr)
            .with_ansi(false)
            .try_init();
    }
    let args: Vec<String> = std::env::args_os()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let code = whorl_cli::run_main(&args).await;
    if code != 0 {
        std::process::exit(code);
    }
}
