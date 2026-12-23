//! whorl 二进制入口。
#![forbid(unsafe_code)]

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args_os()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let code = whorl_cli::run_main(&args).await;
    if code != 0 {
        std::process::exit(code);
    }
}
