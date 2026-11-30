//! HTTP downloads: an agent with bounded waits that goes through the environment's proxy (never for this machine
//! itself), and its errors as `io::Error`s. Chrome's download (`cdp::chrome`) and the renderers'
//! (`services::renderers`) share it.
use std::io;
use std::time::Duration;

/// HTTP for `url` with bounded waits, through `$HTTPS_PROXY` and the like when they are set; never for this machine
/// itself (`127.0.0.1`, `localhost`, `[::1]`: a local server is reached directly).
pub fn agent(url: &str) -> ureq::Agent {
    let local = loopback(url);
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60))
        .try_proxy_from_env(!local)
        .build()
}

/// Whether `url` names this machine itself.
pub fn loopback(url: &str) -> bool {
    let host = url.split("://").nth(1).unwrap_or("").split(['/', ':']).next().unwrap_or("");
    matches!(host, "127.0.0.1" | "localhost" | "[")
}

/// A `ureq` error as an `io::Error`, its text kept.
pub fn io(e: ureq::Error) -> io::Error {
    io::Error::other(e.to_string())
}
