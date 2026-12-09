//! Where outpost keeps files (ADR-0007). Config follows XDG on both OSes;
//! state goes to the platform's usual place.

use std::path::PathBuf;

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn xdg(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(fallback))
}

pub fn config_dir() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config").join("outpost")
}

pub fn state_dir() -> PathBuf {
    if cfg!(target_os = "macos") {
        home().join("Library/Application Support/outpost")
    } else {
        xdg("XDG_STATE_HOME", ".local/state").join("outpost")
    }
}

pub fn cache_dir() -> PathBuf {
    if cfg!(target_os = "macos") {
        home().join("Library/Caches/outpost")
    } else {
        xdg("XDG_CACHE_HOME", ".cache").join("outpost")
    }
}
