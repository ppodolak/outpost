//! Core of outpost: configuration, credentials, sign-in, and the Inbox API
//! clients. The CLI and (later) the TUI are thin layers over this crate.

pub mod auth;
pub mod cache;
pub mod compose;
pub mod config;
pub mod creds;
pub mod demo;
pub mod error;
pub mod graphql;
pub mod link_handler;
pub mod live;
pub mod model;
pub mod ops;
pub mod paths;
pub mod platform;
pub mod public_api;
pub mod schema;
pub mod socket;
pub mod update;

pub use error::{Error, Result};

/// One HTTP client for the process: rustls, sensible timeouts, a user agent
/// that names the client so server logs can tell outpost from mobile.
/// Picks rustls' crypto provider for the whole process. Two are linked (ring,
/// and aws-lc-rs through the Inbox SDK), and rustls refuses to guess, so the
/// websocket would panic without this. Safe to call more than once.
pub fn init_tls() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

pub fn http_client() -> reqwest::Client {
    init_tls();
    reqwest::Client::builder()
        .user_agent(concat!("outpost/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .expect("TLS backend initialises")
}

#[cfg(test)]
mod tls_tests {
    /// Two rustls providers are linked; without a chosen default the socket panics.
    #[test]
    fn a_crypto_provider_is_chosen() {
        let _ = super::http_client();
        assert!(rustls::crypto::CryptoProvider::get_default().is_some());
    }
}
