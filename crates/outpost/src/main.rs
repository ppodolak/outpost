mod cli;
mod events;
mod tui;

use std::io::{BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::time::Duration;

use clap::{Parser, Subcommand};
use outpost_core::config::{self, Resolved};
use outpost_core::{Error, Result, auth, creds, graphql, schema, socket};

#[derive(Parser)]
#[command(name = "outpost", version, long_version = long_version(), about = "Terminal client for Inbox")]
struct Cli {
    /// Profile from config.toml (overrides OUTPOST_PROFILE and default_profile).
    #[arg(long, global = true)]
    profile: Option<String>,
    /// Use built-in demo data instead of an account (TUI and commands).
    #[arg(long, global = true)]
    demo: bool,
    /// Machine-readable output for commands (ADR-0011).
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Team Chat: channels, reading, sending.
    Chat {
        #[command(subcommand)]
        cmd: cli::ChatCmd,
    },
    /// Help desk: list, read, change status or assignee.
    Desk {
        #[command(subcommand)]
        cmd: cli::DeskCmd,
    },
    /// Unread conversations across chat and desk.
    Unread {
        /// Read the local cache only: no sign-in, no network (for status bars).
        #[arg(long)]
        cache: bool,
        /// One line with {chat} {mentions} {dms} {desk} {total} {age}, e.g. "✉ {mentions}".
        #[arg(long)]
        format: Option<String>,
    },
    /// Receives a sign-in link from the browser during `outpost login` (internal).
    #[command(hide = true, name = "handoff-link")]
    HandoffLink { url: String },
    /// Print live events as JSON lines until interrupted; `[[hooks]]` run too.
    Watch {
        /// Only these event types (comma-separated), e.g. mention,dm,desk.assigned.
        #[arg(long, value_delimiter = ',')]
        types: Vec<String>,
        /// Follow the help desk event log with an API key instead of a signed-in
        /// person (bots, CI): message.received, message.sent, conversation.assigned, …
        #[arg(long)]
        api_key: bool,
        /// With --api-key: resume where this consumer name left off (saved on the server).
        #[arg(long, requires = "api_key")]
        consumer: Option<String>,
    },
    /// Show your availability, or `status set online|away|dnd|invisible`.
    Status {
        #[command(subcommand)]
        cmd: Option<StatusCmd>,
    },
    /// Help desk analytics: volumes, response times, teammates, AI support.
    Analytics {
        /// How many days back.
        #[arg(long, default_value_t = 7)]
        days: u32,
    },
    /// Search messages (Team Chat by default).
    Search {
        query: String,
        /// Search the help desk instead.
        #[arg(long)]
        desk: bool,
    },
    /// Sign in through your browser and stay signed in.
    ///
    /// Opens Inbox's sign-in in the browser. After you sign in, copy the page's
    /// "open it manually" link (right-click → Copy Link); outpost reads it from
    /// the clipboard. The result is an Inbox web session, kept in the system
    /// keychain, that lasts 30 days from last use and is renewed as you use it.
    /// When it ends, outpost asks "Sign in now?". If the Inbox desktop app grabs
    /// the link, sign in through Safari: `BROWSER="open -a Safari" outpost login`.
    Login {
        /// Use the device-code flow (for SSH and headless machines).
        #[arg(long)]
        device: bool,
        /// Ask for a client secret and store it (confidential clients only;
        /// Inbox's mobile client is public and needs none).
        #[arg(long = "secret")]
        reset_secret: bool,
    },
    /// Sign out and delete stored tokens.
    Logout {
        /// Also delete the stored client secret.
        #[arg(long)]
        forget_secret: bool,
    },
    /// Show the signed-in account.
    Whoami,
    /// Inspect configuration.
    Config {
        #[command(subcommand)]
        cmd: ConfigCmd,
    },
    /// Developer tools.
    Debug {
        #[command(subcommand)]
        cmd: DebugCmd,
    },
}

#[derive(Subcommand)]
enum StatusCmd {
    /// Change your availability.
    Set { state: String },
    /// Set your custom status: `status custom 🏖 On holiday --for week`.
    Custom {
        emoji: String,
        text: Vec<String>,
        /// When it clears: 30m, 1h, 2h, today, week (default: never).
        #[arg(long = "for", default_value = "never")]
        clear_after: String,
    },
    /// Remove your custom status.
    ClearCustom,
}

#[derive(Subcommand)]
enum ConfigCmd {
    /// Print the config file path.
    Path,
    /// Print the resolved profile.
    Show,
}

#[derive(Subcommand)]
enum DebugCmd {
    /// Show a test desktop notification the way the TUI does.
    Notify,
    /// Run one GraphQL query as the signed-in user and print the raw `data`.
    Graphql {
        query: String,
        /// Variables as JSON.
        #[arg(long, default_value = "{}")]
        vars: String,
    },
    /// Show the stored access token's claims (never the token itself).
    Token,
    /// Print live socket events as NDJSON until interrupted.
    Socket,
    /// Fetch the schema by introspection and write the subset the operations use.
    /// Sync graphql/schema.graphql: the subset of Inbox's schema the operations use (ADR-0016).
    Schema {
        /// SDL file to read instead of live introspection, e.g. Inbox's apps/backend/schema.graphql.
        #[arg(long)]
        from: Option<PathBuf>,
        /// Directory with the *.graphql operations.
        #[arg(long, default_value = "graphql/operations")]
        ops: PathBuf,
        /// Output file.
        #[arg(short, long, default_value = "graphql/schema.graphql")]
        out: PathBuf,
        /// Print the whole unpruned schema to stdout instead. Never commit it.
        #[arg(long)]
        full: bool,
        /// Do not write: exit 1 when the committed file differs (drift check, ADR-0016).
        #[arg(long)]
        check: bool,
    },
}

/// `outpost --version`: release plus the schema fingerprint, so a bug report
/// says which Inbox API this build expects.
fn long_version() -> &'static str {
    let v = format!(
        "{} (inbox schema {})",
        env!("CARGO_PKG_VERSION"),
        schema::committed_hash()
    );
    Box::leak(v.into_boxed_str())
}

