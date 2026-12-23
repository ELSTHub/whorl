fn main() {
    println!(
        "{}",
        serde_json::to_string_pretty(whorl_server::openapi::spec()).unwrap()
    );
}
