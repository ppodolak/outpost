//! Where outpost keeps files (ADR-0007). Config follows XDG on both OSes;
//! state goes to the platform's usual place.

use std::path::PathBuf;

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn xdg(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(fallback))
}

/// `%APPDATA%` / `%LOCALAPPDATA%` on Windows (ADR-0020).
fn windows_dir(var: &str) -> Option<PathBuf> {
    cfg!(windows)
        .then(|| std::env::var_os(var))
        .flatten()
        .filter(|v| !v.is_empty())
        .map(|v| PathBuf::from(v).join("outpost"))
}

pub fn config_dir() -> PathBuf {
    if std::env::var_os("XDG_CONFIG_HOME").is_none()
        && let Some(d) = windows_dir("APPDATA")
    {
        return d;
    }
    xdg("XDG_CONFIG_HOME", ".config").join("outpost")
}

pub fn state_dir() -> PathBuf {
    if let Some(d) = windows_dir("LOCALAPPDATA") {
        return d.join("state");
    }
    if cfg!(target_os = "macos") {
        home().join("Library/Application Support/outpost")
    } else {
        xdg("XDG_STATE_HOME", ".local/state").join("outpost")
    }
}

pub fn cache_dir() -> PathBuf {
    if let Some(d) = windows_dir("LOCALAPPDATA") {
        return d.join("cache");
    }
    if cfg!(target_os = "macos") {
        home().join("Library/Caches/outpost")
    } else {
        xdg("XDG_CACHE_HOME", ".cache").join("outpost")
    }
}
