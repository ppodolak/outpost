//! `config.toml` and profile selection (ADR-0007).

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Deserialize;

use crate::{Error, Result, paths};

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub default_profile: Option<String>,
    #[serde(default)]
    pub profiles: BTreeMap<String, Profile>,
    /// Normal-mode key overrides: `"<keys>" = "<action>"` or `"none"` (ADR-0008).
    #[serde(default)]
    pub keys: BTreeMap<String, String>,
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
    /// Only here to refuse it with a useful message.
    #[serde(default)]
    client_secret: Option<toml::Value>,
}

/// A profile together with the name it was selected by.
#[derive(Debug, Clone)]
pub struct Resolved {
    pub name: String,
    pub profile: Profile,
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
        // ponytail: no built-in profiles until the environment URLs are confirmed (ADR-0007).
        let profile = self.profiles.get(&name).cloned().ok_or_else(|| {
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
        assert!(matches!(
            c.resolve_with(Some("prod"), None),
            Err(Error::Config(_))
        ));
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
    fn unknown_keys_are_errors() {
        let err =
            parse("[profiles.x]\napi_url=\"a\"\nauth_issuer=\"b\"\nclient_id=\"c\"\napi_ulr=\"d\"")
                .unwrap_err();
        assert!(err.contains("api_ulr"), "{err}");
    }
}
