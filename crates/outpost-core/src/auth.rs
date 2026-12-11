//! Sign-in against the authentik native client (ADR-0004): authorization code
//! with PKCE and a loopback redirect, device-code fallback, refresh, revoke.
//! Every endpoint comes from OIDC discovery.

use std::collections::HashMap;
use std::process::Stdio;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use reqwest::Url;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use crate::config::Resolved;
use crate::creds::{self, Tokens};
use crate::{Error, Result};

const SCOPES: &str = "openid email profile offline_access";
const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);
/// Refresh this long before the access token expires.
const REFRESH_SKEW: u64 = 60;

#[derive(Debug, Deserialize)]
pub struct Discovery {
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub device_authorization_endpoint: Option<String>,
    pub revocation_endpoint: Option<String>,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: Option<u64>,
    id_token: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OAuthError {
    error: String,
    error_description: Option<String>,
}

#[derive(Deserialize)]
struct DeviceAuthorization {
    device_code: String,
    user_code: String,
    verification_uri: String,
    verification_uri_complete: Option<String>,
    expires_in: u64,
    interval: Option<u64>,
}

pub struct Oidc {
    http: reqwest::Client,
    profile: String,
    disc: Discovery,
    client_id: String,
    /// `None` for a public client (PKCE only), as Inbox's mobile client is set up.
    client_secret: Option<String>,
}

/// HTTPS everywhere except a local development issuer.
fn ensure_secure(url: &str) -> Result<()> {
    let ok = url.starts_with("https://")
        || url.starts_with("http://localhost")
        || url.starts_with("http://127.0.0.1");
    if ok {
        Ok(())
    } else {
        Err(Error::Config(format!(
            "refusing to send credentials to non-HTTPS URL {url}"
        )))
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn random_token(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).expect("OS random number generator");
    URL_SAFE_NO_PAD.encode(buf)
}

fn pkce_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// Email from the ID token, for display only. The token came straight from
/// the token endpoint over TLS; Inbox verifies the access token itself.
fn email_from_id_token(id_token: &str) -> Option<String> {
    let payload = URL_SAFE_NO_PAD.decode(id_token.split('.').nth(1)?).ok()?;
    let claims: serde_json::Value = serde_json::from_slice(&payload).ok()?;
    claims.get("email")?.as_str().map(str::to_owned)
}

fn map_oauth_error(profile: &str, e: OAuthError) -> Error {
    match e.error.as_str() {
        "invalid_client" | "unauthorized_client" => Error::InvalidClient,
        "invalid_grant" => Error::not_signed_in(profile),
        _ => Error::Server(match e.error_description {
            Some(d) => format!("{}: {d}", e.error),
            None => e.error,
        }),
    }
}

/// Client secret, first match wins: env var, `client_secret_command`, keyring.
pub async fn client_secret(resolved: &Resolved) -> Result<Option<String>> {
    if let Some(s) = std::env::var("OUTPOST_CLIENT_SECRET")
        .ok()
        .filter(|s| !s.is_empty())
    {
        return Ok(Some(s));
    }
    if let Some(argv) = &resolved.profile.client_secret_command {
        let (program, args) = argv
            .split_first()
            .ok_or_else(|| Error::Config("client_secret_command is empty".into()))?;
        let out = tokio::process::Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::inherit())
            .output()
            .await
            .map_err(|e| Error::Config(format!("client_secret_command `{program}`: {e}")))?;
        if !out.status.success() {
            return Err(Error::Config(format!(
                "client_secret_command `{program}` exited with {}",
                out.status
            )));
        }
        let secret = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        if secret.is_empty() {
            return Err(Error::Config(format!(
                "client_secret_command `{program}` printed nothing"
            )));
        }
        return Ok(Some(secret));
    }
    creds::load(creds::secret_account(&resolved.name)).await
}

/// False when a browser on this machine cannot be expected to reach us.
pub fn can_open_browser() -> bool {
    if std::env::var_os("BROWSER").is_some() {
        return true;
    }
    if std::env::var_os("SSH_CONNECTION").is_some() {
        return false;
    }
    if cfg!(target_os = "linux") {
        return std::env::var_os("DISPLAY").is_some()
            || std::env::var_os("WAYLAND_DISPLAY").is_some();
    }
    true
}

/// Starts the browser without waiting for it: a `$BROWSER` such as `lynx`
/// or `w3m` only exits after loading the callback we are about to serve.
/// `false` when the launcher is missing or fails within two seconds.
pub async fn open_browser(url: &str) -> bool {
    // `$BROWSER` may carry arguments, e.g. "open -a Safari" (split on spaces, no shell).
    let argv: Vec<String> = match std::env::var("BROWSER") {
        Ok(b) if !b.trim().is_empty() => b.split_whitespace().map(str::to_owned).collect(),
        _ => crate::platform::opener(),
    };
    let child = tokio::process::Command::new(&argv[0])
        .args(&argv[1..])
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(false)
        .spawn();
    let Ok(mut child) = child else { return false };
    match tokio::time::timeout(Duration::from_secs(2), child.wait()).await {
        Ok(Ok(status)) => status.success(),
        Ok(Err(_)) => false,
        // Still running: a terminal browser showing the page.
        Err(_) => true,
    }
}

impl Oidc {
    pub async fn discover(
        http: reqwest::Client,
        resolved: &Resolved,
        client_secret: Option<String>,
    ) -> Result<Self> {
        let issuer = resolved.profile.auth_issuer.trim_end_matches('/');
        ensure_secure(issuer)?;
        let disc: Discovery = http
            .get(format!("{issuer}/.well-known/openid-configuration"))
            .send()
            .await?
            .error_for_status()
            .map_err(|e| Error::Config(format!("OIDC discovery at {issuer} failed: {e}")))?
            .json()
            .await?;
        ensure_secure(&disc.token_endpoint)?;
        Ok(Self {
            http,
            profile: resolved.name.clone(),
            disc,
            client_id: resolved.profile.client_id.clone(),
            client_secret,
        })
    }

