//! Full-screen client (ADR-0008, ADR-0014).

mod analytics;
mod app;
pub use analytics::duration as analytics_duration;
mod blocks;
mod clipboard;
mod keymap;
mod markdown;
pub mod media;
pub mod notify;
mod theme;
mod view;

use std::time::Duration;

use crossterm::event::{Event as TermEvent, EventStream, KeyEventKind};
use futures_util::StreamExt;
use outpost_core::cache::Cache;
use outpost_core::config::Resolved;
use outpost_core::graphql::Api;
use outpost_core::live::Live;
use outpost_core::model::{Attachment, Snapshot};
use outpost_core::model::{Command, Event};
use outpost_core::{Result, demo};
use tokio::sync::mpsc;

use app::{App, MediaRequest, Mode};
use media::Media;

/// `:tada:` or `tada` → 🎉; anything else unchanged.
pub fn shortcode(s: &str) -> String {
    let inner = s.trim_matches(':');
    let replaced = markdown::clean(&format!(":{inner}:"));
    if replaced == format!(":{inner}:") {
        s.to_owned()
    } else {
        replaced
    }
}

/// Runs the UI against the built-in demo backend.
pub async fn run_demo() -> Result<()> {
    let snapshot = demo::snapshot(view::now());
    let (cmd_tx, cmd_rx) = mpsc::channel::<Command>(64);
    let (ev_tx, ev_rx) = mpsc::channel::<Event>(256);
    tokio::spawn(demo::run(snapshot.clone(), cmd_rx, ev_tx));
    // The demo gets its own cache file so drafts and search work as they will live.
    let cache = match Cache::open(&Cache::path_for("demo"))
        .and_then(|mut c| c.save_snapshot(&snapshot).map(|()| c))
    {
        Ok(c) => Some(c),
        Err(e) => {
            eprintln!("cache unavailable, continuing without it: {e}");
            None
        }
    };
    let drafts = cache
        .as_ref()
        .and_then(|c| c.drafts().ok())
        .unwrap_or_default();
    // Config is optional for the demo, but key overrides apply and errors are reported.
    let config = outpost_core::config::load()?;
    let keys = config.keys.clone();
    let mut app = App::new(snapshot, true)
        .with_mark_read(config.ui.mark_read)
        .with_drafts(drafts)
        .with_layout(config.sidebar.clone(), config.searches.clone());
    app.keymap = keymap::Keymap::with_overrides(&keys).map_err(outpost_core::Error::Config)?;
    app.notify = notify_settings(&config.notifications)?;
    theme::init(config.ui.theme.as_deref()).map_err(outpost_core::Error::Config)?;
    let (_err_tx, err_rx) = mpsc::channel(8);
    run(app, cache, cmd_tx, ev_rx, err_rx, None).await
}

