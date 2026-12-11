//! "A newer outpost is out" (ADR-0012): a check of the latest GitHub release,
//! at most once a day, cached on disk, never in the way. Off with
//! `OUTPOST_NO_UPDATE_CHECK=1` or `[ui] update_check = false`.

use std::time::Duration;

use serde::{Deserialize, Serialize};

const LATEST: &str = "https://api.github.com/repos/ppodolak/outpost/releases/latest";
const DAY: i64 = 86_400;

#[derive(Debug, Default, Serialize, Deserialize)]
struct Cached {
    checked_at: i64,
    latest: Option<String>,
}

fn cache_path() -> std::path::PathBuf {
    crate::paths::state_dir().join("update-check.json")
}

fn read_cache() -> Cached {
    std::fs::read_to_string(cache_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// `1.2.3` (a leading `v` allowed) as numbers; `None` if it is not a version.
fn parse(v: &str) -> Option<Vec<u64>> {
    v.trim()
        .trim_start_matches('v')
        .split(['.', '-'])
        .take(3)
        .map(|p| p.parse().ok())
        .collect()
}

/// `latest` is newer than `current`.
pub fn is_newer(latest: &str, current: &str) -> bool {
    matches!((parse(latest), parse(current)), (Some(l), Some(c)) if l > c)
}

pub fn disabled() -> bool {
    std::env::var_os("OUTPOST_NO_UPDATE_CHECK").is_some_and(|v| !v.is_empty() && v != "0")
}

/// The newer version, if one is out. Asks GitHub when the last check is a day
/// old (3 s at most); otherwise answers from the cache. Any failure is "none".
pub async fn newer_version() -> Option<String> {
    if disabled() {
        return None;
    }
    let current = env!("CARGO_PKG_VERSION");
    let mut cached = read_cache();
    let now = jiff::Timestamp::now().as_second();
    if now - cached.checked_at >= DAY {
        let fetched = async {
            let resp = crate::http_client()
                .get(LATEST)
                .header(reqwest::header::ACCEPT, "application/vnd.github+json")
                .timeout(Duration::from_secs(3))
                .send()
                .await
                .ok()?
                .error_for_status()
                .ok()?;
            let v: serde_json::Value = resp.json().await.ok()?;
            v["tag_name"]
                .as_str()
                .map(|t| t.trim_start_matches('v').to_owned())
        }
        .await;
        // A failed check waits a day too: offline machines are not asked every run.
        cached = Cached {
            checked_at: now,
            latest: fetched.or(cached.latest),
        };
        if let Some(dir) = cache_path().parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(
            cache_path(),
            serde_json::to_string(&cached).unwrap_or_default(),
        );
    }
    cached.latest.filter(|l| is_newer(l, current))
}

/// How this copy was installed, as the command that upgrades it.
pub fn upgrade_command() -> String {
    let exe = std::env::current_exe().unwrap_or_default();
    let exe = exe.to_string_lossy();
    if exe.contains("/Cellar/") || exe.contains("/homebrew/") || exe.contains("linuxbrew") {
        "brew upgrade ppodolak/tap/outpost".into()
    } else if cfg!(windows) {
        "powershell -ExecutionPolicy Bypass -c \"irm https://github.com/ppodolak/outpost/releases/latest/download/outpost-installer.ps1 | iex\"".into()
    } else if exe.contains("/.cargo/bin/") {
        "cargo install --git https://github.com/ppodolak/outpost outpost".into()
    } else {
        "curl -LsSf https://github.com/ppodolak/outpost/releases/latest/download/outpost-installer.sh | sh".into()
    }
}

/// The one-line notice.
pub fn notice(latest: &str) -> String {
    format!(
        "outpost {latest} is out (you have {}). Upgrade: {}",
        env!("CARGO_PKG_VERSION"),
        upgrade_command()
    )
}

#[cfg(test)]
mod tests {
    use super::is_newer;

    #[test]
    fn versions_compare_as_numbers() {
        assert!(is_newer("0.10.0", "0.9.3"));
        assert!(is_newer("v1.0.0", "0.3.0"));
        assert!(!is_newer("0.3.0", "0.3.0"));
        assert!(!is_newer("0.2.9", "0.3.0"));
        assert!(!is_newer("nightly", "0.3.0"));
    }
}