#[tokio::main]
async fn main() -> ExitCode {
    outpost_core::init_tls();
    let cli = Cli::parse();
    let profile = cli.profile.clone();
    let signs_in = matches!(cli.cmd, Some(Cmd::Login { .. } | Cmd::Logout { .. }));
    // After a command in a terminal (not the client, `watch`, or JSON for scripts): a newer release?
    let notify_update = cli.cmd.is_some()
        && !cli.json
        && !matches!(
            cli.cmd,
            Some(Cmd::Watch { .. } | Cmd::Debug { .. } | Cmd::HandoffLink { .. })
        )
        && std::io::stderr().is_terminal()
        && config::load().map(|c| c.ui.update_check).unwrap_or(true);
    let mut result = run(cli).await;
    // Expired or missing session in a terminal: offer to sign in, then do what was asked.
    if let Err(Error::NotSignedIn(why)) = &result
        && !signs_in
        && std::io::stdin().is_terminal()
        && std::io::stderr().is_terminal()
    {
        eprintln!("{why}");
        eprintln!(
            "Signing in opens your browser; it takes a click if you are still signed in to Inbox there."
        );
        if ask("Sign in now?") {
            result = match resolve(profile.as_deref()) {
                Ok(r) => match login(&r, false, false).await {
                    Ok(()) => run(Cli::parse()).await,
                    Err(e) => Err(e),
                },
                Err(e) => Err(e),
            };
        }
    }
    if notify_update && let Some(v) = outpost_core::update::newer_version().await {
        eprintln!("\n{}", outpost_core::update::notice(&v));
    }
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(e.exit_code() as u8)
        }
    }
}

/// `question [Y/n]` on the terminal; Enter means yes.
fn ask(question: &str) -> bool {
    use std::io::Write;
    eprint!("{question} [Y/n] ");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).is_ok()
        && matches!(line.trim().to_ascii_lowercase().as_str(), "" | "y" | "yes")
}

fn resolve(profile: Option<&str>) -> Result<Resolved> {
    config::load()?.resolve(profile)
}