/// Runs the UI against Inbox (ADR-0003). Starts from the cache when there is
/// one, so the UI is usable at once and offline; the backend connects in the
/// background and replaces the data when it has loaded.
pub async fn run_live(resolved: Resolved) -> Result<()> {
    let api = Api::new(outpost_core::http_client(), resolved.clone());
    // Fail early, before the alternate screen, when there is no live session:
    // the caller then offers to sign in. One tiny query also renews a web session.
    api.execute("{ __typename }", serde_json::json!({})).await?;
    let cache = match Cache::open(&Cache::path_for(&resolved.name)) {
        Ok(c) => Some(c),
        Err(e) => {
            eprintln!("cache unavailable, continuing without it: {e}");
            None
        }
    };
    let cached = cache
        .as_ref()
        .and_then(|c| c.load_snapshot().ok().flatten());
    let drafts = cache
        .as_ref()
        .and_then(|c| c.drafts().ok())
        .unwrap_or_default();

    let (cmd_tx, cmd_rx) = mpsc::channel::<Command>(64);
    let (ev_tx, ev_rx) = mpsc::channel::<Event>(256);
    let (err_tx, err_rx) = mpsc::channel::<String>(8);
    let initial = match cached {
        Some(snap) => snap,
        None => {
            eprintln!("Loading {} …", resolved.profile.api_url);
            Snapshot::default()
        }
    };
    let backend_api = api.clone();
    let backend_profile = resolved.name.clone();
    tokio::spawn(async move {
        let mut backoff = 1;
        loop {
            match Live::connect(backend_api.clone()).await {
                Ok((live, snap)) => {
                    if ev_tx.send(Event::Resynced(snap)).await.is_err() {
                        return;
                    }
                    // A second connection to the cache for the outbox; SQLite WAL allows both.
                    let store = Cache::open(&Cache::path_for(&backend_profile)).ok();
                    live.run(cmd_rx, ev_tx, err_tx, store).await;
                    return;
                }
                Err(e) => {
                    let _ = err_tx
                        .send(format!("offline, retrying in {backoff}s: {e}"))
                        .await;
                    tokio::time::sleep(Duration::from_secs(backoff)).await;
                    backoff = (backoff * 2).min(60);
                }
            }
        }
    });

    let config = outpost_core::config::load()?;
    let keys = config.keys.clone();
    let mut app = App::new(initial, false)
        .with_mark_read(config.ui.mark_read)
        .with_drafts(drafts)
        .with_layout(config.sidebar.clone(), config.searches.clone());
    app.profiles = config.profiles.keys().cloned().collect();
    app.profile = resolved.name.clone();
    app.web_url = resolved.profile.web_url();
    app.replies = config.replies.clone();
    app.keymap = keymap::Keymap::with_overrides(&keys).map_err(outpost_core::Error::Config)?;
    app.notify = notify_settings(&config.notifications)?;
    theme::init(config.ui.theme.as_deref()).map_err(outpost_core::Error::Config)?;
    run(app, cache, cmd_tx, ev_rx, err_rx, Some(api)).await
}

