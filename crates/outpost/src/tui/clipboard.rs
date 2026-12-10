//! `:paste-image` (ADR-0015): the clipboard image saved as a PNG to attach.
//! macOS: `osascript` (no extra tools); Linux: `wl-paste` or `xclip`;
//! Windows: PowerShell.

use std::path::PathBuf;
use std::process::{Command, Stdio};

use outpost_core::paths;

fn target() -> std::io::Result<PathBuf> {
    let dir = paths::cache_dir().join("pasted");
    std::fs::create_dir_all(&dir)?;
    let stamp = jiff::ZonedDateTime::now()
        .strftime("%Y%m%d-%H%M%S")
        .to_string();
    Ok(dir.join(format!("clipboard-{stamp}.png")))
}

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(program).is_file()))
}

/// Saves the clipboard image and returns its path, or explains why not.
pub fn save_image() -> Result<PathBuf, String> {
    let path = target().map_err(|e| e.to_string())?;
    if cfg!(target_os = "macos") {
        // The path is ours (cache dir + timestamp), so it needs no AppleScript escaping.
        let script = [
            format!(
                "set f to open for access POSIX file \"{}\" with write permission",
                path.display()
            ),
            "try".into(),
            "write (the clipboard as «class PNGf») to f".into(),
            "on error".into(),
            "close access f".into(),
            "error \"no image\"".into(),
            "end try".into(),
            "close access f".into(),
        ];
        let mut cmd = Command::new("osascript");
        for line in &script {
            cmd.arg("-e").arg(line);
        }
        let ok = cmd
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !ok || std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0) == 0 {
            let _ = std::fs::remove_file(&path);
            return Err("the clipboard holds no image".into());
        }
        return Ok(path);
    }
    if cfg!(windows) {
        // A PowerShell single-quoted string: only `'` needs escaping, as `''`.
        let target = path.display().to_string().replace('\'', "''");
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms; Add-Type -AssemblyName System.Drawing; \
             $i = [System.Windows.Forms.Clipboard]::GetImage(); if ($null -eq $i) {{ exit 1 }}; \
             $i.Save('{target}', [System.Drawing.Imaging.ImageFormat]::Png)"
        );
        let ok = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-STA", "-Command", &script])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !ok || std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0) == 0 {
            let _ = std::fs::remove_file(&path);
            return Err("the clipboard holds no image".into());
        }
        return Ok(path);
    }
    let (program, args): (&str, &[&str]) = if on_path("wl-paste") {
        ("wl-paste", &["--no-newline", "--type", "image/png"])
    } else if on_path("xclip") {
        (
            "xclip",
            &["-selection", "clipboard", "-t", "image/png", "-o"],
        )
    } else {
        return Err("install wl-paste (Wayland) or xclip (X11) to paste images".into());
    };
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    if !out.status.success() || !out.stdout.starts_with(b"\x89PNG") {
        return Err("the clipboard holds no image".into());
    }
    let mut f = outpost_core::platform::private_file()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| e.to_string())?;
    std::io::Write::write_all(&mut f, &out.stdout).map_err(|e| e.to_string())?;
    Ok(path)
}