async fn run(cli: Cli) -> Result<()> {
    let profile = cli.profile.as_deref();
    let Some(cmd) = cli.cmd else {
        if cli.demo {
            return tui::run_demo().await;
        }
        return tui::run_live(resolve(profile)?).await;
    };
    let (demo, json) = (cli.demo, cli.json);
    match cmd {
        Cmd::Chat { cmd } => cli::chat(cmd, demo, profile, json).await,
        Cmd::Desk { cmd } => cli::desk(cmd, demo, profile, json).await,
        Cmd::Unread { cache, format } => cli::unread(demo, profile, json, cache, format).await,
        Cmd::HandoffLink { url } => outpost_core::link_handler::receive(&url).map_err(Error::from),
        Cmd::Watch {
            types,
            api_key: true,
            consumer,
        } => {
            let resolved = outpost_core::config::load()?.resolve(profile)?;
            eprintln!("following the help desk event log; ctrl-c stops");
            outpost_core::public_api::follow_events(&resolved, &types, consumer.as_deref(), |e| {
                use std::io::Write;
                let mut out = std::io::stdout().lock();
                writeln!(out, "{e}")?;
                out.flush()?;
                Ok(())
            })
            .await
        }
        Cmd::Watch { types, .. } => cli::watch(types, demo, profile).await,
        Cmd::Status { cmd } => match cmd {
            Some(StatusCmd::Custom {
                emoji,
                text,
                clear_after,
            }) => {
                let text = (!text.is_empty()).then(|| text.join(" "));
                cli::custom_status(Some((emoji, text, clear_after)), demo, profile, json).await
            }
            Some(StatusCmd::ClearCustom) => cli::custom_status(None, demo, profile, json).await,
            Some(StatusCmd::Set { state }) => cli::status(Some(state), demo, profile, json).await,
            None => cli::status(None, demo, profile, json).await,
        },
        Cmd::Search { query, desk } => cli::search(query, desk, demo, profile, json).await,
        Cmd::Analytics { days } => cli::analytics(days, demo, profile, json).await,
        Cmd::Login {
            device,
            reset_secret,
        } => login(&resolve(profile)?, device, reset_secret).await,
        Cmd::Logout { forget_secret } => logout(&resolve(profile)?, forget_secret).await,
        Cmd::Whoami => {
            let r = resolve(profile)?;
            let tokens = creds::load_tokens(&r.name)
                .await?
                .ok_or_else(|| Error::not_signed_in(&r.name))?;
            println!(
                "{} ({})",
                tokens.email.as_deref().unwrap_or("unknown email"),
                r.name
            );
            Ok(())
        }
        Cmd::Config {
            cmd: ConfigCmd::Path,
        } => {
            println!("{}", config::config_path().display());
            Ok(())
        }
        Cmd::Config {
            cmd: ConfigCmd::Show,
        } => {
            let r = resolve(profile)?;
            println!("profile      = {}", r.name);
            println!("api_url      = {}", r.profile.api_url);
            println!("auth_issuer  = {}", r.profile.auth_issuer);
            println!("client_id    = {}", r.profile.client_id);
            let source = if std::env::var_os("OUTPOST_CLIENT_SECRET").is_some() {
                "OUTPOST_CLIENT_SECRET"
            } else if r.profile.client_secret_command.is_some() {
                "client_secret_command"
            } else {
                "keyring, if stored (none: public client)"
            };
            println!("client secret from {source}");
            Ok(())
        }
        Cmd::Debug {
            cmd: DebugCmd::Token,
        } => debug_token(&resolve(profile)?).await,
        Cmd::Debug {
            cmd: DebugCmd::Notify,
        } => {
            let cfg = outpost_core::config::load()?;
            // Your own picture, when signed in, so the test shows how avatars look.
            let mut image = None;
            if let Ok(r) = resolve(profile) {
                let api = graphql::Api::new(outpost_core::http_client(), r);
                if let Ok(d) = api
                    .execute(
                        "{ profile { __typename ... on User { _id userAvatar { image { downloadUrl } } } } }",
                        serde_json::json!({}),
                    )
                    .await
                    && let Some(url) = d["profile"]["userAvatar"]["image"]["downloadUrl"].as_str()
                {
                    let a = outpost_core::model::Attachment {
                        id: format!("avatar-test-{}", d["profile"]["_id"].as_str().unwrap_or("me")),
                        name: "avatar".into(),
                        size: 0,
                        mime: "image".into(),
                        url: Some(url.to_owned()),
                    };
                    image = tui::media::download(&api, &a)
                        .await
                        .ok()
                        .and_then(|p| tui::media::as_png(&p));
                }
            }
            println!(
                "{}",
                if image.is_some() {
                    "with your picture"
                } else {
                    "without a picture (not signed in, or no avatar)"
                }
            );
            let n = tui::notify::Notice {
                title: "Anna · #general".into(),
                subtitle: "mentioned you (test from outpost)".into(),
                body: "Notifications work: this is how a mention looks.".into(),
                avatar: None,
                image,
            };
            let custom = cfg.notifications.command.as_deref();
            match tui::notify::command_for(&n, custom) {
                Some(argv) => {
                    let st = std::process::Command::new(&argv[0])
                        .args(&argv[1..])
                        .status()?;
                    println!("ran {} ({st})", argv[0]);
                    if argv[0] == "terminal-notifier" && !st.success() {
                        println!(
                            "macOS has not allowed terminal-notifier yet: System Settings → Notifications → \
                             terminal-notifier → Allow Notifications. Until then outpost shows plain banners."
                        );
                    }
                    if cfg!(target_os = "macos") && custom.is_none() && argv[0] == "osascript" {
                        println!(
                            "For pictures (sender's avatar) in notifications: brew install terminal-notifier"
                        );
                    }
                    if argv[0] == "osascript" {
                        println!(
                            "No banner? System Settings → Notifications → Script Editor: allow notifications.\n\
                             (macOS shows notifications from osascript under Script Editor.) Also check Focus / Do Not Disturb."
                        );
                    }
                }
                None => println!(
                    "no notifier found (install notify-send); outpost rings the terminal bell instead"
                ),
            }
            if !cfg.notifications.enabled {
                println!(
                    "note: [notifications] enabled = false in your config, so the TUI sends none"
                );
            }
            Ok(())
        }
        Cmd::Debug {
            cmd: DebugCmd::Graphql { query, vars },
        } => {
            let vars: serde_json::Value =
                serde_json::from_str(&vars).map_err(|e| Error::Config(format!("--vars: {e}")))?;
            let api = graphql::Api::new(outpost_core::http_client(), resolve(profile)?);
            let data = api.execute(&query, vars).await?;
            println!(
                "{}",
                serde_json::to_string_pretty(&data).map_err(anyhow::Error::from)?
            );
            Ok(())
        }
        Cmd::Debug {
            cmd: DebugCmd::Socket,
        } => debug_socket(&resolve(profile)?).await,
        Cmd::Debug {
            cmd:
                DebugCmd::Schema {
                    from,
                    ops,
                    out,
                    full,
                    check,
                },
        } => debug_schema(profile, from, ops, out, full, check).await,
    }
}