    /// client_id, plus client_secret for a confidential client.
    fn client_auth(&self) -> Vec<(&str, &str)> {
        let mut v = vec![("client_id", self.client_id.as_str())];
        if let Some(secret) = &self.client_secret {
            v.push(("client_secret", secret.as_str()));
        }
        v
    }

    /// Ok(Err(_)) is an OAuth error answer; Err(_) is a transport failure.
    async fn token_request(&self, form: &[(&str, &str)]) -> Result<Result<Tokens, OAuthError>> {
        let mut body = self.client_auth();
        body.extend_from_slice(form);
        let resp = self
            .http
            .post(&self.disc.token_endpoint)
            .form(&body)
            .send()
            .await?;
        if resp.status().is_server_error() {
            return Err(Error::Network(format!(
                "token endpoint answered {}",
                resp.status()
            )));
        }
        if !resp.status().is_success() {
            return Ok(Err(resp.json::<OAuthError>().await?));
        }
        let t: TokenResponse = resp.json().await?;
        Ok(Ok(Tokens {
            email: t.id_token.as_deref().and_then(email_from_id_token),
            access_token: t.access_token,
            refresh_token: t.refresh_token,
            expires_at: now() + t.expires_in.unwrap_or(300),
            cookie: None,
        }))
    }

    async fn token(&self, form: &[(&str, &str)]) -> Result<Tokens> {
        self.token_request(form)
            .await?
            .map_err(|e| map_oauth_error(&self.profile, e))
    }

    /// Browser sign-in. `Ok(None)` when the browser could not be opened, so
    /// the caller can fall back to the device flow.
    /// Browser sign-in, as Claude's CLI does it: authentik's page in the
    /// browser, redirect back to a one-time loopback address. When the browser
    /// cannot reach this machine (SSH, another computer), the user pastes the
    /// address the browser ended on, or just the code, into the terminal.
    pub async fn login_loopback(&self, open: bool) -> Result<Tokens> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let redirect = format!(
            "http://127.0.0.1:{}/callback",
            listener.local_addr()?.port()
        );
        let verifier = random_token(32);
        let state = random_token(16);

