//! `detectprobe` 命令行入口：`main_with_args(args)` 即 Go `run(args, stdout, stderr) int`。

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("sites") => whorl_detectprobe::sites_cli::main_with_args(&args[1..]),
        _ => whorl_detectprobe::cli::main_with_args(&args),
    };
    std::process::exit(code);
}
