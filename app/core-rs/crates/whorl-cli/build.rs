fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // The MCP browser pool and launcher exceed the Windows executable's
    // default main-thread stack in debug builds. Reserve space for that path.
    match std::env::var("CARGO_CFG_TARGET_ENV").as_deref() {
        Ok("msvc") => println!("cargo:rustc-link-arg-bin=whorl=/STACK:8388608"),
        Ok("gnu") => println!("cargo:rustc-link-arg-bin=whorl=-Wl,--stack,8388608"),
        _ => {}
    }
}