        let mut url = Url::parse(&self.disc.authorization_endpoint)
            .map_err(|e| Error::Config(format!("authorization endpoint: {e}")))?;
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &self.client_id)
            .append_pair("redirect_uri", &redirect)
            .append_pair("scope", SCOPES)
            .append_pair("state", &state)
            .append_pair("code_challenge", &pkce_challenge(&verifier))
            .append_pair("code_challenge_method", "S256");

        let opened = open && open_browser(url.as_str()).await;
        if opened {
            eprintln!("Opened the browser to sign in. If it did not open, visit:\n\n  {url}\n");
        } else {
            eprintln!("Open this address in a browser to sign in:\n\n  {url}\n");
        }
        let paste = std::io::IsTerminal::is_terminal(&std::io::stdin());
        if paste {
            eprintln!(
                "Waiting for the browser… If it shows an error page instead of \"Signed in\" (browser on another\n\
                 machine), copy the address from its address bar and paste it here, then press Enter:"
            );
        } else {
            eprintln!("Waiting for the browser…");
        }

        let code = tokio::time::timeout(LOGIN_TIMEOUT, async {
            if !paste {
                return wait_for_code(&listener, &state).await;
            }
            tokio::select! {
                code = wait_for_code(&listener, &state) => code,
                pasted = read_pasted_line() => parse_pasted(&pasted?, &state),
            }
        })
        .await
        .map_err(|_| Error::Config("timed out waiting for the browser sign-in".into()))??;

        self.token(&[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", &redirect),
            ("code_verifier", &verifier),
        ])
        .await
    }

    /// RFC 8628 device authorization grant.
    pub async fn login_device(&self) -> Result<Tokens> {
        let endpoint = self.disc.device_authorization_endpoint.as_deref().ok_or_else(|| {
            Error::Config("the issuer offers no device authorization endpoint; device-code sign-in is not enabled".into())
        })?;
        ensure_secure(endpoint)?;
        let resp = self
            .http
            .post(endpoint)
            .form(&[self.client_auth(), vec![("scope", SCOPES)]].concat())
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(map_oauth_error(&self.profile, resp.json().await?));
        }
        let d: DeviceAuthorization = resp.json().await?;
        eprintln!(
            "To sign in, open {} and enter the code: {}",
            d.verification_uri, d.user_code
        );
        if let Some(complete) = &d.verification_uri_complete {
            eprintln!("Or open: {complete}");
        }

        let deadline = tokio::time::Instant::now() + Duration::from_secs(d.expires_in);
        let mut interval = d.interval.unwrap_or(5);
        loop {
            tokio::time::sleep(Duration::from_secs(interval)).await;
            if tokio::time::Instant::now() >= deadline {
                return Err(Error::Config(
                    "the device code expired; run `outpost login` again".into(),
                ));
            }
            let polled = self
                .token_request(&[
                    ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                    ("device_code", &d.device_code),
                ])
                .await?;
            match polled {
                Ok(tokens) => return Ok(tokens),
                Err(e) if e.error == "authorization_pending" => {}
                Err(e) if e.error == "slow_down" => interval += 5,
                Err(e) if e.error == "access_denied" => {
                    return Err(Error::Config("sign-in was denied".into()));
                }
                Err(e) if e.error == "expired_token" => {
                    return Err(Error::Config(
                        "the device code expired; run `outpost login` again".into(),
                    ));
                }
                Err(e) => return Err(map_oauth_error(&self.profile, e)),
            }
        }
    }

    pub async fn refresh(&self, refresh_token: &str) -> Result<Tokens> {
        let mut t = self
            .token(&[
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh_token),
            ])
            .await?;
        if t.refresh_token.is_none() {
            t.refresh_token = Some(refresh_token.to_owned());
        }
        Ok(t)
    }

    /// Best effort: a failed revoke must not block logout.
    pub async fn revoke(&self, refresh_token: &str) {
        let Some(endpoint) = &self.disc.revocation_endpoint else {
            return;
        };
        let form = [
            self.client_auth(),
            vec![
                ("token", refresh_token),
                ("token_type_hint", "refresh_token"),
            ],
        ]
        .concat();
        if let Err(e) = self.http.post(endpoint).form(&form).send().await {
            tracing::debug!("token revocation failed: {e}");
        }
    }
}

