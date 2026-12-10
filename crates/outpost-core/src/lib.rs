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
pub mod live;
pub mod model;
pub mod ops;
pub mod paths;
pub mod public_api;
pub mod schema;
pub mod socket;

pub use error::{Error, Result};

/// One HTTP client for the process: rustls, sensible timeouts, a user agent
/// that names the client so server logs can tell outpost from mobile.
pub fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(concat!("outpost/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .expect("TLS backend initialises")
}