async fn run(
    mut app: App,
    mut cache: Option<Cache>,
    commands: mpsc::Sender<Command>,
    mut events: mpsc::Receiver<Event>,
    mut errors: mpsc::Receiver<String>,
    api: Option<Api>,
) -> Result<()> {
    // A newer release, looked up in the background (at most once a day).
    let (update_tx, mut update_rx) = mpsc::channel::<String>(1);
    if outpost_core::config::load()
        .map(|c| c.ui.update_check)
        .unwrap_or(true)
    {
        tokio::spawn(async move {
            if let Some(v) = outpost_core::update::newer_version().await {
                let _ = update_tx.send(v).await;
            }
        });
    }
    // `init` enters the alternate screen and raw mode and installs a panic
    // hook that restores the terminal before the panic message prints.
    if !std::io::IsTerminal::is_terminal(&std::io::stdout()) {
        return Err(outpost_core::Error::Config(
            "the full-screen client needs a terminal; use the subcommands in scripts".into(),
        ));
    }
    let mut terminal = ratatui::try_init()?;
    // Graphics detection queries the terminal, so it runs before input is read.
    let mut media = Media::new(Media::detect(), app.demo);
    let config = outpost_core::config::load().unwrap_or_default();
    MOUSE.store(config.ui.mouse, std::sync::atomic::Ordering::Relaxed);
    let _ = crossterm::execute!(std::io::stdout(), crossterm::event::EnableFocusChange);
    input_modes(true);
    let notifier = config.notifications.command.clone();
    let hooks = crate::events::Hooks::new(crate::events::load_hooks(&config.hooks).unwrap_or_else(
        |e| {
            app.flash = Some((format!("hooks disabled: {e}"), std::time::Instant::now()));
            vec![]
        },
    ));
    let mut input = EventStream::new();
    let mut last_unread_save = std::time::Instant::now();
    let mut stop = stop_signals()?;
    // Finished downloads: the attachment, and the action waiting for it.
    let (dl_tx, mut dl_rx) = mpsc::unbounded_channel::<DownloadDone>();

    let result = loop {
        // ponytail: redraws on every wake-up (≥4/s); add a dirty flag if CPU shows up in profiles.
        if let Err(e) = terminal.draw(|f| view::draw(f, &app, &mut media)) {
            break Err(e.into());
        }
        // A picture moved or went away: clear its old pixels with a full repaint.
        let stale = media.stale_images();
        if !stale.is_empty() {
            let redraw = drop_pictures(&mut terminal, &stale).and_then(|_| {
                terminal
                    .draw(|f| view::draw(f, &app, &mut media))
                    .map(|_| ())
            });
            if let Err(e) = redraw {
                break Err(e.into());
            }
        }
        let cmds = tokio::select! {
            ev = input.next() => match ev {
                Some(Ok(TermEvent::Key(k))) if k.kind != KeyEventKind::Release => app.on_key(k),
                Some(Ok(TermEvent::FocusGained)) => {
                    app.focused = true;
                    vec![]
                }
                Some(Ok(TermEvent::FocusLost)) => {
                    app.focused = false;
                    vec![]
                }
                Some(Ok(TermEvent::Mouse(m))) => {
                    use crossterm::event::{MouseButton, MouseEventKind};
                    match m.kind {
                        // A click on an image opens it full size; in the viewer, a click closes it.
                        MouseEventKind::Down(MouseButton::Left) if app.mode == Mode::Viewer => {
                            app.on_key(crossterm::event::KeyEvent::from(crossterm::event::KeyCode::Esc))
                        }
                        // A click on an image, a file or a link opens it.
                        MouseEventKind::Down(MouseButton::Left) => {
                            match media.click_at(m.column, m.row) {
                                Some(media::Click::File(a)) => app.open_image(a),
                                Some(media::Click::Url(u)) => {
                                    app.media_requests.push(MediaRequest::OpenUrl(u));
                                }
                                None => {}
                            }
                            vec![]
                        }
                        MouseEventKind::ScrollUp => app.on_scroll(true),
                        MouseEventKind::ScrollDown => app.on_scroll(false),
                        _ => vec![],
                    }
                }
                Some(Ok(TermEvent::Paste(text))) => {
                    app.on_paste(&text);
                    vec![]
                }
                Some(Ok(_)) => vec![],
                Some(Err(e)) => break Err(e.into()),
                None => break Ok(()),
            },
            Some(msg) = errors.recv() => {
                app.flash = Some((msg, std::time::Instant::now()));
                vec![]
            }
            Some(version) = update_rx.recv() => {
                app.flash = Some((outpost_core::update::notice(&version), std::time::Instant::now()));
                app.update_available = Some(version);
                vec![]
            }
            Some((a, then, failed)) = dl_rx.recv() => {
                media.ready(&a.id);
                match (failed, then) {
                    (Some(e), Some(_)) => app.flash = Some((format!("could not download {}: {e}", a.name), std::time::Instant::now())),
                    (None, Some(req)) => app.media_requests.push(req),
                    _ => {}
                }
                vec![]
            }
            Some(ev) = events.recv() => {
                if !hooks.is_empty() {
                    let kinds = crate::events::kinds(&ev, &app.data);
                    if let Some(v) = crate::events::envelope(&ev, &kinds) {
                        hooks.fire(&kinds, &v);
                    }
                }
                if let Some(c) = cache.as_mut()
                    && let Err(e) = c.apply(&ev)
                {
                    tracing::warn!("cache write failed: {e}");
                }
                app.on_event(ev);
                vec![]
            }
            // Animated GIFs in the viewer need frames faster than the 250 ms tick.
            _ = tokio::time::sleep(next_wake(&app, &media)) => {
                app.on_tick();
                // ponytail: rewrites unread state every 5 s whether or not it changed; a few rows, fine.
                if last_unread_save.elapsed() >= Duration::from_secs(5) && !app.demo {
                    last_unread_save = std::time::Instant::now();
                    if let Some(c) = cache.as_mut() {
                        let _ = c.save_unread(&app.data.channels, &app.data.tickets);
                    }
                }
                vec![]
            }
            _ = stop.recv() => break Ok(()),
        };
        let mut cmds = cmds;
        cmds.extend(app.load_requests());
        for c in cmds {
            if commands.send(c).await.is_err() {
                break;
            }
        }
        // ponytail: SQLite calls run on the UI task; they are sub-millisecond at this size. Move to a writer task if profiles show stalls.
        for mut n in std::mem::take(&mut app.notices) {
            match (&api, n.avatar.clone()) {
                // Fetch the sender's picture first (cached on disk), then show.
                (Some(api), Some((user, url))) => {
                    let (api, notifier) = (api.clone(), notifier.clone());
                    tokio::spawn(async move {
                        let file = url.rsplit('/').next().unwrap_or_default();
                        let a = Attachment {
                            id: format!("avatar-{user}-{file}"),
                            name: "avatar".into(),
                            size: 0,
                            mime: "image".into(),
                            url: Some(url),
                        };
                        let cached = media::cached_path(&a);
                        n.image = if cached.is_file() {
                            Some(cached)
                        } else {
                            media::download(&api, &a).await.ok()
                        }
                        .and_then(|p| media::as_png(&p));
                        notify::deliver(&n, notifier.as_deref());
                    });
                }
                _ => notify::deliver(&n, notifier.as_deref()),
            }
        }
        for req in std::mem::take(&mut app.media_requests) {
            let a = match &req {
                MediaRequest::OpenUrl(u) => {
                    let msg = match media::open_url(u) {
                        Ok(()) => format!("opened {u}"),
                        Err(e) => e.to_string(),
                    };
                    app.flash = Some((msg, std::time::Instant::now()));
                    continue;
                }
                MediaRequest::Save(a)
                | MediaRequest::OpenExternal(a)
                | MediaRequest::Preview(a) => a.clone(),
            };
            match &api {
                // Not on disk yet: download, then run the action.
                Some(api) if !media.is_local(&a) => spawn_download(api, a, Some(req), &dl_tx),
                _ => handle_media(&mut app, &media, req),
            }
        }
        if let Some(api) = &api {
            for a in media.take_wanted() {
                spawn_download(api, a, None, &dl_tx);
            }
        }
        if app.mode != Mode::Viewer {
            media.close_viewer();
        }
        if let Some(c) = cache.as_mut() {
            for (key, text) in app.take_dirty_drafts() {
                let _ = c.set_draft(&key, &text);
            }
            if let Some(q) = app.search_request.take() {
                let found = c.search(&q, 50).unwrap_or_default();
                app.set_results(found);
            }
        } else if app.search_request.take().is_some() {
            app.set_results(vec![]);
        }
        if app.paste_image_request {
            app.paste_image_request = false;
            match clipboard::save_image() {
                Ok(path) => app.attach_pasted(&path),
                Err(e) => app.flash = Some((e, std::time::Instant::now())),
            }
        }
        if app.editor_request {
            app.editor_request = false;
            match edit_in_editor(&mut terminal, &app.composer) {
                Ok(Some(text)) => app.set_composer_from_editor(text),
                Ok(None) => {
                    app.editor_failed();
                    app.flash = Some((
                        "editor exited with an error; composer unchanged".into(),
                        std::time::Instant::now(),
                    ))
                }
                Err(e) => {
                    app.editor_failed();
                    app.flash = Some((
                        format!("could not run the editor: {e}"),
                        std::time::Instant::now(),
                    ))
                }
            }
        }
        if app.suspend {
            app.suspend = false;
            suspend(&mut terminal);
        }
        if app.quit || app.switch_to.is_some() {
            break Ok(());
        }
    };
    input_modes(false);
    let _ = crossterm::execute!(std::io::stdout(), crossterm::event::DisableFocusChange);
    ratatui::restore();
    if let Some(profile) = app.switch_to.take() {
        // Restart on the other profile: credentials and cache are per profile already.
        let exe = std::env::current_exe()?;
        let mut cmd = std::process::Command::new(exe);
        cmd.arg("--profile").arg(&profile);
        #[cfg(unix)]
        let err = std::os::unix::process::CommandExt::exec(&mut cmd);
        // No exec on Windows: run the new client in this console and pass on how it ended.
        #[cfg(not(unix))]
        let err = match cmd.status() {
            Ok(s) => std::process::exit(s.code().unwrap_or(1)),
            Err(e) => e,
        };
        return Err(outpost_core::Error::Other(anyhow::anyhow!(
            "could not switch to {profile}: {err}"
        )));
    }
    result
}

