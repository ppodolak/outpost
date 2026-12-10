/// Errors carry the exit code the CLI reports (ADR-0011).
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// No usable session: never signed in, refresh token rejected, or the
    /// server refused the token.
    #[error("{0}")]
    NotSignedIn(String),
    #[error(
        "the OIDC client was rejected (invalid_client): check client_id; a confidential client \
         also needs its secret (OUTPOST_CLIENT_SECRET, client_secret_command, or `outpost login --secret`)"
    )]
    InvalidClient,
    #[error("network error: {0}")]
    Network(String),
    #[error("{0}")]
    Config(String),
    /// Unknown or ambiguous target (channel, ticket, message).
    #[error("{0}")]
    NotFound(String),
    #[error("server error: {0}")]
    Server(String),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    pub fn not_signed_in(profile: &str) -> Self {
        Error::NotSignedIn(format!(
            "not signed in to profile `{profile}`; run `outpost login`"
        ))
    }

    pub fn exit_code(&self) -> i32 {
        match self {
            Error::NotSignedIn(_) | Error::InvalidClient => 3,
            Error::Network(_) => 6,
            Error::NotFound(_) => 4,
            Error::Config(_) | Error::Server(_) | Error::Other(_) => 1,
        }
    }
}

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        let host = e
            .url()
            .and_then(|u| u.host_str())
            .unwrap_or("the server")
            .to_owned();
        if e.is_decode() {
            Error::Server(format!("unexpected response: {e}"))
        } else if e.is_timeout() {
            Error::Network(format!(
                "{host} did not answer in time; check your connection"
            ))
        } else if e.is_connect() {
            Error::Network(format!("cannot reach {host}; are you offline?"))
        } else {
            Error::Network(e.to_string())
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Other(e.into())
    }
}
