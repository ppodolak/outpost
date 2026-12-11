//! Credentials: OS keyring first, 0600 file as fallback (ADR-0005).
//!
//! Two entries per profile: `<profile>` holds the token set as JSON,
//! `<profile>/client-secret` holds the OIDC client secret. Values never
//! reach logs: `Tokens` has no `Debug`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use crate::{Error, Result, paths};

const SERVICE: &str = "outpost";

#[derive(Clone, Serialize, Deserialize)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    /// Unix seconds.
    pub expires_at: u64,
    pub email: Option<String>,
    /// Inbox web session cookies (`name=value; …`), the way Inbox's desktop app
    /// stays signed in (ADR-0021). The server renews the session and the
    /// tokens inside it; `access_token` is unused then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cookie: Option<String>,
}

/// Applies `Set-Cookie` headers to a `name=value; …` jar: new values replace
/// old ones, and expired or emptied cookies are dropped. Order is kept.
pub fn merge_cookies<'a>(jar: &str, set_cookies: impl IntoIterator<Item = &'a str>) -> String {
    let mut pairs: Vec<(String, String)> = jar
        .split(';')
        .filter_map(|p| p.trim().split_once('='))
        .map(|(n, v)| (n.to_owned(), v.to_owned()))
        .collect();
    for header in set_cookies {
        let mut parts = header.split(';');
        let Some((name, value)) = parts.next().and_then(|p| p.trim().split_once('=')) else {
            continue;
        };
        let attrs: Vec<String> = parts.map(|a| a.trim().to_ascii_lowercase()).collect();
        let gone = value.is_empty()
            || attrs
                .iter()
                .any(|a| a == "max-age=0" || a.starts_with("max-age=-"))
            || attrs
                .iter()
                .any(|a| a.starts_with("expires=thu, 01 jan 1970"));
        pairs.retain(|(n, _)| n != name.trim());
        if !gone {
            pairs.push((name.trim().to_owned(), value.trim().to_owned()));
        }
    }
    pairs
        .iter()
        .map(|(n, v)| format!("{n}={v}"))
        .collect::<Vec<_>>()
        .join("; ")
}

pub fn secret_account(profile: &str) -> String {
    format!("{profile}/client-secret")
}

pub async fn load_tokens(profile: &str) -> Result<Option<Tokens>> {
    match load(profile.to_owned()).await? {
        Some(json) => serde_json::from_str(&json).map(Some).map_err(|e| {
            Error::Config(format!(
                "stored credentials for `{profile}` are unreadable ({e}); run `outpost login`"
            ))
        }),
        None => Ok(None),
    }
}

pub async fn save_tokens(profile: &str, tokens: &Tokens) -> Result<()> {
    let json = serde_json::to_string(tokens).map_err(anyhow::Error::from)?;
    save(profile.to_owned(), json).await
}

// Keyring calls block (and on Linux may drive their own D-Bus runtime), so
// they always run on the blocking pool.
/// What this process already read or wrote, so the keychain is asked once
/// per run, not on every API call (each keychain read can mean a password
/// prompt on macOS).
fn memo() -> &'static std::sync::Mutex<std::collections::HashMap<String, Option<String>>> {
    static MEMO: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, Option<String>>>,
    > = std::sync::OnceLock::new();
    MEMO.get_or_init(Default::default)
}

pub async fn load(account: String) -> Result<Option<String>> {
    if let Some(v) = memo().lock().ok().and_then(|m| m.get(&account).cloned()) {
        return Ok(v);
    }
    let key = account.clone();
    let v = blocking(move || load_sync(&account)).await?;
    if let Ok(mut m) = memo().lock() {
        m.insert(key, v.clone());
    }
    Ok(v)
}

pub async fn save(account: String, value: String) -> Result<()> {
    let (key, val) = (account.clone(), value.clone());
    blocking(move || save_sync(&account, &value)).await?;
    if let Ok(mut m) = memo().lock() {
        m.insert(key, Some(val));
    }
    Ok(())
}

pub async fn delete(account: String) -> Result<()> {
    let key = account.clone();
    blocking(move || delete_sync(&account)).await?;
    if let Ok(mut m) = memo().lock() {
        m.insert(key, None);
    }
    Ok(())
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| Error::Other(e.into()))?
}

