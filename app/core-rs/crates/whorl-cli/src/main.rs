//! whorl 二进制入口。
#![forbid(unsafe_code)]

fn main() {
    let args: Vec<String> = std::env::args_os()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let code = whorl_cli::run_main_blocking(&args);
    if code != 0 {
        std::process::exit(code);
    }
}
