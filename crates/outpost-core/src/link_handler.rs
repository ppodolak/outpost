//! Receiving the sign-in link from any browser (ADR-0022).
//!
//! Inbox ends the sign-in on an `inbox://auth?code=…` link meant for its
//! desktop app. Without that app, browsers differ: Chrome keeps the page with
//! its "open it manually" link, Safari replaces it with an error. So while
//! `outpost login` waits, and only if nothing on this computer handles
//! `inbox:` links, outpost registers itself for them: the browser hands the
//! link to `outpost handoff-link <url>`, which drops it in a file the waiting
//! login reads. The registration is removed when the login ends, so it never
//! competes with an Inbox app installed later.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Where `outpost handoff-link` leaves the link for the waiting login.
pub fn link_file() -> PathBuf {
    crate::paths::state_dir().join("handoff-link")
}

/// `outpost handoff-link <url>`: what the browser runs. Keeps only a link
/// that carries a code; the waiting login checks it against its verifier.
pub fn receive(url: &str) -> std::io::Result<()> {
    // Any link with a code: the login checks it against its own verifier.
    if !url.contains("code=") {
        return Ok(());
    }
    let path = link_file();
    if let Some(dir) = path.parent() {
        crate::platform::private_dir(dir)?;
    }
    let mut f = crate::platform::private_file()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&path)?;
    std::io::Write::write_all(&mut f, url.as_bytes())
}

