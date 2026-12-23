fn main() {
    let target = std::env::var("TARGET").unwrap_or_default();
    println!("cargo:rustc-env=WHORL_TARGET_TRIPLE={target}");
    println!("cargo:rerun-if-env-changed=TARGET");
    tauri_build::build();
}
