//! `config.toml` and profile selection (ADR-0007).

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Deserialize;

use crate::{Error, Result, paths};

/// Raw TOML, for sections a client validates itself (`[[hooks]]`).
pub use toml::Value as TomlValue;

/// Parses a TOML document into `T` (themes and other side files).
pub fn from_toml<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, String> {
    toml::from_str(text).map_err(|e| e.to_string())
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub default_profile: Option<String>,
    #[serde(default)]
    pub profiles: BTreeMap<String, Profile>,
    /// Normal-mode key overrides: `"<keys>" = "<action>"` or `"none"` (ADR-0008).
    #[serde(default)]
    pub keys: BTreeMap<String, String>,
    #[serde(default)]
    pub notifications: Notifications,
    #[serde(default)]
    pub ui: Ui,
    /// `[[hooks]]`, validated by the client that runs them (ADR-0013).
    #[serde(default)]
    pub hooks: Vec<toml::Value>,
    /// `[[sidebar]]`: your own sidebar sections, shown above Channels and DMs.
    #[serde(default)]
    pub sidebar: Vec<SidebarSection>,
    /// `[searches]`: saved searches, `name = "query"`, offered in the palette.
    #[serde(default)]
    pub searches: BTreeMap<String, String>,
    /// Saved Desk replies: name → text (`{customer}` becomes their name).
    #[serde(default)]
    pub replies: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SidebarSection {
    pub name: String,
    /// Channel names (`#` optional) or people for DMs (`@` optional).
    pub channels: Vec<String>,
}

/// `[ui]`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ui {
    /// `default`, `light`, `high-contrast`, or a file in `<config>/themes/<name>.toml`.
    pub theme: Option<String>,
    /// `open` (default): opening a channel marks it read. `manual`: only `:read` does.
    #[serde(default)]
    pub mark_read: MarkRead,
    /// Tell me when a newer outpost is out (checks GitHub at most once a day).
    #[serde(default = "yes")]
    pub update_check: bool,
    /// Click images to open them, scroll with the wheel. Off gives the
    /// terminal back plain drag-to-select.
    #[serde(default = "yes")]
    pub mouse: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MarkRead {
    #[default]
    Open,
    Manual,
}

/// `[notifications]` (ADR-0013).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Notifications {
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Local time window without notifications, e.g. "22:00-08:00".
    pub quiet_hours: Option<String>,
    /// argv of your own notifier; title and body are appended.
    pub command: Option<Vec<String>>,
}

impl Default for Ui {
    fn default() -> Self {
        Self {
            theme: None,
            mark_read: MarkRead::default(),
            update_check: true,
            mouse: true,
        }
    }
}

fn yes() -> bool {
    true
}

impl Default for Notifications {
    fn default() -> Self {
        Self {
            enabled: true,
            quiet_hours: None,
            command: None,
        }
    }
}

