mod tui;

use std::io::{BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::time::Duration;

use clap::{Parser, Subcommand};
use outpost_core::config::{self, Resolved};
use outpost_core::{Error, Result, auth, creds, graphql, schema, socket};

#[derive(Parser)]
#[command(name = "outpost", version, about = "Terminal client for Inbox")]
struct Cli {
    /// Profile from config.toml (overrides OUTPOST_PROFILE and default_profile).
    #[arg(long, global = true)]
    profile: Option<String>,
    /// Run the full-screen client on built-in demo data (no account needed).
    #[arg(long)]
    demo: bool,
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Sign in through the browser, or with a device code.
    Login {
        /// Use the device-code flow (for SSH and headless machines).
        #[arg(long)]
        device: bool,
        /// Ask for the client secret again and replace the stored one.
        #[arg(long)]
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
enum ConfigCmd {
    /// Print the config file path.
    Path,
    /// Print the resolved profile.
    Show,
}

#[derive(Subcommand)]
enum DebugCmd {
    /// Print live socket events as NDJSON until interrupted.
    Socket,
    /// Fetch the schema by introspection and write the subset the operations use.
    Schema {
        /// Directory with *.graphql operations.
        #[arg(long, default_value = "graphql")]
        ops: PathBuf,
        /// Output file (default: <ops>/schema.json).
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// Print the whole unpruned schema to stdout instead. Never commit it.
        #[arg(long)]
        full: bool,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(e.exit_code() as u8)
        }
    }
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
        // ponytail: the live client needs the API mapping (M2); until then only the demo runs.
        return Err(Error::Config(
            "the live full-screen client is not ready yet; try `outpost --demo`".into(),
        ));
    };
    match cmd {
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
                "keyring"
            };
            println!("client secret from {source}");
            Ok(())
        }
        Cmd::Debug {
            cmd: DebugCmd::Socket,
        } => debug_socket(&resolve(profile)?).await,
        Cmd::Debug {
            cmd: DebugCmd::Schema { ops, out, full },
        } => debug_schema(resolve(profile)?, ops, out, full).await,
    }
}

async fn login(r: &Resolved, device: bool, reset_secret: bool) -> Result<()> {
    let secret = match auth::client_secret(r).await? {
        Some(s) if !reset_secret => s,
        _ => {
            let s = prompt_secret(&r.name)?;
            creds::save(creds::secret_account(&r.name), s.clone()).await?;
            s
        }
    };
    let oidc = auth::Oidc::discover(outpost_core::http_client(), r, secret).await?;
    let browser = !device && auth::can_open_browser();
    let tokens = match if browser {
        oidc.login_loopback().await?
    } else {
        None
    } {
        Some(t) => t,
        None => {
            if browser {
                eprintln!("Could not open a browser; using device-code sign-in.");
            }
            oidc.login_device().await?
        }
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
        && let Ok(Some(secret)) = auth::client_secret(r).await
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

/// Reads the secret without echo. POSIX only: toggles echo with `stty`.
fn prompt_secret(profile: &str) -> Result<String> {
    let stdin = std::io::stdin();
    let tty = stdin.is_terminal();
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

async fn debug_socket(r: &Resolved) -> Result<()> {
    let http = outpost_core::http_client();
    let mut backoff = 1;
    let mut force_refresh = false;
    loop {
        let token = auth::access_token(&http, r, force_refresh).await?;
        let result = socket::run(&r.profile.api_url, &token, |name, args| {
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

async fn debug_schema(r: Resolved, ops: PathBuf, out: Option<PathBuf>, full: bool) -> Result<()> {
    let api = graphql::Api::new(outpost_core::http_client(), r);
    let data = api
        .execute(schema::INTROSPECTION_QUERY, serde_json::json!({}))
        .await?;
    let raw = data.get("__schema").cloned().ok_or_else(|| {
        Error::Server(
            "introspection returned no __schema; is introspection disabled on this server?".into(),
        )
    })?;
    if full {
        println!(
            "{}",
            serde_json::to_string_pretty(&raw).map_err(anyhow::Error::from)?
        );
        return Ok(());
    }

    let mut sources = Vec::new();
    for entry in std::fs::read_dir(&ops)? {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "graphql") {
            sources.push(std::fs::read_to_string(path)?);
        }
    }
    if sources.is_empty() {
        return Err(Error::Config(format!(
            "no *.graphql operations in {}",
            ops.display()
        )));
    }
    let pruned = schema::prune(raw, &schema::root_fields(&sources)?);
    let out = out.unwrap_or_else(|| ops.join("schema.json"));
    let text = serde_json::to_string_pretty(&pruned).map_err(anyhow::Error::from)?;
    std::fs::write(&out, text + "\n")?;
    eprintln!("Wrote {} from {}", out.display(), api.endpoint());
    Ok(())
}