async fn login(r: &Resolved, device: bool, reset_secret: bool) -> Result<()> {
    if r.profile.login == outpost_core::config::LoginMethod::Handoff {
        let mut tokens =
            auth::login_handoff(&outpost_core::http_client(), r, auth::can_open_browser()).await?;
        creds::save_tokens(&r.name, &tokens).await?;
        // The session carries no id token: ask Inbox who this is (also proves the session works).
        let api = graphql::Api::new(outpost_core::http_client(), r.clone());
        let me = api
            .execute(
                "{ profile { __typename ... on User { username displayName } } }",
                serde_json::json!({}),
            )
            .await?;
        tokens = creds::load_tokens(&r.name).await?.unwrap_or(tokens);
        tokens.email = me["profile"]["username"]
            .as_str()
            .or(me["profile"]["displayName"].as_str())
            .map(str::to_owned);
        creds::save_tokens(&r.name, &tokens).await?;
        eprintln!(
            "Signed in to `{}` as {}.\n\
             The session is in your keychain and lasts 30 days from last use; outpost renews it as you\n\
             go and asks you to sign in again only if it ends. `outpost logout` removes it.",
            r.name,
            tokens.email.as_deref().unwrap_or("unknown email")
        );
        return Ok(());
    }
    // Public clients (Inbox's mobile client) need no secret; `--secret` stores one for a confidential client.
    let secret = if reset_secret {
        let s = prompt_secret(&r.name)?;
        creds::save(creds::secret_account(&r.name), s.clone()).await?;
        Some(s)
    } else {
        auth::client_secret(r).await?
    };
    let oidc = auth::Oidc::discover(outpost_core::http_client(), r, secret).await?;
    let tokens = if device {
        oidc.login_device().await?
    } else {
        // Without a local browser (SSH), print the address and accept a pasted one back.
        oidc.login_loopback(auth::can_open_browser()).await?
    };
    creds::save_tokens(&r.name, &tokens).await?;
    eprintln!(
        "Signed in to `{}` as {}.",
        r.name,
        tokens.email.as_deref().unwrap_or("unknown email")
    );
    Ok(())
}