/// "22:00-08:00" → minutes since midnight (start, end). The window may wrap midnight.
pub fn parse_quiet_hours(s: &str) -> Result<(u32, u32), String> {
    let minutes = |t: &str| -> Option<u32> {
        let (h, m) = t.trim().split_once(':')?;
        let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
        (h < 24 && m < 60).then_some(h * 60 + m)
    };
    let (a, b) = s
        .split_once('-')
        .ok_or_else(|| format!("quiet_hours `{s}`: write it like \"22:00-08:00\""))?;
    match (minutes(a), minutes(b)) {
        (Some(a), Some(b)) => Ok((a, b)),
        _ => Err(format!("quiet_hours `{s}`: write it like \"22:00-08:00\"")),
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// Origin of the GraphQL endpoint (`/graphql`) and the Socket.IO server.
    pub api_url: String,
    pub auth_issuer: String,
    pub client_id: String,
    /// argv whose stdout is the OIDC client secret (ADR-0004).
    pub client_secret_command: Option<Vec<String>>,
    /// How `outpost login` signs in (ADR-0018): `oidc` (authentik directly) or
    /// `handoff` (Inbox's browser hand-off at `<api_url>/native/login`).
    #[serde(default)]
    pub login: LoginMethod,
    /// argv whose stdout is an Inbox API key (`cdk_live_…`), used only for
    /// forwarding and new email (ADR-0019). `OUTPOST_API_KEY` wins.
    pub api_key_command: Option<Vec<String>>,
    /// Only here to refuse it with a useful message.
    #[serde(default)]
    client_secret: Option<toml::Value>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LoginMethod {
    #[default]
    Oidc,
    Handoff,
}

impl Profile {
    /// The Inbox web app: the API's address without its `api.` (production:
    /// `https://inbox.elasticemail.com`).
    pub fn web_url(&self) -> String {
        let base = self.api_url.trim_end_matches('/');
        match base.split_once("://") {
            Some((scheme, host)) => {
                format!("{scheme}://{}", host.strip_prefix("api.").unwrap_or(host))
            }
            None => base.to_owned(),
        }
    }

    /// A profile with everything else at its default (used by tests and tools).
    pub fn new(api_url: &str, auth_issuer: &str, client_id: &str, login: LoginMethod) -> Self {
        Self {
            api_url: api_url.into(),
            auth_issuer: auth_issuer.into(),
            client_id: client_id.into(),
            client_secret_command: None,
            login,
            api_key_command: None,
            client_secret: None,
        }
    }
}

/// A profile together with the name it was selected by.
#[derive(Debug, Clone)]
pub struct Resolved {
    pub name: String,
    pub profile: Profile,
}

/// Built-in profiles (ADR-0007): Inbox production, signing in with its
/// public `inbox-mobile` client (ADR-0017). Override by defining the same
/// profile name in config.toml.
fn builtin(name: &str) -> Option<Profile> {
    match name {
        "prod" => Some(Profile {
            api_url: "https://api.inbox.elasticemail.com".into(),
            auth_issuer: "https://auth.inbox.elasticemail.com/application/o/inbox-mobile/".into(),
            client_id: "rUYahnS32erAgBrpfBOvxjarTzN40FlhUXZX22jF".into(),
            client_secret_command: None,
            // The inbox-mobile provider encrypts its tokens (JWE), which Inbox cannot verify;
            // the hand-off returns Inbox's own web session tokens instead (ADR-0018).
            login: LoginMethod::Handoff,
            api_key_command: None,
            client_secret: None,
        }),
        _ => None,
    }
}

pub fn config_path() -> PathBuf {
    std::env::var_os("OUTPOST_CONFIG")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| paths::config_dir().join("config.toml"))
}

pub fn load() -> Result<Config> {
    let path = config_path();
    match std::fs::read_to_string(&path) {
        Ok(text) => parse(&text).map_err(|e| Error::Config(format!("{}: {e}", path.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
        Err(e) => Err(Error::Config(format!("{}: {e}", path.display()))),
    }
}

pub fn parse(text: &str) -> Result<Config, String> {
    toml::from_str(text).map_err(|e| e.to_string())
}

impl Config {
    /// Precedence: `--profile` flag, `OUTPOST_PROFILE`, `default_profile`, "prod".
    pub fn resolve(&self, flag: Option<&str>) -> Result<Resolved> {
        let env = std::env::var("OUTPOST_PROFILE")
            .ok()
            .filter(|v| !v.is_empty());
        self.resolve_with(flag, env.as_deref())
    }

    fn resolve_with(&self, flag: Option<&str>, env: Option<&str>) -> Result<Resolved> {
        let name = flag
            .or(env)
            .or(self.default_profile.as_deref())
            .unwrap_or("prod")
            .to_owned();
        // A profile in config.toml wins; otherwise a built-in one (ADR-0007).
        let profile = self
            .profiles
            .get(&name)
            .cloned()
            .or_else(|| builtin(&name))
            .ok_or_else(|| {
                Error::Config(format!(
                    "profile `{name}` is not defined; add [profiles.{name}] with api_url, \
                 auth_issuer and client_id to {}",
                    config_path().display()
                ))
            })?;
        if profile.client_secret.is_some() {
            return Err(Error::Config(format!(
                "profile `{name}`: `client_secret` in the config file is refused, config files \
                 end up in public dotfiles. Use OUTPOST_CLIENT_SECRET, client_secret_command, \
                 or let `outpost login` store it in the keyring."
            )));
        }
        Ok(Resolved { name, profile })
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn web_url_drops_the_api_prefix() {
        let p = |u: &str| Profile::new(u, "https://a/", "c", LoginMethod::Handoff).web_url();
        assert_eq!(
            p("https://api.inbox.elasticemail.com"),
            "https://inbox.elasticemail.com"
        );
        assert_eq!(
            p("https://api.inbox.example.com/"),
            "https://inbox.example.com"
        );
        assert_eq!(p("http://localhost:4000"), "http://localhost:4000");
    }

    use super::*;

    const SAMPLE: &str = r#"
default_profile = "staging"

[profiles.staging]
api_url = "https://api.example"
auth_issuer = "https://auth.example/application/o/app/"
client_id = "abc"
client_secret_command = ["pass", "show", "x"]

[profiles.local]
api_url = "http://localhost:4000"
auth_issuer = "http://localhost:9000/application/o/app/"
client_id = "abc"
"#;

    #[test]
    fn precedence_flag_env_default() {
        let c = parse(SAMPLE).unwrap();
        assert_eq!(c.resolve_with(None, None).unwrap().name, "staging");
        assert_eq!(c.resolve_with(None, Some("local")).unwrap().name, "local");
        assert_eq!(
            c.resolve_with(Some("staging"), Some("local")).unwrap().name,
            "staging"
        );
        // `prod` is built in; an unknown name is an error.
        assert_eq!(
            c.resolve_with(Some("prod"), None)
                .unwrap()
                .profile
                .client_id,
            "rUYahnS32erAgBrpfBOvxjarTzN40FlhUXZX22jF"
        );
        assert!(matches!(
            c.resolve_with(Some("nope"), None),
            Err(Error::Config(_))
        ));
        assert_eq!(
            Config::default().resolve_with(None, None).unwrap().name,
            "prod"
        );
    }

    #[test]
    fn refuses_client_secret() {
        let c = parse(&SAMPLE.replace(
            "client_id = \"abc\"\nclient_secret_command",
            "client_id = \"abc\"\nclient_secret = \"s\"\nclient_secret_command",
        ))
        .unwrap();
        let err = c.resolve_with(None, None).unwrap_err().to_string();
        assert!(err.contains("refused"), "{err}");
    }

    #[test]
    fn key_overrides_parse() {
        let c = parse("[keys]\n\"ctrl-p\" = \"palette\"\n\"q\" = \"none\"").unwrap();
        assert_eq!(c.keys["ctrl-p"], "palette");
    }

    #[test]
    fn notifications_section() {
        let c = parse("[notifications]\nquiet_hours = \"22:00-08:00\"").unwrap();
        assert!(c.notifications.enabled);
        assert_eq!(
            parse_quiet_hours(c.notifications.quiet_hours.as_deref().unwrap()),
            Ok((1320, 480))
        );
        assert!(parse_quiet_hours("25:00-08:00").is_err());
        assert!(
            !parse("[notifications]\nenabled = false")
                .unwrap()
                .notifications
                .enabled
        );
    }

    #[test]
    fn unknown_keys_are_errors() {
        let err =
            parse("[profiles.x]\napi_url=\"a\"\nauth_issuer=\"b\"\nclient_id=\"c\"\napi_ulr=\"d\"")
                .unwrap_err();
        assert!(err.contains("api_ulr"), "{err}");
    }
}

#[cfg(test)]
mod ui_default_tests {
    #[test]
    fn update_check_is_on_without_a_ui_section() {
        let c: super::Config = super::from_toml("").unwrap();
        assert!(c.ui.update_check);
        let c: super::Config = super::from_toml("[ui]\ntheme = \"light\"").unwrap();
        assert!(c.ui.update_check);
    }
}
