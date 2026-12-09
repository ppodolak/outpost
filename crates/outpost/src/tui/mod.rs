//! Full-screen client (ADR-0008, ADR-0014).

mod app;
mod keymap;
mod view;

use std::time::Duration;

use crossterm::event::{Event as TermEvent, EventStream, KeyEventKind};
use futures_util::StreamExt;
use outpost_core::model::{Command, Event};
use outpost_core::{Result, demo};
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::mpsc;

use app::App;

/// Runs the UI against the built-in demo backend.
pub async fn run_demo() -> Result<()> {
    let snapshot = demo::snapshot(chrono::Local::now().timestamp());
    let (cmd_tx, cmd_rx) = mpsc::channel::<Command>(64);
    let (ev_tx, ev_rx) = mpsc::channel::<Event>(256);
    tokio::spawn(demo::run(snapshot.clone(), cmd_rx, ev_tx));
    run(App::new(snapshot, true), cmd_tx, ev_rx).await
}

async fn run(
    mut app: App,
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
        if app.quit {
            break Ok(());
        }
    };
    ratatui::restore();
    result
}