async fn wait_for_code(listener: &TcpListener, state: &str) -> Result<String> {
    loop {
        let (mut stream, _) = listener.accept().await?;
        let mut buf = vec![0u8; 8192];
        let n = stream.read(&mut buf).await?;
        let request = String::from_utf8_lossy(&buf[..n]);
        let target = request.split_whitespace().nth(1).unwrap_or("/");
        let query: HashMap<String, String> = Url::parse(&format!("http://127.0.0.1{target}"))
            .map(|u| {
                if u.path() == "/callback" {
                    u.query_pairs().into_owned().collect()
                } else {
                    HashMap::new()
                }
            })
            .unwrap_or_default();

        // Anything that is not our callback (favicon, a stray request, a
        // forged state) is answered and ignored; we keep waiting.
        if query.get("state").map(String::as_str) != Some(state) {
            respond(&mut stream, "404 Not Found", "Not found.").await;
            continue;
        }
        if let Some(err) = query.get("error") {
            respond(
                &mut stream,
                "400 Bad Request",
                "Sign-in failed. You can close this tab.",
            )
            .await;
            let desc = query
                .get("error_description")
                .map(String::as_str)
                .unwrap_or("");
            return Err(Error::Server(format!("sign-in failed: {err} {desc}")));
        }
        if let Some(code) = query.get("code") {
            respond(
                &mut stream,
                "200 OK",
                "Signed in to outpost. You can close this tab.",
            )
            .await;
            return Ok(code.clone());
        }
        respond(&mut stream, "400 Bad Request", "Missing code.").await;
    }
}

/// One line from the terminal, read off the async runtime.
async fn read_pasted_line() -> Result<String> {
    tokio::task::spawn_blocking(|| {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).map(|_| line)
    })
    .await
    .map_err(|e| Error::Other(e.into()))?
    .map_err(Error::from)
}

/// The authorization code from what the user pasted: the whole callback
/// address (state checked), its query string, or the bare code.
pub fn parse_pasted(input: &str, state: &str) -> Result<String> {
    let input = input.trim();
    let bad =
        || Error::Config("that is not a sign-in address or code; run `outpost login` again".into());
    if input.contains("code=") || input.contains("error=") {
        let query = input.split_once('?').map(|(_, q)| q).unwrap_or(input);
        let pairs: HashMap<String, String> = Url::parse(&format!("http://pasted/?{query}"))
            .map(|u| u.query_pairs().into_owned().collect())
            .map_err(|_| bad())?;
        if let Some(err) = pairs.get("error") {
            return Err(Error::Server(format!("sign-in failed: {err}")));
        }
        if pairs.get("state").is_some_and(|s| s != state) {
            return Err(Error::Config(
                "that address belongs to a different sign-in attempt; run `outpost login` again"
                    .into(),
            ));
        }
        return pairs
            .get("code")
            .filter(|c| !c.is_empty())
            .cloned()
            .ok_or_else(bad);
    }
    // A bare code: no address or query syntax.
    if input.len() >= 8 && !input.contains(|c: char| c.is_whitespace() || "/:?&=".contains(c)) {
        return Ok(input.to_owned());
    }
    Err(bad())
}