async fn logout(r: &Resolved, forget_secret: bool) -> Result<()> {
    // Revocation is best effort; unreadable tokens must not block logout.
    if let Ok(Some(tokens)) = creds::load_tokens(&r.name).await
        && let Some(refresh) = tokens.refresh_token
        && let Ok(secret) = auth::client_secret(r).await
        && let Ok(oidc) = auth::Oidc::discover(outpost_core::http_client(), r, secret).await
    {
        oidc.revoke(&refresh).await;
    }
    creds::delete(r.name.clone()).await?;
    if forget_secret {
        creds::delete(creds::secret_account(&r.name)).await?;
    }
    eprintln!("Signed out of `{}`.", r.name);
    Ok(())
}

/// Reads the secret without echo (`stty` on Unix; Windows shows what you type).
fn prompt_secret(profile: &str) -> Result<String> {
    let stdin = std::io::stdin();
    let tty = stdin.is_terminal() && cfg!(unix);
    if stdin.is_terminal() && !tty {
        eprint!("OIDC client secret for profile `{profile}` (input is visible): ");
        std::io::stderr().flush()?;
    }
    if tty {
        eprint!("OIDC client secret for profile `{profile}` (input hidden): ");
        std::io::stderr().flush()?;
        let _ = Command::new("stty").arg("-echo").status();
    }
    let mut line = String::new();
    let read = stdin.lock().read_line(&mut line);
    if tty {
        let _ = Command::new("stty").arg("echo").status();
        eprintln!();
    }
    read?;
    let secret = line.trim().to_owned();
    if secret.is_empty() {
        return Err(Error::Config("no client secret given".into()));
    }
    Ok(secret)
}

