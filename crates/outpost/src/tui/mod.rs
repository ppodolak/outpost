//! Full-screen client (ADR-0008, ADR-0014).

mod app;
mod keymap;
mod markdown;
mod view;

use std::time::Duration;

use crossterm::event::{Event as TermEvent, EventStream, KeyEventKind};
use futures_util::StreamExt;
use outpost_core::cache::Cache;
use outpost_core::model::{Command, Event};
use outpost_core::{Result, demo};
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::mpsc;

use app::App;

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
    run(
        App::new(snapshot, true).with_drafts(drafts),
        cache,
        cmd_tx,
        ev_rx,
    )
    .await
}

async fn run(
    mut app: App,
    mut cache: Option<Cache>,
    commands: mpsc::Sender<Command>,
    mut events: mpsc::Receiver<Event>,
) -> Result<()> {
    // `init` enters the alternate screen and raw mode and installs a panic
    // hook that restores the terminal before the panic message prints.
    let mut terminal = ratatui::init();
    let mut input = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    let mut term = signal(SignalKind::terminate())?;
    let mut hangup = signal(SignalKind::hangup())?;

    let result = loop {
        // ponytail: redraws on every wake-up (≥4/s); add a dirty flag if CPU shows up in profiles.
        if let Err(e) = terminal.draw(|f| view::draw(f, &app)) {
            break Err(e.into());
        }
        let cmds = tokio::select! {
            ev = input.next() => match ev {
                Some(Ok(TermEvent::Key(k))) if k.kind != KeyEventKind::Release => app.on_key(k),
                Some(Ok(_)) => vec![],
                Some(Err(e)) => break Err(e.into()),
                None => break Ok(()),
            },
            Some(ev) = events.recv() => {
                if let Some(c) = cache.as_mut()
                    && let Err(e) = c.apply(&ev)
                {
                    tracing::warn!("cache write failed: {e}");
                }
                app.on_event(ev);
                vec![]
            }
            _ = tick.tick() => {
                app.on_tick();
                vec![]
            }
            _ = term.recv() => break Ok(()),
            _ = hangup.recv() => break Ok(()),
        };
        for c in cmds {
            if commands.send(c).await.is_err() {
                break;
            }
        }
        // ponytail: SQLite calls run on the UI task; they are sub-millisecond at this size. Move to a writer task if profiles show stalls.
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
        if app.quit {
            break Ok(());
        }
    };
    ratatui::restore();
    result
}