/// The page the browser shows after the redirect: plain HTML, no external assets.
fn page(title: &str, text: &str, ok: bool) -> String {
    let color = if ok { "#1a7f37" } else { "#b42318" };
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>outpost · {title}</title>\
         <style>body{{font:16px/1.5 system-ui,sans-serif;display:grid;place-items:center;min-height:90vh;margin:0;\
         background:#f6f7f9;color:#1f2328}}main{{background:#fff;padding:2rem 2.5rem;border-radius:12px;\
         box-shadow:0 1px 3px #0002;max-width:28rem}}h1{{margin:0 0 .5rem;font-size:1.4rem;color:{color}}}\
         @media(prefers-color-scheme:dark){{body{{background:#0d1117;color:#e6edf3}}main{{background:#161b22}}}}</style>\
         </head><body><main><h1>{title}</h1><p>{text}</p></main></body></html>"
    )
}

async fn respond(stream: &mut tokio::net::TcpStream, status: &str, body: &str) {
    let html = match status {
        "200 OK" => page(
            "Signed in",
            "You are signed in to outpost. You can close this tab and go back to the terminal.",
            true,
        ),
        "400 Bad Request" => page("Sign-in failed", body, false),
        _ => page("Not found", body, false),
    };
    let msg = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{html}",
        html.len()
    );
    let _ = stream.write_all(msg.as_bytes()).await;
}

/// Sign-in through Inbox's own browser hand-off (ADR-0018), the flow the
/// mobile app uses: Inbox's web login, then a one-time code bound to our PKCE
/// verifier, exchanged at `/native/consume` for the web session's tokens.
/// The code arrives on an `inbox://` link the terminal cannot receive, so the
/// user copies it from the page into the terminal.
pub async fn login_handoff(
    http: &reqwest::Client,
    resolved: &Resolved,
    open: bool,
) -> Result<Tokens> {
    let api = resolved.profile.api_url.trim_end_matches('/');
    ensure_secure(api)?;
    let verifier = random_token(32);
    let url = format!(
        "{api}/native/login?challenge={}&client=desktop",
        pkce_challenge(&verifier)
    );
    // No Inbox app here: receive the sign-in link ourselves, from any browser.
    // Undone when this function returns (the value is dropped).
    let handler = crate::link_handler::register();
    let opened = open && open_browser(&url).await;
    eprintln!("Signing in to Inbox ({api}), the way the Inbox desktop app does.\n");
    if opened {
        eprintln!(
            "1. Sign in in the browser that just opened. If it did not open, visit:\n\n     {url}\n"
        );
    } else {
        eprintln!("1. Open this address in a browser and sign in:\n\n     {url}\n");
    }
    if handler.is_some() {
        eprintln!(
            "2. When the browser asks to open \"Outpost Sign-in\" (or \"outpost sign-in\"), allow it:\n   \
            that hands the sign-in link straight to outpost. Nothing to copy.\n   \
            (If it doesn't ask: copy the \"open it manually\" link, or the inbox://… address the\n   \
            browser shows, and outpost picks it up from the clipboard.)\n"
        );
    } else {
        eprintln!(
            "2. The page then says \"Returning to the Inbox app…\". If the browser offers to open the\n   \
            Inbox app, decline: the app would use up the one-time link.\n\
         3. Right-click \"open it manually\" → Copy Link. outpost picks it up from the clipboard\n   \
            (or paste it here and press Enter). The link works once, for one minute.\n   \
            No link, but an error like \"can't open the page inbox://…\"? Copy that error text\n   \
            (or the inbox://… address): it carries the same link.\n"
        );
    }
    let tty = std::io::IsTerminal::is_terminal(&std::io::stdin());
    let before = read_clipboard().await.unwrap_or_default();
    let code = tokio::select! {
        line = read_pasted_line(), if tty => parse_handoff_code(&line?)?,
        code = watch_clipboard_for_code(before) => code,
        code = watch_link_file(), if handler.is_some() => code,
        _ = tokio::time::sleep(LOGIN_TIMEOUT) => {
            return Err(Error::Config("timed out waiting for the sign-in link".into()));
        }
    };
    eprintln!("Got the sign-in link; finishing…");
    let _ = http;
    // Inbox answers the desktop client with its web session cookie and a
    // redirect; the cookie is the credential, so the redirect is not followed.
    crate::init_tls();
    let no_redirect = reqwest::Client::builder()
        .user_agent(concat!("outpost/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(60))
        .build()?;
    let resp = no_redirect
        .get(format!("{api}/native/consume"))
        .query(&[
            ("code", code.as_str()),
            ("verifier", verifier.as_str()),
            ("client", "desktop"),
        ])
        .send()
        .await?;
    let set: Vec<&str> = resp
        .headers()
        .get_all(reqwest::header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .collect();
    let cookie = creds::merge_cookies("", set);
    if cookie.is_empty() {
        // Inbox refuses a desktop hand-off by redirecting home without a cookie.
        return Err(Error::Config(
            "the sign-in link expired or was already used (it works once, for a minute); run `outpost login` again".into(),
        ));
    }
    Ok(Tokens {
        access_token: String::new(),
        refresh_token: None,
        // The session rolls on use for 30 days; the server says when it has ended.
        expires_at: now() + 30 * 86_400,
        email: None,
        cookie: Some(cookie),
    })
}

/// What a request to Inbox is signed with.
#[derive(Debug, Clone)]
pub enum Credential {
    Bearer(String),
    /// The web session cookie jar (`name=value; …`).
    Cookie(String),
}

impl Credential {
    pub fn apply(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match self {
            Credential::Bearer(t) => req.bearer_auth(t),
            Credential::Cookie(c) => req.header(reqwest::header::COOKIE, c),
        }
    }
}

/// The profile's credential: its web session cookie when it has one (renewed
/// by the server), else a valid access token (see `access_token`).
pub async fn credential(
    http: &reqwest::Client,
    resolved: &Resolved,
    force_refresh: bool,
) -> Result<Credential> {
    if std::env::var("OUTPOST_TOKEN").is_ok_and(|t| !t.is_empty()) {
        return access_token(http, resolved, force_refresh)
            .await
            .map(Credential::Bearer);
    }
    if let Some(c) = creds::load_tokens(&resolved.name)
        .await?
        .and_then(|t| t.cookie)
    {
        if force_refresh {
            // The server already refused this session.
            return Err(Error::NotSignedIn(format!(
                "your Inbox session for `{}` has ended; run `outpost login`",
                resolved.name
            )));
        }
        return Ok(Credential::Cookie(c));
    }
    access_token(http, resolved, force_refresh)
        .await
        .map(Credential::Bearer)
}

/// Saves the cookies a response sets, when it changed the session.
pub async fn store_session_cookies(resolved: &Resolved, resp: &reqwest::Response) -> Result<()> {
    let set: Vec<&str> = resp
        .headers()
        .get_all(reqwest::header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .collect();
    if set.is_empty() {
        return Ok(());
    }
    let Some(mut tokens) = creds::load_tokens(&resolved.name).await? else {
        return Ok(());
    };
    let Some(jar) = tokens.cookie.as_deref() else {
        return Ok(());
    };
    let merged = creds::merge_cookies(jar, set);
    if merged != jar && !merged.is_empty() {
        tokens.cookie = Some(merged);
        tokens.expires_at = now() + 30 * 86_400;
        creds::save_tokens(&resolved.name, &tokens).await?;
    }
    Ok(())
}

/// The clipboard as text (see `platform::clipboard_text_command`).
async fn read_clipboard() -> Option<String> {
    let argv = crate::platform::clipboard_text_command();
    let out = tokio::process::Command::new(&argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .await
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Waits for the browser to hand the link to `outpost handoff-link`.
async fn watch_link_file() -> String {
    let path = crate::link_handler::link_file();
    loop {
        tokio::time::sleep(Duration::from_millis(300)).await;
        if let Ok(text) = std::fs::read_to_string(&path) {
            let _ = std::fs::remove_file(&path);
            if let Ok(code) = parse_handoff_code(&text) {
                return code;
            }
        }
    }
}

/// Waits until the clipboard holds new text with an `inbox://…?code=…` link
/// in it. Only that code is taken; anything else on the clipboard is ignored.
async fn watch_clipboard_for_code(before: String) -> String {
    loop {
        tokio::time::sleep(Duration::from_millis(400)).await;
        let Some(now) = read_clipboard().await else {
            continue;
        };
        let now = now.trim();
        // The link, or a browser's error text around it ("can't open inbox://…").
        if now != before.trim()
            && now.contains("inbox://")
            && let Ok(code) = parse_handoff_code(now)
        {
            return code;
        }
    }
}

/// The hand-off code from what was pasted: the `inbox://callback?code=…` link,
/// any address with `code=`, or the bare 43-character code.
pub fn parse_handoff_code(input: &str) -> Result<String> {
    let is_code_char = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    // After "code=", however the text around it looks: a clean link, or the
    // browser's "can't open the page "inbox://auth?code=…" because …" error.
    if let Some((_, rest)) = input.split_once("code=") {
        let code: String = rest.chars().take_while(|c| is_code_char(*c)).collect();
        if code.len() == 43 {
            return Ok(code);
        }
    }
    // The bare code.
    let bare = input.trim().trim_matches(|c: char| !is_code_char(c));
    if bare.len() == 43 && bare.chars().all(is_code_char) {
        return Ok(bare.to_owned());
    }
    Err(Error::Config(
        "that is not the sign-in link; copy the \"open it manually\" link, or the inbox://… address the browser shows".into(),
    ))
}

/// A valid access token for the profile, refreshing when it is about to
/// expire or when `force_refresh` is set (after a 401).
pub async fn access_token(
    http: &reqwest::Client,
    resolved: &Resolved,
    force_refresh: bool,
) -> Result<String> {
    if let Some(t) = std::env::var("OUTPOST_TOKEN")
        .ok()
        .filter(|t| !t.is_empty())
    {
        return if force_refresh {
            Err(Error::NotSignedIn(
                "OUTPOST_TOKEN was rejected or has expired".into(),
            ))
        } else {
            Ok(t)
        };
    }
    let name = &resolved.name;
    let tokens = creds::load_tokens(name)
        .await?
        .ok_or_else(|| Error::not_signed_in(name))?;
    // An encrypted token (JWE, 5 parts) can never pass Inbox's signature check; say why.
    if tokens.access_token.split('.').count() == 5
        && resolved.profile.login == crate::config::LoginMethod::Handoff
    {
        return Err(Error::NotSignedIn(format!(
            "profile `{name}` still holds a token from the old direct sign-in; run `outpost login` (in a terminal)"
        )));
    }
    if tokens.access_token.split('.').count() == 5 {
        return Err(Error::NotSignedIn(format!(
            "profile `{name}`: authentik issued an encrypted access token (JWE), which Inbox cannot verify; \
             clear \"Encryption Key\" on the provider and run `outpost login` again"
        )));
    }
    if !force_refresh && tokens.expires_at > now() + REFRESH_SKEW {
        return Ok(tokens.access_token);
    }
    // Tokens from the earlier mobile-style hand-off cannot be renewed; signing in again gives a session.
    if resolved.profile.login == crate::config::LoginMethod::Handoff {
        return Err(Error::NotSignedIn(format!(
            "the session for `{name}` has expired; run `outpost login` (it now stays signed in for 30 days of use)"
        )));
    }
    let refresh_token = tokens
        .refresh_token
        .ok_or_else(|| Error::not_signed_in(name))?;
    let secret = client_secret(resolved).await?;
    let oidc = Oidc::discover(http.clone(), resolved, secret).await?;
    match oidc.refresh(&refresh_token).await {
        Ok(fresh) => {
            creds::save_tokens(name, &fresh).await?;
            Ok(fresh.access_token)
        }
        Err(e @ Error::NotSignedIn(_)) => {
            creds::delete(name.clone()).await?;
            Err(e)
        }
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_rfc7636_vector() {
        // RFC 7636 appendix B.
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn email_from_unsigned_payload() {
        let payload = URL_SAFE_NO_PAD.encode(br#"{"email":"a@b.c"}"#);
        assert_eq!(
            email_from_id_token(&format!("h.{payload}.s")).as_deref(),
            Some("a@b.c")
        );
        assert_eq!(email_from_id_token("garbage"), None);
    }

    #[test]
    fn oauth_errors_map_to_exit_codes() {
        let e = |error: &str| OAuthError {
            error: error.into(),
            error_description: None,
        };
        assert!(matches!(
            map_oauth_error("p", e("invalid_client")),
            Error::InvalidClient
        ));
        assert!(matches!(
            map_oauth_error("p", e("invalid_grant")),
            Error::NotSignedIn(_)
        ));
        assert!(matches!(
            map_oauth_error("p", e("server_error")),
            Error::Server(_)
        ));
    }

    #[test]
    fn pasted_address_or_code() {
        let ok = "http://127.0.0.1:5555/callback?code=abc123xyz&state=s1";
        assert_eq!(parse_pasted(ok, "s1").unwrap(), "abc123xyz");
        assert_eq!(
            parse_pasted("  code=abc123xyz&state=s1\n", "s1").unwrap(),
            "abc123xyz"
        );
        assert_eq!(parse_pasted("abc123xyz789", "s1").unwrap(), "abc123xyz789");
        assert!(parse_pasted("http://127.0.0.1/callback?code=abc&state=other", "s1").is_err());
        assert!(
            parse_pasted(
                "http://127.0.0.1/callback?error=access_denied&state=s1",
                "s1"
            )
            .is_err()
        );
        assert!(parse_pasted("hello world", "s1").is_err());
    }

    #[test]
    fn handoff_code_from_link_or_bare() {
        let code = "A".repeat(43);
        assert_eq!(
            parse_handoff_code(&format!("inbox://callback?code={code}")).unwrap(),
            code
        );
        assert_eq!(parse_handoff_code(&format!("  {code}\n")).unwrap(), code);
        assert!(parse_handoff_code("inbox://callback?code=short").is_err());
        assert!(parse_handoff_code("https://example.com/").is_err());
        // Browser error pages: Safari, Chrome and Firefox wordings with the link inside.
        for text in [
            format!(
                "Safari can’t open the page “inbox://auth?code={code}” because macOS doesn’t recognise Internet addresses starting with “inbox:”."
            ),
            format!("The address wasn’t understood\ninbox://auth?code={code}&x=1"),
            format!("“{code}”"),
        ] {
            assert_eq!(parse_handoff_code(&text).unwrap(), code, "{text}");
        }
    }

    #[test]
    fn insecure_issuer_refused() {
        assert!(ensure_secure("http://auth.example").is_err());
        assert!(ensure_secure("http://localhost:9000/x").is_ok());
        assert!(ensure_secure("https://auth.example").is_ok());
    }

    #[tokio::test]
    async fn loopback_ignores_wrong_state_then_accepts_code() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let waiter = tokio::spawn(async move { wait_for_code(&listener, "good").await });
        let get = |path: String| async move {
            let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port))
                .await
                .unwrap();
            s.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes())
                .await
                .unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).await.unwrap();
            out
        };
        assert!(
            get("/callback?code=evil&state=bad".into())
                .await
                .starts_with("HTTP/1.1 404")
        );
        assert!(
            get("/callback?code=c0de&state=good".into())
                .await
                .starts_with("HTTP/1.1 200")
        );
        assert_eq!(waiter.await.unwrap().unwrap(), "c0de");
    }
}