type DownloadDone = (Attachment, Option<MediaRequest>, Option<String>);

fn spawn_download(
    api: &Api,
    a: Attachment,
    then: Option<MediaRequest>,
    done: &mpsc::UnboundedSender<DownloadDone>,
) {
    let api = api.clone();
    let done = done.clone();
    tokio::spawn(async move {
        let failed = media::download(&api, &a).await.err().map(|e| e.to_string());
        let _ = done.send((a, then, failed));
    });
}

fn next_wake(app: &App, media: &Media) -> Duration {
    let tick = Duration::from_millis(250);
    match (app.mode, media.next_frame_in()) {
        (Mode::Viewer, Some(d)) => d.min(tick),
        // GIFs playing inline in the chat.
        _ => media.next_inline_frame_in().map_or(tick, |d| d.min(tick)),
    }
}

fn handle_media(app: &mut App, media: &Media, req: MediaRequest) {
    let say = |app: &mut App, msg: String| app.flash = Some((msg, std::time::Instant::now()));
    match req {
        MediaRequest::OpenUrl(_) => {}
        MediaRequest::Save(a) => match media.save(&a) {
            Ok(path) => say(app, format!("saved {}", path.display())),
            Err(e) => say(app, format!("could not save {}: {e}", a.name)),
        },
        MediaRequest::OpenExternal(a) => match media.open_external(&a) {
            Ok(_) => say(app, format!("opened {}", a.name)),
            Err(e) => say(app, format!("could not open {}: {e}", a.name)),
        },
        MediaRequest::Preview(a) => match media.text(&a) {
            Ok(text) => {
                let lang = a
                    .name
                    .rsplit_once('.')
                    .map(|(_, e)| e.to_owned())
                    .unwrap_or_default();
                app.set_preview(a.name.clone(), lang, text);
            }
            Err(e) => say(app, format!("{e}")),
        },
    }
}