fn file_only() -> bool {
    std::env::var("OUTPOST_CREDENTIAL_STORE").is_ok_and(|v| v == "file")
}

fn entry(account: &str) -> keyring::Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, account)
}

fn load_sync(account: &str) -> Result<Option<String>> {
    if !file_only() {
        match entry(account).and_then(|e| e.get_password()) {
            Ok(v) => return Ok(Some(v)),
            Err(keyring::Error::NoEntry) => {}
            Err(e) => tracing::debug!("keyring read failed, trying file: {e}"),
        }
    }
    file_load(&cred_dir(), account)
}

fn save_sync(account: &str, value: &str) -> Result<()> {
    if !file_only() {
        match entry(account).and_then(|e| e.set_password(value)) {
            Ok(()) => {
                // A stale fallback copy would shadow nothing, but would linger on disk.
                let _ = file_delete(&cred_dir(), account);
                return Ok(());
            }
            Err(e) => announce_fallback(&e),
        }
    }
    file_save(&cred_dir(), account, value)
}

fn delete_sync(account: &str) -> Result<()> {
    if !file_only() {
        match entry(account).and_then(|e| e.delete_credential()) {
            Ok(()) | Err(keyring::Error::NoEntry) => {}
            Err(e) => tracing::debug!("keyring delete failed: {e}"),
        }
    }
    file_delete(&cred_dir(), account)
}

fn announce_fallback(e: &keyring::Error) {
    static ONCE: AtomicBool = AtomicBool::new(false);
    if !ONCE.swap(true, Ordering::Relaxed) {
        eprintln!(
            "No keyring available ({e}); storing credentials in {} (mode 0600).",
            cred_dir().display()
        );
    }
}

fn cred_dir() -> PathBuf {
    paths::state_dir().join("credentials")
}

fn file_path(dir: &Path, account: &str) -> PathBuf {
    dir.join(format!("{}.json", account.replace('/', "__")))
}

fn file_load(dir: &Path, account: &str) -> Result<Option<String>> {
    let path = file_path(dir, account);
    let meta = match fs::metadata(&path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    if crate::platform::readable_by_others(&meta) {
        return Err(Error::Config(format!(
            "{0} is accessible by other users; refusing to read it. Run `chmod 600 {0}`.",
            path.display()
        )));
    }
    Ok(Some(fs::read_to_string(path)?))
}

fn file_save(dir: &Path, account: &str, value: &str) -> Result<()> {
    crate::platform::private_dir(dir)?;
    let path = file_path(dir, account);
    let tmp = path.with_extension("tmp");
    let mut f = crate::platform::private_file()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&tmp)?;
    f.write_all(value.as_bytes())?;
    f.sync_all()?;
    fs::rename(tmp, path)?;
    Ok(())
}

fn file_delete(dir: &Path, account: &str) -> Result<()> {
    match fs::remove_file(file_path(dir, account)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

// The only test checks Unix file modes.
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn file_round_trip_and_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().join("credentials");
        file_save(&d, "prod/client-secret", "s3cret").unwrap();
        let path = file_path(&d, "prod/client-secret");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(&d).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            file_load(&d, "prod/client-secret").unwrap().as_deref(),
            Some("s3cret")
        );

        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(
            file_load(&d, "prod/client-secret"),
            Err(Error::Config(_))
        ));

        file_delete(&d, "prod/client-secret").unwrap();
        file_delete(&d, "prod/client-secret").unwrap();
        assert!(file_load(&d, "prod/client-secret").unwrap().is_none());
    }
}

#[cfg(test)]
mod cookie_tests {
    use super::merge_cookies;

    #[test]
    fn set_cookie_updates_the_jar() {
        let jar = merge_cookies(
            "",
            [
                "appSession.0=aaa; Path=/; HttpOnly; Secure",
                "appSession.1=bbb; Path=/",
            ],
        );
        assert_eq!(jar, "appSession.0=aaa; appSession.1=bbb");
        // Rolled session: one chunk now, the old second chunk cleared.
        let jar = merge_cookies(
            &jar,
            [
                "appSession.0=ccc; Path=/",
                "appSession.1=; Max-Age=0; Path=/",
                "other=x; Expires=Thu, 01 Jan 1970 00:00:00 GMT",
            ],
        );
        assert_eq!(jar, "appSession.0=ccc");
    }
}
