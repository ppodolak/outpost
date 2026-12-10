//! The few things that differ between Unix (macOS, Linux) and Windows
//! (ADR-0020). On Windows, files under the user's profile are private to them
//! already, so the permission helpers do nothing there.

use std::fs::OpenOptions;
use std::path::Path;

/// `OpenOptions` that create a file only its owner can read (0600 on Unix).
pub fn private_file() -> OpenOptions {
    #[allow(unused_mut)]
    let mut o = OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o
}

/// Creates `dir` and makes it private to its owner (0700 on Unix).
pub fn private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Other users can read the file (Unix group/other bits). Always `false` on Windows.
pub fn readable_by_others(meta: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o077 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        false
    }
}

/// Other users can change the file (Unix group/other write bits). Always `false` on Windows.
pub fn writable_by_others(meta: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o022 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        false
    }
}

/// argv that opens `target` (a web address or a file) with the default app.
/// Windows goes through `rundll32` rather than `cmd /c start`, so `&` in an
/// address is not read as a shell operator.
pub fn opener() -> Vec<String> {
    let v: &[&str] = if cfg!(windows) {
        &["rundll32", "url.dll,FileProtocolHandler"]
    } else if cfg!(target_os = "macos") {
        &["open"]
    } else {
        &["xdg-open"]
    };
    v.iter().map(|s| (*s).to_owned()).collect()
}

/// argv whose stdout is the clipboard as text.
pub fn clipboard_text_command() -> Vec<String> {
    let v: &[&str] = if cfg!(windows) {
        &[
            "powershell",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-Clipboard -Raw",
        ]
    } else if cfg!(target_os = "macos") {
        &["pbpaste"]
    } else if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        &["wl-paste", "--no-newline"]
    } else {
        &["xclip", "-selection", "clipboard", "-o"]
    };
    v.iter().map(|s| (*s).to_owned()).collect()
}