/// ctrl-e (ADR-0010): hands the terminal to `$VISUAL` / `$EDITOR` / `vi` on a
/// private temp file holding the composer. `None` when the editor failed.
fn edit_in_editor(
    terminal: &mut ratatui::DefaultTerminal,
    text: &str,
) -> std::io::Result<Option<String>> {
    use std::io::Write;
    let path =
        std::env::temp_dir().join(format!("outpost-{}-{}.md", std::process::id(), view::now()));
    let mut f = outpost_core::platform::private_file()
        .write(true)
        .create_new(true)
        .open(&path)?;
    f.write_all(text.as_bytes())?;
    drop(f);
    let editor = std::env::var("VISUAL")
        .or_else(|_| std::env::var("EDITOR"))
        .unwrap_or_else(|_| if cfg!(windows) { "notepad" } else { "vi" }.into());
    let mut argv = editor.split_whitespace();
    let program = argv.next().unwrap_or("vi").to_owned();
    input_modes(false);
    ratatui::restore();
    // argv, not a shell: `code -w` works, shell syntax in $EDITOR does not.
    let status = std::process::Command::new(&program)
        .args(argv)
        .arg(&path)
        .status();
    *terminal = ratatui::init();
    input_modes(true);
    let _ = repaint(terminal);
    let result = match status {
        Ok(s) if s.success() => Some(std::fs::read_to_string(&path)?),
        Ok(_) => None,
        Err(e) => {
            let _ = std::fs::remove_file(&path);
            return Err(e);
        }
    };
    let _ = std::fs::remove_file(&path);
    Ok(result)
}

/// SIGTERM / SIGHUP on Unix, closing the console on Windows: quit cleanly.
struct StopSignals {
    #[cfg(unix)]
    term: tokio::signal::unix::Signal,
    #[cfg(unix)]
    hangup: tokio::signal::unix::Signal,
    #[cfg(windows)]
    close: tokio::signal::windows::CtrlClose,
}