fn quiet(cmd: &mut Command) -> bool {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn output(cmd: &mut Command) -> Option<String> {
    let out = cmd
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Something on this computer (normally the Inbox desktop app) already opens
/// `inbox:` links.
pub fn handler_exists() -> bool {
    if cfg!(target_os = "macos") {
        let js = "ObjC.import('AppKit'); var u = $.NSWorkspace.sharedWorkspace.URLForApplicationToOpenURL($.NSURL.URLWithString('inbox://auth')); u.isNil() ? '' : ObjC.unwrap(u.path)";
        output(Command::new("osascript").args(["-l", "JavaScript", "-e", js]))
            .is_some_and(|p| !p.is_empty())
    } else if cfg!(windows) {
        quiet(Command::new("reg").args(["query", r"HKCR\inbox\shell\open\command"]))
    } else {
        output(Command::new("xdg-mime").args(["query", "default", "x-scheme-handler/inbox"]))
            .is_some_and(|d| !d.is_empty())
    }
}

/// A registration that undoes itself when dropped.
pub struct Registration {
    undo: Option<Box<dyn FnOnce() + Send>>,
}

impl Drop for Registration {
    fn drop(&mut self) {
        if let Some(undo) = self.undo.take() {
            undo();
        }
        let _ = std::fs::remove_file(link_file());
    }
}

/// Registers outpost for `inbox:` links if nothing else is, for as long as
/// the returned value lives. `None` when another handler exists or the
/// registration failed (the login then falls back to copying the link).
pub fn register() -> Option<Registration> {
    if handler_exists() {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let _ = std::fs::remove_file(link_file());
    let undo: Box<dyn FnOnce() + Send> = if cfg!(target_os = "macos") {
        register_macos(&exe, "inbox")?
    } else if cfg!(windows) {
        register_windows(&exe)?
    } else {
        register_linux(&exe)?
    };
    Some(Registration { undo: Some(undo) })
}

const LSREGISTER: &str = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";

/// AppleScript string literal: backslashes and quotes escaped.
fn applescript_string(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// macOS hands URLs to apps as Apple events, not arguments, so the handler is
/// a small AppleScript app whose `open location` runs `outpost handoff-link`.
fn register_macos(exe: &Path, scheme: &str) -> Option<Box<dyn FnOnce() + Send>> {
    let app = crate::paths::state_dir().join("Outpost Sign-in.app");
    let _ = std::fs::remove_dir_all(&app);
    std::fs::create_dir_all(app.parent()?).ok()?;
    let script = format!(
        "on open location theURL\n  do shell script quoted form of {} & \" handoff-link \" & quoted form of theURL\nend open location",
        applescript_string(&exe.to_string_lossy())
    );
    if !quiet(
        Command::new("osacompile")
            .arg("-o")
            .arg(&app)
            .args(["-e", &script]),
    ) {
        return None;
    }
    let plist = app.join("Contents/Info.plist");
    let buddy = |cmd: &str| {
        quiet(
            Command::new("/usr/libexec/PlistBuddy")
                .args(["-c", cmd])
                .arg(&plist),
        )
    };
    let _ = buddy("Delete :CFBundleIdentifier");
    let ok = buddy("Add :CFBundleIdentifier string dev.outpost.signin")
        && buddy("Add :LSUIElement bool true")
        && buddy("Add :CFBundleURLTypes array")
        && buddy("Add :CFBundleURLTypes:0 dict")
        && buddy("Add :CFBundleURLTypes:0:CFBundleURLName string outpost sign-in")
        && buddy("Add :CFBundleURLTypes:0:CFBundleURLSchemes array")
        && buddy(&format!(
            "Add :CFBundleURLTypes:0:CFBundleURLSchemes:0 string {scheme}"
        ));
    // osacompile signs the app; the edited Info.plist needs a fresh (ad hoc)
    // signature, or macOS ignores the app's URL types.
    let signed = ok
        && quiet(
            Command::new("codesign")
                .args(["--force", "--sign", "-"])
                .arg(&app),
        );
    if !signed || !quiet(Command::new(LSREGISTER).arg("-f").arg(&app)) {
        let _ = std::fs::remove_dir_all(&app);
        return None;
    }
    Some(Box::new(move || {
        let _ = quiet(Command::new(LSREGISTER).arg("-u").arg(&app));
        let _ = std::fs::remove_dir_all(&app);
    }))
}

/// Per-user registry entry; nothing outside the user's own keys changes.
fn register_windows(exe: &Path) -> Option<Box<dyn FnOnce() + Send>> {
    const KEY: &str = r"HKCU\Software\Classes\inbox";
    let command = format!("\"{}\" handoff-link \"%1\"", exe.display());
    let add = |args: &[&str]| quiet(Command::new("reg").arg("add").args(args).arg("/f"));
    let ok = add(&[KEY, "/ve", "/d", "URL:outpost sign-in"])
        && add(&[KEY, "/v", "URL Protocol", "/d", ""])
        && add(&[&format!(r"{KEY}\shell\open\command"), "/ve", "/d", &command]);
    if !ok {
        let _ = quiet(Command::new("reg").args(["delete", KEY, "/f"]));
        return None;
    }
    Some(Box::new(|| {
        let _ = quiet(Command::new("reg").args(["delete", KEY, "/f"]));
    }))
}

/// A hidden `.desktop` entry, made the `x-scheme-handler/inbox` default.
fn register_linux(exe: &Path) -> Option<Box<dyn FnOnce() + Send>> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"));
    let file = data.join("applications/outpost-signin.desktop");
    std::fs::create_dir_all(file.parent()?).ok()?;
    let exec = exe.to_string_lossy().replace('"', "\\\"");
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=outpost sign-in\nNoDisplay=true\nExec=\"{exec}\" handoff-link %u\nMimeType=x-scheme-handler/inbox;\n"
    );
    std::fs::write(&file, entry).ok()?;
    let _ = quiet(Command::new("update-desktop-database").arg(file.parent()?));
    if !quiet(Command::new("xdg-mime").args([
        "default",
        "outpost-signin.desktop",
        "x-scheme-handler/inbox",
    ])) {
        let _ = std::fs::remove_file(&file);
        return None;
    }
    Some(Box::new(move || {
        let _ = std::fs::remove_file(&file);
        // Drop the default xdg-mime wrote, so no stale entry points at a missing file.
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"));
        let list = config.join("mimeapps.list");
        if let Ok(text) = std::fs::read_to_string(&list) {
            let kept: Vec<&str> = text
                .lines()
                .filter(|l| !l.starts_with("x-scheme-handler/inbox=outpost-signin.desktop"))
                .collect();
            let _ = std::fs::write(&list, kept.join("\n") + "\n");
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Registers a handler for a throwaway scheme, opens a link to it and
    /// checks the link arrives. Needs a desktop session:
    /// `cargo build && cargo test -p outpost-core macos_handler -- --ignored`
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore]
    fn macos_handler_receives_links() {
        let exe =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/outpost");
        let _ = std::fs::remove_file(link_file());
        let undo = register_macos(&exe, "outposttest").expect("registered");
        let code = "Q".repeat(43);
        assert!(quiet(
            Command::new("open").arg(format!("outposttest://auth?code={code}"))
        ));
        let mut got = String::new();
        for _ in 0..50 {
            std::thread::sleep(std::time::Duration::from_millis(200));
            if let Ok(t) = std::fs::read_to_string(link_file()) {
                got = t;
                break;
            }
        }
        undo();
        let _ = std::fs::remove_file(link_file());
        assert_eq!(got, format!("outposttest://auth?code={code}"));
        assert!(
            !crate::paths::state_dir()
                .join("Outpost Sign-in.app")
                .exists()
        );
    }

    #[test]
    fn applescript_strings_are_escaped() {
        assert_eq!(applescript_string(r#"/a "b"\c"#), r#""/a \"b\"\\c""#);
    }
}
