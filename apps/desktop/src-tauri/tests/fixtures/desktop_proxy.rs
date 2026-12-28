#![windows_subsystem = "windows"]

// No GUI, user data or network. Only fixed test values are accepted.
fn main() {
    let endpoint = "http://127.0.0.1:19081";
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args != [format!("--proxy-server={endpoint}")]
        || std::env::var("HTTP_PROXY").as_deref() != Ok(endpoint)
        || std::env::var("HTTPS_PROXY").as_deref() != Ok(endpoint)
        || std::env::var("NODE_USE_ENV_PROXY").as_deref() != Ok("1")
        || std::env::var("NO_PROXY").as_deref() != Ok("localhost,127.0.0.1,::1,[::1],.test.local")
    {
        std::process::exit(1);
    }
    std::fs::write("receipt", b"ok").unwrap();
}