impl StopSignals {
    async fn recv(&mut self) {
        #[cfg(unix)]
        tokio::select! {
            _ = self.term.recv() => {}
            _ = self.hangup.recv() => {}
        }
        #[cfg(windows)]
        self.close.recv().await;
    }
}

fn stop_signals() -> std::io::Result<StopSignals> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        Ok(StopSignals {
            term: signal(SignalKind::terminate())?,
            hangup: signal(SignalKind::hangup())?,
        })
    }
    #[cfg(windows)]
    {
        Ok(StopSignals {
            close: tokio::signal::windows::ctrl_close()?,
        })
    }
}

/// `[ui] mouse`: clicks and the wheel go to outpost (true) or stay the terminal's.
static MOUSE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Bracketed paste (and the mouse, when enabled) on while outpost owns the
/// screen; off for the editor, a suspend and at exit.
fn input_modes(on: bool) {
    use crossterm::event::{
        DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    };
    let mouse = MOUSE.load(std::sync::atomic::Ordering::Relaxed);
    let mut out = std::io::stdout();
    let _ = match (on, mouse) {
        (true, true) => crossterm::execute!(out, EnableBracketedPaste, EnableMouseCapture),
        (true, false) => crossterm::execute!(out, EnableBracketedPaste),
        (false, _) => crossterm::execute!(out, DisableBracketedPaste, DisableMouseCapture),
    };
}

/// ctrl-z: give the terminal back, stop until `fg`, then take it again.
/// Windows has no job control, so there it only says so.
#[cfg(not(unix))]
fn suspend(_terminal: &mut ratatui::DefaultTerminal) {}

/// ctrl-z: give the terminal back, stop until `fg`, then take it again.
#[cfg(unix)]
fn suspend(terminal: &mut ratatui::DefaultTerminal) {
    input_modes(false);
    ratatui::restore();
    // POSIX job control: stop ourselves; `kill` returns once the shell sends SIGCONT.
    let _ = std::process::Command::new("kill")
        .args(["-TSTP", &std::process::id().to_string()])
        .status();
    *terminal = ratatui::init();
    input_modes(true);
    let _ = repaint(terminal);
}

/// Clears the screen and makes the next draw repaint everything. Not
/// `Terminal::clear`: that asks the terminal where the cursor is, and the key
/// reader swallows the answer ("The cursor position could not be read within a
/// normal duration"). A resize to the same size clears without asking.
fn repaint(terminal: &mut ratatui::DefaultTerminal) -> std::io::Result<()> {
    let size = terminal.size()?;
    terminal.resize(ratatui::layout::Rect::new(0, 0, size.width, size.height))
}

/// Removes pictures from where they were, then repaints. Clearing alone is
/// not enough in Warp: it keeps inline pictures through `ESC[2J` and `ESC[nX`,
/// but text written over a picture replaces it.
fn drop_pictures(
    terminal: &mut ratatui::DefaultTerminal,
    stale: &[ratatui::layout::Rect],
) -> std::io::Result<()> {
    use crossterm::{cursor::MoveTo, style::Print};
    use std::io::Write;
    let screen = terminal.size()?;
    let screen = ratatui::layout::Rect::new(0, 0, screen.width, screen.height);
    let out = terminal.backend_mut();
    for r in stale.iter().map(|r| r.intersection(screen)) {
        let blank = " ".repeat(r.width as usize);
        for y in r.top()..r.bottom() {
            crossterm::queue!(out, MoveTo(r.x, y), Print(&blank))?;
        }
    }
    out.flush()?;
    repaint(terminal)
}

fn notify_settings(n: &outpost_core::config::Notifications) -> Result<app::NotifySettings> {
    let quiet = match &n.quiet_hours {
        Some(q) => {
            Some(outpost_core::config::parse_quiet_hours(q).map_err(outpost_core::Error::Config)?)
        }
        None => None,
    };
    Ok(app::NotifySettings {
        enabled: n.enabled,
        quiet,
    })
}