/// Decodes the access token's payload (no signature check: this is for
/// reading what authentik put in it, not for trusting it).
async fn debug_token(r: &Resolved) -> Result<()> {
    use base64::Engine;
    let tokens = creds::load_tokens(&r.name)
        .await?
        .ok_or_else(|| Error::not_signed_in(&r.name))?;
    if let Some(jar) = &tokens.cookie {
        // Cookie names only: the values are the credential.
        let names: Vec<&str> = jar
            .split(';')
            .filter_map(|p| p.trim().split_once('=').map(|(n, _)| n))
            .collect();
        println!("profile    {}", r.name);
        println!(
            "signed in  with an Inbox web session (renewed by the server, 30 days from last use)"
        );
        println!("cookies    {}", names.join(", "));
        println!(
            "email      {}",
            tokens.email.as_deref().unwrap_or("(unknown)")
        );
        return Ok(());
    }
    if tokens.access_token.split('.').count() == 5
        && r.profile.login == outpost_core::config::LoginMethod::Handoff
    {
        return Err(Error::Config(
            "this is a token from the old direct sign-in; run `outpost login` in a terminal".into(),
        ));
    }
    if tokens.access_token.split('.').count() == 5 {
        return Err(Error::Config(
            "the access token is encrypted (JWE): the authentik provider has an Encryption Key set. \
             Inbox verifies signed tokens only; clear \"Encryption Key\" in the provider's advanced \
             protocol settings, then run `outpost login` again"
                .into(),
        ));
    }
    let payload = tokens
        .access_token
        .split('.')
        .nth(1)
        .and_then(|p| {
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(p)
                .ok()
        })
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .ok_or_else(|| Error::Config("the access token is not a JWT".into()))?;
    let show = |k: &str| {
        payload
            .get(k)
            .map(|v| v.to_string())
            .unwrap_or_else(|| "(missing)".into())
    };
    println!("profile    {}", r.name);
    println!("iss        {}", show("iss"));
    println!("aud        {}", show("aud"));
    println!("azp        {}", show("azp"));
    if r.profile.login == outpost_core::config::LoginMethod::Oidc {
        println!("expected   aud = {}", r.profile.client_id);
    }
    println!("email      {}", show("email"));
    println!("preferred_username {}", show("preferred_username"));
    println!("scope      {}", show("scope"));
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    match payload["exp"].as_i64() {
        Some(exp) => println!("exp        in {} s", exp - now),
        None => println!("exp        (missing)"),
    }
    let mut keys: Vec<&String> = payload
        .as_object()
        .map(|o| o.keys().collect())
        .unwrap_or_default();
    keys.sort();
    println!(
        "claims     {}",
        keys.iter()
            .map(|k| k.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    );
    Ok(())
}

async fn debug_socket(r: &Resolved) -> Result<()> {
    let http = outpost_core::http_client();
    let mut backoff = 1;
    let mut force_refresh = false;
    loop {
        let cred = auth::credential(&http, r, force_refresh).await?;
        let (_out, mut none) = tokio::sync::mpsc::unbounded_channel();
        let result = socket::run(&r.profile.api_url, &cred, &mut none, |name, args| {
            let at = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            println!(
                "{}",
                serde_json::json!({ "at_ms": at, "event": name, "args": args })
            );
        })
        .await;
        match result {
            Ok(()) => {
                eprintln!("socket closed; reconnecting");
                backoff = 1;
                force_refresh = false;
            }
            Err(Error::NotSignedIn(msg)) if !force_refresh => {
                eprintln!("{msg}; refreshing the session");
                force_refresh = true;
                continue;
            }
            Err(e @ Error::Network(_)) => {
                eprintln!("{e}; retrying in {backoff}s");
                force_refresh = false;
            }
            Err(e) => return Err(e),
        }
        tokio::time::sleep(Duration::from_secs(backoff)).await;
        backoff = (backoff * 2).min(30);
    }
}

async fn debug_schema(
    profile: Option<&str>,
    from: Option<PathBuf>,
    ops: PathBuf,
    out: PathBuf,
    full: bool,
    check: bool,
) -> Result<()> {
    let (sdl, source) = match from {
        Some(path) => (std::fs::read_to_string(&path)?, path.display().to_string()),
        None => {
            let api = graphql::Api::new(outpost_core::http_client(), resolve(profile)?);
            let data = api
                .execute(schema::INTROSPECTION_QUERY, serde_json::json!({}))
                .await?;
            let raw = data.get("__schema").ok_or_else(|| {
                Error::Server(
                    "introspection returned no __schema; is introspection disabled on this server?"
                        .into(),
                )
            })?;
            (schema::introspection_to_sdl(raw), api.endpoint())
        }
    };
    if full {
        print!("{sdl}");
        return Ok(());
    }
    let mut sources = Vec::new();
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&ops)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "graphql"))
        .collect();
    paths.sort();
    for path in paths {
        sources.push(std::fs::read_to_string(path)?);
    }
    if sources.is_empty() {
        return Err(Error::Config(format!(
            "no *.graphql operations in {}",
            ops.display()
        )));
    }
    let pruned = schema::prune_sdl(&sdl, &sources)?;
    let header = "# Generated by `outpost debug schema` (ADR-0016): the part of the Inbox\n# schema that graphql/operations/*.graphql use. Do not edit.\n\n";
    let generated = format!("{header}{pruned}");
    if check {
        let committed = std::fs::read_to_string(&out).unwrap_or_default();
        if committed == generated {
            eprintln!("{} matches {source}", out.display());
            return Ok(());
        }
        let changed = committed
            .lines()
            .zip(generated.lines())
            .position(|(a, b)| a != b)
            .map(|i| i + 1)
            .unwrap_or(committed.lines().count().min(generated.lines().count()) + 1);
        return Err(Error::Config(format!(
            "{} differs from {source} (first change near line {changed}); regenerate it and rebuild",
            out.display()
        )));
    }
    std::fs::write(&out, generated)?;
    eprintln!(
        "Wrote {} from {source} ({} operations)",
        out.display(),
        sources.len()
    );
    Ok(())
}
