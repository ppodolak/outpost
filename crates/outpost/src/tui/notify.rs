//! Desktop notifications (ADR-0013): macOS Notification Center through
//! `osascript`, `notify-send` on Linux, the terminal bell otherwise, or the
//! user's own command. Programs get argv, never a shell line.

use std::io::Write;
use std::process::{Command, Stdio};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// Who, and where: "Anna · #Backend", or "Anna" for a DM.
    pub title: String,
    /// Why: "mentioned you", "direct message", … (macOS shows it under the title).
    pub subtitle: String,
    /// The beginning of the message.
    pub body: String,
    /// The author's picture: (user id, download address). Fetched before delivery.
    pub avatar: Option<(String, String)>,
    /// The picture on disk, once fetched.
    pub image: Option<std::path::PathBuf>,
}

/// AppleScript string literal contents: backslash and quote escaped,
/// control characters dropped.
fn applescript(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .flat_map(|c| match c {
            '\\' => vec!['\\', '\\'],
            '"' => vec!['\\', '"'],
            c => vec![c],
        })
        .collect()
}

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(program).is_file()))
}

/// The argv that shows `n`, or `None` for the terminal bell.
pub fn command_for(n: &Notice, custom: Option<&[String]>) -> Option<Vec<String>> {
    command_with(n, custom, true)
}

fn command_with(n: &Notice, custom: Option<&[String]>, pictures: bool) -> Option<Vec<String>> {
    // Without a subtitle line (notify-send, own commands) it goes in the title.
    let full_title = if n.subtitle.is_empty() {
        n.title.clone()
    } else {
        format!("{} — {}", n.title, n.subtitle)
    };
    if let Some(argv) = custom.filter(|a| !a.is_empty()) {
        let mut v = argv.to_vec();
        v.push(full_title);
        v.push(n.body.clone());
        return Some(v);
    }
    let image = n.image.as_ref().map(|p| p.display().to_string());
    if cfg!(target_os = "macos") {
        // osascript cannot show a picture; terminal-notifier (Homebrew) can.
        if pictures && on_path("terminal-notifier") {
            let mut v: Vec<String> = [
                "terminal-notifier",
                "-title",
                &n.title,
                "-subtitle",
                &n.subtitle,
                "-message",
                &n.body,
            ]
            .map(String::from)
            .into();
            if let Some(img) = image {
                v.extend(["-contentImage".into(), img]);
            }
            return Some(v);
        }
        let script = format!(
            "display notification \"{}\" with title \"{}\" subtitle \"{}\"",
            applescript(&n.body),
            applescript(&n.title),
            applescript(&n.subtitle)
        );
        return Some(vec!["osascript".into(), "-e".into(), script]);
    }
    on_path("notify-send").then(|| {
        let mut v = vec!["notify-send".into(), "--app-name=outpost".into()];
        v.extend(image.map(|i| format!("--icon={i}")));
        v.extend([full_title, n.body.clone()]);
        v
    })
}

/// Shows the notice without blocking the UI.
pub fn deliver(n: &Notice, custom: Option<&[String]>) {
    let Some(argv) = command_for(n, custom) else {
        return bell();
    };
    let fallback = (argv[0] == "terminal-notifier")
        .then(|| command_with(n, None, false))
        .flatten();
    // Waited for on a thread: no zombie, and a terminal-notifier that macOS
    // has not allowed yet falls back to the plain banner.
    std::thread::spawn(move || {
        if !run(&argv) {
            match fallback {
                Some(f) if run(&f) => {}
                _ => bell(),
            }
        }
    });
}

fn run(argv: &[String]) -> bool {
    Command::new(&argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .inspect_err(|e| tracing::debug!("notifier {}: {e}", argv[0]))
        .is_ok_and(|s| s.success())
}

fn bell() {
    let mut out = std::io::stdout();
    let _ = out.write_all(b"\x07");
    let _ = out.flush();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applescript_cannot_be_broken_out_of() {
        let n = Notice {
            title: "anna \"x\"".into(),
            subtitle: String::new(),
            avatar: None,
            image: None,
            body: "\" & do shell script \"rm -rf ~\" & \"\x1b[2J".into(),
        };
        let argv = command_for(&n, None);
        if let Some(argv) = argv.filter(|a| a[0] == "osascript") {
            let script = &argv[2];
            assert_eq!(
                script,
                "display notification \"\\\" & do shell script \\\"rm -rf ~\\\" & \\\"[2J\" with title \"anna \\\"x\\\"\" subtitle \"\""
            );
        }
    }

    #[test]
    fn delivery_runs_the_custom_command() {
        let out = std::env::temp_dir().join(format!("outpost-notify-{}", std::process::id()));
        let script = format!("printf '%s|%s' \"$1\" \"$2\" > '{}'", out.display());
        let n = Notice {
            title: "anna".into(),
            subtitle: String::new(),
            avatar: None,
            image: None,
            body: "hi \"there\"".into(),
        };
        deliver(
            &n,
            Some(&[
                "sh".to_owned(),
                "-c".to_owned(),
                script,
                "notifier".to_owned(),
            ]),
        );
        let mut got = String::new();
        for _ in 0..100 {
            got = std::fs::read_to_string(&out).unwrap_or_default();
            if got.ends_with('"') {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(got, "anna|hi \"there\"");
        let _ = std::fs::remove_file(out);
    }

    #[test]
    fn custom_command_gets_title_and_body_as_arguments() {
        let n = Notice {
            title: "t".into(),
            subtitle: String::new(),
            avatar: None,
            image: None,
            body: "b; rm -rf ~".into(),
        };
        let argv = command_for(&n, Some(&["my-notify".to_owned(), "--urgent".to_owned()])).unwrap();
        assert_eq!(argv, vec!["my-notify", "--urgent", "t", "b; rm -rf ~"]);
    }
}
