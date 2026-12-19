//! Rendering (ADR-0014): reads `App`, draws a frame, changes nothing.
//! Colours are the terminal's 16 ANSI colours; `NO_COLOR` turns them off.

use std::sync::OnceLock;

use outpost_core::model::*;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::app::{App, Focus, Mode, REACTIONS};
use super::media::Media;
use ratatui_image::StatefulImage;

/// Fixed thumbnail box, so scrolling does not jump when images load (ADR-0015).
const THUMB_ROWS: u16 = 8;
const THUMB_COLS: u16 = 40;

/// Where a thumbnail goes: the first reserved line and the attachment.
type Slot = (usize, Attachment);
/// A clickable run on one line of the message list: line, column, width, target.
type ClickTarget = (usize, u16, u16, super::media::Click);
/// Lines, each message's line range, image slots and click targets.
type MessageLines = (
    Vec<Line<'static>>,
    Vec<(usize, usize)>,
    Vec<Slot>,
    Vec<ClickTarget>,
);
use super::keymap::Tab;

const GROUP_GAP_SECS: i64 = 5 * 60;
const AUTHOR_COLORS: [Color; 6] = [
    Color::Cyan,
    Color::Green,
    Color::Yellow,
    Color::Blue,
    Color::Magenta,
    Color::Red,
];
const ACCENT: Color = Color::Cyan;

pub(crate) fn no_color() -> bool {
    static NO: OnceLock<bool> = OnceLock::new();
    *NO.get_or_init(|| std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()))
}

pub(super) fn fg(c: Color) -> Style {
    if no_color() {
        Style::new()
    } else {
        Style::new().fg(super::theme::map(c))
    }
}

pub(super) fn dim() -> Style {
    Style::new().add_modifier(Modifier::DIM)
}

fn bold() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

fn author_style(id: &str) -> Style {
    let h = id
        .bytes()
        .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    fg(AUTHOR_COLORS[h as usize % AUTHOR_COLORS.len()]).add_modifier(Modifier::BOLD)
}

/// "Anna Kowalska" → "AK"; one name → its first two letters.
fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let s: String = match words.as_slice() {
        [] => "?".into(),
        [one] => one.chars().take(2).collect(),
        [first, .., last] => first.chars().take(1).chain(last.chars().take(1)).collect(),
    };
    let s = s.to_uppercase();
    if s.chars().count() < 2 {
        format!("{s} ")
    } else {
        s
    }
}

/// The two-cell avatar before a name: coloured initials, with the profile
/// picture drawn over them where the terminal shows images.
fn avatar_span(app: &App, user: &str) -> Span<'static> {
    let colour = author_style(user).fg.unwrap_or(Color::Gray);
    let name = app.user_name(user);
    Span::styled(
        initials(if name.is_empty() { user } else { name }),
        Style::new()
            .bg(colour)
            .fg(Color::Black)
            .add_modifier(Modifier::BOLD),
    )
}

/// The picture behind a user's avatar, as an attachment the media cache can load.
fn avatar_attachment(app: &App, user: &str) -> Option<Attachment> {
    let url = app.data.users.get(user)?.avatar.clone()?;
    let file = url.rsplit('/').next().unwrap_or_default().to_owned();
    Some(Attachment {
        id: format!("avatar-{user}-{file}"),
        name: "avatar".into(),
        size: 0,
        mime: "image/webp".into(),
        url: Some(url),
    })
}

fn panel(title: Line<'static>, focused: bool) -> Block<'static> {
    let border = if focused { fg(ACCENT) } else { dim() };
    Block::new()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(border)
        .title(title)
}

pub fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

fn local(ts: i64) -> jiff::ZonedDateTime {
    jiff::Timestamp::from_second(ts)
        .unwrap_or_else(|_| jiff::Timestamp::now())
        .to_zoned_datetime(jiff::tz::TimeZone::system())
}

fn clock(ts: i64) -> String {
    local(ts).strftime("%H:%M").to_string()
}

fn day_label(ts: i64) -> String {
    let when = local(ts);
    let today = jiff::ZonedDateTime::now().date();
    if when.date() == today {
        "Today".into()
    } else if today.yesterday().is_ok_and(|y| y == when.date()) {
        "Yesterday".into()
    } else {
        when.strftime("%a %-d %b").to_string()
    }
}

pub fn ago(ts: i64) -> String {
    let s = (now() - ts).max(0);
    match s {
        0..60 => "now".into(),
        60..3600 => format!("{}m", s / 60),
        3600..86_400 => format!("{}h {}m", s / 3600, s % 3600 / 60),
        _ => format!("{}d", s / 86_400),
    }
}

fn human_size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.0} KB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

use super::markdown::{self, clean};

/// Word wrap by display width; long words are split.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut out = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        let mut w = 0;
        for word in para.split(' ') {
            let ww = word.width();
            if w > 0 && w + 1 + ww > width {
                out.push(std::mem::take(&mut line));
                w = 0;
            }
            if ww > width {
                for ch in word.chars() {
                    let cw = ch.width().unwrap_or(0);
                    if w + cw > width {
                        out.push(std::mem::take(&mut line));
                        w = 0;
                    }
                    line.push(ch);
                    w += cw;
                }
                continue;
            }
            if w > 0 {
                line.push(' ');
                w += 1;
            }
            line.push_str(word);
            w += ww;
        }
        out.push(line);
    }
    out
}

fn truncate(s: &str, width: usize) -> String {
    if s.width() <= width {
        return s.to_owned();
    }
    let mut out = String::new();
    let mut w = 0;
    for ch in s.chars() {
        let cw = ch.width().unwrap_or(0);
        if w + cw + 1 > width {
            break;
        }
        out.push(ch);
        w += cw;
    }
    out + "…"
}

fn pad(s: &str, width: usize) -> String {
    let t = truncate(s, width);
    let fill = width.saturating_sub(t.width());
    t + &" ".repeat(fill)
}

/// Shrinks pictures with a smoothing filter: the default (nearest pixel)
/// turns screenshots' text into noise.
fn smooth() -> ratatui_image::Resize {
    ratatui_image::Resize::Fit(Some(ratatui_image::FilterType::Triangle))
}

pub fn draw(f: &mut Frame, app: &App, media: &mut Media) {
    media.clickable.clear();
    media.images_before = std::mem::take(&mut media.images_now);
    let [top, body, status] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(1),
    ])
    .areas(f.area());
    draw_tabs(f, app, top);
    match app.tab {
        Tab::Activity => draw_activity(f, app, body),
        Tab::Chat => draw_chat(f, app, body, media),
        Tab::Desk => draw_desk(f, app, body, media),
        Tab::Analytics => super::analytics::draw(f, app, body),
    }
    draw_status(f, app, status);
    match app.mode {
        Mode::Palette => draw_palette(f, app),
        Mode::Help => draw_help(f, app),
        Mode::React => draw_react(f, app, body),
        Mode::Results => draw_results(f, app),
        Mode::Viewer => draw_viewer(f, app, media),
        Mode::Preview => draw_preview(f, app),
        Mode::Attach => draw_attach(f, app, body),
        Mode::Tags => draw_tags(f, app, body),
        _ => {}
    }
    draw_which_key(f, app, body);
}

fn draw_tabs(f: &mut Frame, app: &App, area: Rect) {
    let (activity, chat, desk) = app.unread_counts();
    let mut spans = vec![Span::raw(" ")];
    for (n, tab, label, count) in [
        (1, Tab::Activity, "Activity", activity as u32),
        (2, Tab::Chat, "Chat", chat),
        (3, Tab::Desk, "Desk", desk as u32),
        (4, Tab::Analytics, "Analytics", 0),
    ] {
        let style = if app.tab == tab {
            fg(ACCENT).add_modifier(Modifier::BOLD | Modifier::REVERSED)
        } else {
            Style::new()
        };
        spans.push(Span::styled(format!(" {n} {label} "), style));
        if count > 0 {
            spans.push(Span::styled(
                format!("{count} "),
                fg(Color::Yellow).add_modifier(Modifier::BOLD),
            ));
        }
        spans.push(Span::styled("│", dim()));
    }
    f.render_widget(Line::from(spans), area);

    let me = app.data.users.get(&app.data.me);
    let (dot, dot_style) = presence_dot(me.map(|u| u.presence).unwrap_or(Presence::Offline));
    let mut right = vec![];
    if let Some(v) = &app.update_available {
        right.push(Span::styled(format!("⬆ {v}  "), fg(Color::Green)));
    }
    right.extend([
        Span::styled(dot, dot_style),
        Span::raw(format!(" {} ", me.map(|u| u.name.as_str()).unwrap_or("?"))),
    ]);
    if let Some(until) = app.dnd_until.filter(|u| *u > now()) {
        let clock = local(until).strftime("%H:%M").to_string();
        right.push(Span::styled(
            format!(" ⊘ DND until {clock} "),
            fg(Color::Red),
        ));
    }
    if app.demo {
        right.push(Span::styled(
            " DEMO ",
            fg(Color::Magenta).add_modifier(Modifier::REVERSED),
        ));
    }
    let line = Line::from(right).right_aligned();
    f.render_widget(line, area);
}

fn presence_dot(p: Presence) -> (&'static str, Style) {
    match p {
        Presence::Online => ("●", fg(Color::Green)),
        Presence::Away => ("◐", fg(Color::Yellow)),
        Presence::Dnd => ("⊘", fg(Color::Red)),
        Presence::Offline => ("○", dim()),
    }
}

fn draw_status(f: &mut Frame, app: &App, area: Rect) {
    let (mode, color) = match app.mode {
        Mode::Normal | Mode::Help | Mode::Palette | Mode::React | Mode::Results | Mode::Attach => {
            ("NORMAL", ACCENT)
        }
        Mode::Viewer => ("VIEW", Color::Magenta),
        Mode::Confirm => ("CONFIRM", Color::Red),
        Mode::Tags => ("TAGS", Color::Magenta),
        Mode::Preview => ("PREVIEW", Color::Magenta),
        Mode::Search => ("SEARCH", Color::Yellow),
        Mode::Insert => ("INSERT", Color::Green),
        Mode::Command => ("COMMAND", Color::Yellow),
    };
    let mut spans = vec![
        Span::styled(
            format!(" {mode} "),
            fg(color).add_modifier(Modifier::REVERSED | Modifier::BOLD),
        ),
        Span::raw(" "),
    ];
    if app.mode == Mode::Command {
        spans.push(Span::raw(format!(":{}", app.cmdline)));
        spans.push(Span::styled("▏", fg(ACCENT)));
    } else if app.mode == Mode::Confirm {
        let text = match &app.desk_pending {
            Some(p) => {
                let what = if p.compose.note {
                    "add internal note".to_owned()
                } else if p.compose.channel == outpost_core::model::TicketChannel::LiveChat {
                    "send chat reply".to_owned()
                } else if p.compose.channel == outpost_core::model::TicketChannel::Sms {
                    "send text message".to_owned()
                } else if let Some((from, subject)) = &p.header {
                    format!(
                        "send \"{subject}\" from {from} to {}",
                        p.recipients.to.join(", ")
                    )
                } else if p.compose.forward.is_some() {
                    format!("forward the last email to {}", p.recipients.to.join(", "))
                } else {
                    let cc = if p.recipients.cc.is_empty() {
                        String::new()
                    } else {
                        format!(", cc {}", p.recipients.cc.join(", "))
                    };
                    format!("send reply to {}{cc}", p.recipients.to.join(", "))
                };
                let n = p.body.lines().count();
                format!(
                    "{what} ({n} line{})? y sends · e edits · any other key keeps a draft",
                    if n == 1 { "" } else { "s" }
                )
            }
            None => "delete this message? y deletes, any other key keeps it".into(),
        };
        spans.push(Span::styled(
            text,
            fg(Color::Red).add_modifier(Modifier::BOLD),
        ));
    } else if app.mode == Mode::Search {
        spans.push(Span::raw(format!("/{}", app.search_query)));
        spans.push(Span::styled("▏", fg(ACCENT)));
    } else if let Some((msg, _)) = &app.flash {
        spans.push(Span::styled(msg.clone(), fg(Color::Yellow)));
    } else if !app.pending.is_empty() {
        spans.push(Span::styled(app.pending.join(" "), bold()));
        spans.push(Span::styled(" …", dim()));
    } else {
        let hint = match app.tab {
            Tab::Activity => "enter jump · j/k move",
            Tab::Chat => match app.focus {
                Focus::Sidebar => "enter open · l messages · ]u next unread",
                _ => "i write · r thread · + react · enter thread",
            },
            Tab::Desk => "r/R reply · n note · t tags · c s O status · A assign",
            Tab::Analytics => "r range: 7 / 30 / 90 days",
        };
        spans.push(Span::styled(hint, dim()));
    }
    let left = Line::from(spans);
    let right = "ctrl-k palette · ? help ";
    // The hint on the right only when it does not run into the text on the left.
    let fits = left.width() + right.chars().count() + 2 <= area.width as usize;
    f.render_widget(left, area);
    if fits {
        f.render_widget(Line::from(Span::styled(right, dim())).right_aligned(), area);
    }
}

// ---- Activity -------------------------------------------------------------

fn draw_activity(f: &mut Frame, app: &App, area: Rect) {
    let block = panel(
        Line::from(" Activity — mentions, DMs, thread replies, tickets assigned to you "),
        true,
    );
    let inner = block.inner(area);
    f.render_widget(block, area);
    if app.data.activity.is_empty() {
        f.render_widget(
            Paragraph::new(Span::styled(
                "Nothing new. Mentions, DMs and assignments show up here.",
                dim(),
            )),
            inner,
        );
        return;
    }
    let width = inner.width as usize;
    let lines: Vec<Line> = app
        .data
        .activity
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let (icon, label) = match a.kind {
                ActivityKind::Mention => ("@", "mention"),
                ActivityKind::Direct => ("✉", "message"),
                ActivityKind::ThreadReply => ("↳", "thread"),
                ActivityKind::Assigned => ("▣", "assigned"),
                ActivityKind::Reminder => ("⏰", "reminder"),
            };
            let place = match &a.target {
                Target::Message { channel_id, .. } => app
                    .data
                    .channels
                    .iter()
                    .find(|c| &c.id == channel_id)
                    .map(|c| {
                        if c.kind == ChannelKind::Direct {
                            format!("@{}", c.name)
                        } else {
                            format!("#{}", c.name)
                        }
                    })
                    .unwrap_or_default(),
                Target::Ticket(_) => "desk".into(),
            };
            let unread = if a.read { Style::new() } else { bold() };
            let head = format!(
                " {} {icon} {:<8} {:>6}  {:<14} {:<10} ",
                if a.read { " " } else { "●" },
                label,
                ago(a.at),
                truncate(&place, 14),
                truncate(&a.actor, 10)
            );
            let rest = width.saturating_sub(head.width());
            let mut line = Line::from(vec![
                Span::styled(
                    head,
                    unread.patch(fg(if a.read { Color::Reset } else { Color::Yellow })),
                ),
                Span::styled(
                    truncate(&clean(&a.summary).replace('\n', " "), rest),
                    unread,
                ),
            ]);
            if i == app.activity_sel {
                line = line.style(Style::new().add_modifier(Modifier::REVERSED));
            }
            line
        })
        .collect();
    let offset = scroll_for(app.activity_sel, lines.len(), inner.height as usize);
    f.render_widget(Paragraph::new(lines).scroll((offset as u16, 0)), inner);
}

fn scroll_for(selected: usize, total: usize, height: usize) -> usize {
    if total <= height {
        0
    } else {
        selected.saturating_sub(height / 2).min(total - height)
    }
}

// ---- Chat -----------------------------------------------------------------

fn draw_chat(f: &mut Frame, app: &App, area: Rect, media: &mut Media) {
    let sidebar_w = if area.width < 70 { 0 } else { 24 };
    let [side, rest] =
        Layout::horizontal([Constraint::Length(sidebar_w), Constraint::Min(20)]).areas(area);
    if sidebar_w > 0 {
        draw_sidebar(f, app, side);
    }
    let (main, thread) = if app.thread.is_some() && rest.width >= 90 {
        let [m, t] = Layout::horizontal([Constraint::Percentage(58), Constraint::Percentage(42)])
            .areas(rest);
        (m, Some(t))
    } else if app.thread.is_some() {
        (Rect::default(), Some(rest))
    } else {
        (rest, None)
    };
    if main.width > 0 {
        draw_channel(f, app, main, media);
    }
    if let Some(t) = thread {
        draw_thread(f, app, t, media);
    }
}

fn draw_sidebar(f: &mut Frame, app: &App, area: Rect) {
    let block = panel(Line::from(" Conversations "), app.focus == Focus::Sidebar);
    let inner = block.inner(area);
    f.render_widget(block, area);
    let w = inner.width as usize;
    let mut lines = Vec::new();
    let mut selected_line = 0;
    for (group, title) in app.group_titles().into_iter().enumerate() {
        let members: Vec<(usize, &Channel)> = app
            .data
            .channels
            .iter()
            .enumerate()
            .filter(|(_, c)| app.channel_group(c) == group)
            .collect();
        // Empty own sections stay hidden; Channels and DMs always show.
        if members.is_empty() && group < app.sections.len() {
            continue;
        }
        if !lines.is_empty() {
            lines.push(Line::raw(""));
        }
        lines.push(Line::styled(title, dim()));
        for (i, c) in members {
            let (prefix, prefix_style) = match c.kind {
                // Muted in Inbox: no notifications from here.
                _ if c.muted => ("🔕".to_owned(), dim()),
                ChannelKind::Channel if c.agent => ("✦".to_owned(), fg(Color::Magenta)),
                ChannelKind::Channel => ("#".to_owned(), dim()),
                // A group DM: several people, so no single status dot.
                ChannelKind::Direct if c.peer.is_none() => ("◇".to_owned(), dim()),
                ChannelKind::Direct => {
                    let p = c
                        .peer
                        .as_ref()
                        .and_then(|id| app.data.users.get(id))
                        .map(|u| u.presence)
                        .unwrap_or(Presence::Offline);
                    let (d, s) = presence_dot(p);
                    (d.to_owned(), s)
                }
            };
            let count = if c.mentions > 0 {
                Span::styled(
                    format!(" {} ", c.mentions),
                    fg(Color::Yellow).add_modifier(Modifier::BOLD | Modifier::REVERSED),
                )
            } else if c.unread > 0 {
                Span::styled(format!(" {}", c.unread), bold())
            } else {
                Span::raw("")
            };
            // A call going on here: 📹 before the counts.
            let call = if app.calls.contains_key(&c.id) {
                Span::styled(" 📹", fg(Color::Green))
            } else {
                Span::raw("")
            };
            let name_w = w.saturating_sub(2 + prefix.width() + count.width() + call.width());
            let name_style = if c.unread > 0 { bold() } else { Style::new() };
            // A DM: the person's custom status after the name, as much as fits.
            let status = c
                .peer
                .as_ref()
                .and_then(|p| app.data.users.get(p))
                .and_then(|u| u.status.as_ref())
                .map(|s| s.line());
            let name_cell = match status {
                Some(st) if c.name.width() + 2 < name_w => {
                    let room = name_w - c.name.width() - 1;
                    vec![
                        Span::styled(c.name.clone(), name_style),
                        Span::raw(" "),
                        Span::styled(pad(&truncate(&st, room), room), dim()),
                    ]
                }
                _ => vec![Span::styled(pad(&c.name, name_w), name_style)],
            };
            let mut spans = vec![
                Span::raw(" "),
                Span::styled(prefix, prefix_style),
                Span::raw(" "),
            ];
            spans.extend(name_cell);
            spans.push(call);
            spans.push(count);
            let mut line = Line::from(spans);
            if i == app.channel {
                selected_line = lines.len();
                let style = if app.focus == Focus::Sidebar {
                    Style::new().add_modifier(Modifier::REVERSED)
                } else {
                    fg(ACCENT)
                };
                line = line.style(style);
            }
            lines.push(line);
        }
    }
    let offset = scroll_for(selected_line, lines.len(), inner.height as usize);
    f.render_widget(Paragraph::new(lines).scroll((offset as u16, 0)), inner);
}

/// Grouped message lines; returns lines and, per message, its line range.
fn message_lines(
    app: &App,
    msgs: &[&Message],
    width: usize,
    selected: Option<usize>,
    in_thread: bool,
    images: bool,
) -> MessageLines {
    let mut slots = Vec::new();
    let mut targets: Vec<ClickTarget> = Vec::new();
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut ranges = Vec::new();
    let me_tag = format!("@{}", app.user_name(&app.data.me));
    let body_w = width.saturating_sub(2);
    let mut prev: Option<&Message> = None;
    for (i, m) in msgs.iter().enumerate() {
        let new_day = prev.is_none_or(|p| local(p.at).date() != local(m.at).date());
        if new_day {
            let label = format!(" {} ", day_label(m.at));
            let side = width.saturating_sub(label.width()) / 2;
            lines.push(Line::styled(
                format!(
                    "{}{label}{}",
                    "─".repeat(side),
                    "─".repeat(width.saturating_sub(side + label.width()))
                ),
                dim(),
            ));
        }
        // An event ("closed the conversation", a call): one quiet line of its own.
        if let Some(note) = &m.system {
            let first = lines.len();
            let marker = if selected == Some(i) {
                Span::styled("▌", fg(ACCENT))
            } else {
                Span::raw(" ")
            };
            lines.push(Line::from(vec![
                marker,
                Span::styled(
                    format!(
                        " · {} · {}",
                        truncate(
                            &system_sentence(app, note, &m.author_id),
                            body_w.saturating_sub(12)
                        ),
                        clock(m.at)
                    ),
                    dim().add_modifier(Modifier::ITALIC),
                ),
            ]));
            ranges.push((first, lines.len()));
            prev = Some(m);
            continue;
        }
        let grouped = !new_day
            && prev.is_some_and(|p| {
                p.author_id == m.author_id && p.system.is_none() && m.at - p.at < GROUP_GAP_SECS
            })
            && !(in_thread && i == 1);
        if !grouped && prev.is_some() && !new_day {
            lines.push(Line::raw(""));
        }
        // Selection marker and scroll range start here, after separators.
        let first = lines.len();
        if !grouped {
            if images && let Some(a) = avatar_attachment(app, &m.author_id) {
                slots.push((lines.len(), a));
            }
            lines.push(Line::from(vec![
                avatar_span(app, &m.author_id),
                Span::raw(" "),
                Span::styled(
                    app.user_name(&m.author_id).to_owned(),
                    author_style(&m.author_id),
                ),
                Span::styled(format!(" · {}", clock(m.at)), dim()),
                Span::styled(if m.edited { " (edited)" } else { "" }, dim()),
                Span::styled(if m.pinned { " · 📌" } else { "" }, fg(Color::Yellow)),
                match &m.reminder {
                    Some(r) if r.due => Span::styled(" · ⏰ due", fg(Color::Red)),
                    Some(r) => Span::styled(format!(" · ⏰ {}", clock(r.at)), fg(Color::Yellow)),
                    None => Span::raw(""),
                },
            ]));
        }
        // An integration's message: its template's HTML, colours and all.
        let body = match &m.rich_html {
            Some(html) => markdown::render_rich_html(html, body_w),
            None => markdown::render(&m.text, body_w, &me_tag),
        };
        let links = markdown::message_links(m);
        let mut files = Vec::new();
        for mut line in body {
            line.spans.insert(0, Span::raw("  "));
            lines.push(line);
        }
        if let Some(l) = &m.link {
            lines.extend(link_preview_lines(l, body_w));
        }
        for b in &m.blocks {
            lines.extend(super::blocks::block_lines(b, body_w));
        }
        if let Some(d) = &m.ticket_draft {
            lines.extend(super::blocks::ticket_draft_lines(d, body_w));
        }
        for a in &m.attachments {
            // Only emoji with default emoji presentation: terminals agree they are 2 wide (ADR-0015).
            let icon = if a.mime.starts_with("image/") {
                "📷"
            } else {
                "📄"
            };
            files.push((lines.len(), a.clone()));
            lines.push(Line::from(vec![
                Span::raw("  "),
                Span::styled(
                    format!(
                        "{icon} {}",
                        truncate(&clean(&a.name), body_w.saturating_sub(16))
                    ),
                    fg(ACCENT),
                ),
                Span::styled(
                    if a.size > 0 {
                        format!(" · {}", human_size(a.size))
                    } else {
                        String::new()
                    },
                    dim(),
                ),
                Span::styled(
                    if a.mime == "image/gif" {
                        " · GIF ▶"
                    } else {
                        ""
                    },
                    fg(Color::Magenta),
                ),
            ]));
            if images && a.mime.starts_with("image/") {
                slots.push((lines.len(), a.clone()));
                lines.extend(std::iter::repeat_n(Line::raw(""), THUMB_ROWS as usize));
            }
        }
        let mut meta = vec![Span::raw("  ")];
        for r in &m.reactions {
            let style = if r.mine {
                fg(ACCENT).add_modifier(Modifier::BOLD)
            } else {
                Style::new()
            };
            meta.push(Span::styled(format!("{} {}", r.emoji, r.count), style));
            meta.push(Span::raw("  "));
        }
        if m.reply_count > 0 && !in_thread {
            meta.push(Span::styled(
                format!(
                    "↳ {} {}",
                    m.reply_count,
                    if m.reply_count == 1 {
                        "reply"
                    } else {
                        "replies"
                    }
                ),
                fg(ACCENT),
            ));
        }
        if meta.len() > 1 {
            lines.push(Line::from(meta));
        }
        let marker = if selected == Some(i) {
            Span::styled("▌", fg(ACCENT))
        } else {
            Span::raw(" ")
        };
        for l in &mut lines[first..] {
            l.spans.insert(0, marker.clone());
        }
        // Links (underlined text) and file lines answer clicks.
        for (n, x, w, url) in markdown::link_targets(&lines, first, &links) {
            targets.push((n, x, w, super::media::Click::Url(url)));
        }
        for (n, a) in files {
            targets.push((n, 0, u16::MAX, super::media::Click::File(a)));
        }
        ranges.push((first, lines.len()));
        prev = Some(m);
    }
    (lines, ranges, slots, targets)
}

/// "Anna closed the conversation", with people's names filled in.
pub fn system_sentence(app: &App, note: &outpost_core::model::SystemNote, author: &str) -> String {
    let mut text = note.text.clone();
    if text.contains("{}") {
        let names: Vec<&str> = note.people.iter().map(|id| app.user_name(id)).collect();
        let names = if names.is_empty() {
            "someone".to_owned()
        } else {
            names.join(", ")
        };
        text = text.replacen("{}", &names, 1);
    }
    if note.actor {
        let who = app.user_name(author);
        let who = if who.is_empty() { "Someone" } else { who };
        format!("{who} {}", clean(&text))
    } else {
        clean(&text)
    }
}

/// The card under a message with a link: site and title, then the description.
fn link_preview_lines(l: &outpost_core::model::LinkPreview, width: usize) -> Vec<Line<'static>> {
    let bar = || Span::styled("  ▎ ", fg(ACCENT));
    let w = width.saturating_sub(4);
    let mut out = Vec::new();
    let head = match (&l.site, &l.title) {
        (Some(site), Some(title)) => format!("{site} · {title}"),
        (None, Some(title)) => title.clone(),
        (Some(site), None) => site.clone(),
        (None, None) => l.url.clone(),
    };
    out.push(Line::from(vec![
        bar(),
        Span::styled(truncate(&clean(&head), w), bold()),
    ]));
    if let Some(d) = l
        .description
        .as_deref()
        .map(clean)
        .filter(|d| !d.is_empty())
    {
        for line in textwrap_lines(&d, w).into_iter().take(2) {
            out.push(Line::from(vec![bar(), Span::styled(line, dim())]));
        }
    }
    out
}

/// Plain word wrap for short preview text.
fn textwrap_lines(text: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        if !cur.is_empty() && cur.width() + 1 + word.width() > width {
            out.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Bottom-anchored scroll that keeps the selected message visible.
fn message_scroll(total: usize, height: usize, selected: Option<(usize, usize)>) -> usize {
    let bottom = total.saturating_sub(height);
    // Prefer the bottom; scroll up only as far as needed to show the selected message's first line.
    selected.map_or(bottom, |(start, _)| bottom.min(start))
}

/// Chat convention: a short history sits on the composer, not under the title.
fn render_bottom_anchored(
    f: &mut Frame,
    mut lines: Vec<Line<'static>>,
    area: Rect,
    selected: Option<(usize, usize)>,
    slots: &[Slot],
    targets: &[ClickTarget],
    media: &mut Media,
) {
    let height = area.height as usize;
    let pad = height.saturating_sub(lines.len());
    lines.splice(0..0, std::iter::repeat_n(Line::raw(""), pad));
    let selected = selected.map(|(s, e)| (s + pad, e + pad));
    let offset = message_scroll(lines.len(), height, selected);
    f.render_widget(Paragraph::new(lines).scroll((offset as u16, 0)), area);
    for (line, x, w, click) in targets {
        let Some(y) = (line + pad).checked_sub(offset) else {
            continue;
        };
        if y >= height || *x >= area.width {
            continue;
        }
        let rect = Rect {
            x: area.x + x,
            y: area.y + y as u16,
            width: (*w).min(area.width - x),
            height: 1,
        };
        media.clickable.push((rect, click.clone()));
    }
    // Thumbnails only when fully visible: graphics protocols cannot clip half an image.
    for (line, a) in slots {
        let Some(y) = (line + pad).checked_sub(offset) else {
            continue;
        };
        // An avatar: two cells over the initials after the selection marker.
        if a.id.starts_with("avatar-") {
            if y < height && area.width > 3 {
                let rect = Rect {
                    x: area.x + 1,
                    y: area.y + y as u16,
                    width: 2,
                    height: 1,
                };
                if let Some(state) = media.thumb(a) {
                    f.render_stateful_widget(
                        StatefulImage::default().resize(smooth()),
                        rect,
                        state,
                    );
                    media.images_now.push(rect);
                }
            }
            continue;
        }
        if y + THUMB_ROWS as usize > height {
            continue;
        }
        let rect = Rect {
            x: area.x + 3,
            y: area.y + y as u16,
            width: THUMB_COLS.min(area.width.saturating_sub(4)),
            height: THUMB_ROWS,
        };
        media
            .clickable
            .push((rect, super::media::Click::File(a.clone())));
        match media.thumb(a) {
            Some(state) => {
                f.render_stateful_widget(StatefulImage::default().resize(smooth()), rect, state);
                media.images_now.push(rect);
            }
            None => f.render_widget(Line::styled("image unavailable · o to open", dim()), rect),
        }
    }
}

fn composer_height(app: &App, width: usize) -> u16 {
    let rows = if app.composer.is_empty() {
        1
    } else {
        wrap(&app.composer, width.saturating_sub(4)).len()
    };
    rows.clamp(1, 6) as u16 + 2
}

fn draw_composer(f: &mut Frame, app: &App, area: Rect, placeholder: String, active: bool) {
    let typing = active && app.mode == Mode::Insert;
    let editing = active && app.editing.is_some();
    let border = match (editing, typing) {
        (true, _) => fg(Color::Yellow),
        (false, true) => fg(Color::Green),
        _ => dim(),
    };
    let mut block = Block::new()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(border);
    if editing {
        block = block.title(Span::styled(
            " editing · enter saves · esc cancels ",
            fg(Color::Yellow),
        ));
    }
    let inner = block.inner(area);
    f.render_widget(block, area);
    let text = if active { app.composer.as_str() } else { "" };
    let lines: Vec<Line> = if text.is_empty() {
        vec![Line::from(vec![
            Span::styled("› ", fg(ACCENT)),
            Span::styled(placeholder, dim()),
            Span::styled(if typing { "▏" } else { "" }, fg(Color::Green)),
        ])]
    } else {
        let rows = wrap(text, inner.width.saturating_sub(2) as usize);
        let n = rows.len();
        rows.into_iter()
            .enumerate()
            .map(|(i, r)| {
                let mut spans = vec![
                    Span::styled(if i == 0 { "› " } else { "  " }, fg(ACCENT)),
                    Span::raw(r),
                ];
                if typing && i + 1 == n {
                    spans.push(Span::styled("▏", fg(Color::Green)));
                }
                Line::from(spans)
            })
            .collect()
    };
    let skip = lines.len().saturating_sub(inner.height as usize);
    f.render_widget(Paragraph::new(lines).scroll((skip as u16, 0)), inner);
}

fn draw_channel(f: &mut Frame, app: &App, area: Rect, media: &mut Media) {
    let Some(c) = app.current_channel() else {
        return;
    };
    let title = match c.kind {
        ChannelKind::Channel => format!(" #{} ", c.name),
        ChannelKind::Direct => format!(" @{} ", c.name),
    };
    let focused = app.focus == Focus::Messages;
    let mut title = vec![Span::styled(title, bold())];
    if let Some(st) = c
        .peer
        .as_ref()
        .and_then(|p| app.data.users.get(p))
        .and_then(|u| u.status.as_ref())
    {
        title.push(Span::styled(format!("{} ", st.line()), dim()));
    }
    if let Some(people) = app.calls.get(&c.id) {
        title.push(Span::styled(
            format!("📹 call in progress · {} in it · g v joins ", people.len()),
            fg(Color::Green),
        ));
    }
    let block = panel(Line::from(title), focused);
    let inner = block.inner(area);
    f.render_widget(block, area);

    let composer_active = app.focus != Focus::Thread;
    let ch = composer_height(app, inner.width as usize);
    let [msgs_area, typing_area, composer_area] = Layout::vertical([
        Constraint::Min(1),
        Constraint::Length(1),
        Constraint::Length(ch),
    ])
    .areas(inner);

    let msgs = app.top_level();
    let selected = (app.focus != Focus::Sidebar).then_some(app.msg_sel);
    let (lines, ranges, slots, targets) = message_lines(
        app,
        &msgs,
        msgs_area.width as usize,
        selected.filter(|_| focused || !app.follow),
        false,
        media.enabled(),
    );
    let sel_range = if app.follow {
        None
    } else {
        ranges.get(app.msg_sel).copied()
    };
    render_bottom_anchored(f, lines, msgs_area, sel_range, &slots, &targets, media);

    draw_typing(f, app, &c.id, None, typing_area);
    let placeholder = match c.kind {
        ChannelKind::Channel => format!("message #{}  (i to write, enter to send)", c.name),
        ChannelKind::Direct => format!("message @{}", c.name),
    };
    draw_composer(f, app, composer_area, placeholder, composer_active);
}

fn draw_typing(f: &mut Frame, app: &App, channel_id: &str, thread: Option<&str>, area: Rect) {
    if !app.pending_files.is_empty() {
        let names: Vec<String> = app
            .pending_files
            .iter()
            .filter_map(|p| p.file_name())
            .map(|n| clean(&n.to_string_lossy()))
            .collect();
        let text = format!(" 📎 {}  (:detach removes)", names.join(", "));
        f.render_widget(
            Line::styled(truncate(&text, area.width as usize), fg(ACCENT)),
            area,
        );
        return;
    }
    let who = app.typing_in(channel_id, thread);
    let text = match who.as_slice() {
        [] => return,
        [one] => format!(" {one} is typing…"),
        [a, b] => format!(" {a} and {b} are typing…"),
        _ => " several people are typing…".to_owned(),
    };
    f.render_widget(
        Line::styled(text, dim().add_modifier(Modifier::ITALIC)),
        area,
    );
}

fn draw_thread(f: &mut Frame, app: &App, area: Rect, media: &mut Media) {
    let focused = app.focus == Focus::Thread;
    let block = panel(
        Line::from(vec![
            Span::styled(" Thread ", bold()),
            Span::styled("esc close ", dim()),
        ]),
        focused,
    );
    let inner = block.inner(area);
    f.render_widget(block, area);
    let ch = composer_height(app, inner.width as usize);
    let [msgs_area, typing_area, composer_area] = Layout::vertical([
        Constraint::Min(1),
        Constraint::Length(1),
        Constraint::Length(ch),
    ])
    .areas(inner);
    if let (Some(c), Some(root)) = (app.current_channel(), app.thread.as_deref()) {
        draw_typing(f, app, &c.id, Some(root), typing_area);
    }
    let msgs = app.thread_messages();
    let (mut lines, ranges, mut slots, mut targets) = message_lines(
        app,
        &msgs,
        msgs_area.width as usize,
        focused.then_some(app.thread_sel),
        true,
        media.enabled(),
    );
    if let Some(&(_, root_end)) = ranges.first() {
        for (line, _) in slots.iter_mut().filter(|(l, _)| *l >= root_end) {
            *line += 1;
        }
        for (line, ..) in targets.iter_mut().filter(|(l, ..)| *l >= root_end) {
            *line += 1;
        }
        let n = msgs.len().saturating_sub(1);
        let label = format!(" {n} {} ", if n == 1 { "reply" } else { "replies" });
        let w = msgs_area.width as usize;
        lines.insert(
            root_end,
            Line::styled(
                format!("{label}{}", "─".repeat(w.saturating_sub(label.width()))),
                dim(),
            ),
        );
    }
    // Replies sit one line lower because of the "N replies" divider.
    let sel = ranges.get(app.thread_sel).map(|&(s, e)| {
        if app.thread_sel == 0 {
            (s, e)
        } else {
            (s + 1, e + 1)
        }
    });
    render_bottom_anchored(
        f,
        lines,
        msgs_area,
        sel.filter(|_| focused),
        &slots,
        &targets,
        media,
    );
    draw_composer(
        f,
        app,
        composer_area,
        "reply in thread  (r)".into(),
        focused,
    );
}

// ---- Desk -----------------------------------------------------------------

fn draw_desk(f: &mut Frame, app: &App, area: Rect, media: &mut Media) {
    let tickets = app.visible_tickets();
    let list_h = (tickets.len() as u16 + 3).min(area.height / 2).max(5);
    let [list_area, detail_area] =
        Layout::vertical([Constraint::Length(list_h), Constraint::Min(3)]).areas(area);

    let open = tickets
        .iter()
        .filter(|t| t.status == TicketStatus::Open)
        .count();
    let block = panel(
        Line::from(vec![
            Span::styled(" support@ ", bold()),
            Span::styled(
                format!(
                    "· {} · open {open} · longest waiting first · v view ",
                    app.desk_view.label()
                ),
                dim(),
            ),
            Span::styled(
                if app.marked.is_empty() {
                    String::new()
                } else {
                    format!("· {} marked ", app.marked.len())
                },
                fg(Color::Green),
            ),
        ]),
        true,
    );
    let inner = block.inner(list_area);
    f.render_widget(block, list_area);
    let w = inner.width as usize;
    let header = format!(
        "   {:<8} {:<18} {:<w_s$} {:<12} {}",
        "WAITING",
        "CUSTOMER",
        "SUBJECT",
        "ASSIGNEE",
        "TAGS",
        w_s = w.saturating_sub(58).max(10)
    );
    let mut lines = vec![Line::styled(truncate(&header, w), dim())];
    for (i, t) in tickets.iter().enumerate() {
        let waiting = now() - t.waiting_since;
        let wait_style = if waiting > 3600 && t.status == TicketStatus::Open {
            fg(Color::Red).add_modifier(Modifier::BOLD)
        } else {
            Style::new()
        };
        let assignee = match &t.assignee {
            Some(id) if id == &app.data.me => "you".to_owned(),
            Some(id) => app.user_name(id).to_owned(),
            None => "—".to_owned(),
        };
        let dot = match (t.status, t.unread) {
            _ if app.marked.contains(&t.id) => {
                Span::styled(" ✓ ", fg(Color::Green).add_modifier(Modifier::BOLD))
            }
            (TicketStatus::Snoozed, _) => Span::styled(" z ", fg(Color::Blue)),
            (_, true) => Span::styled(" ● ", fg(Color::Yellow)),
            _ => Span::raw("   "),
        };
        let subject_w = w.saturating_sub(58).max(10);
        let row_style = if t.unread { bold() } else { Style::new() };
        let mut line = Line::from(vec![
            dot,
            Span::styled(pad(&ago(t.waiting_since), 8), wait_style),
            Span::raw(" "),
            Span::styled(
                pad(
                    &match t.channel {
                        outpost_core::model::TicketChannel::LiveChat => {
                            format!("💬 {}", t.customer)
                        }
                        outpost_core::model::TicketChannel::Sms => format!("📱 {}", t.customer),
                        outpost_core::model::TicketChannel::Email => t.customer.clone(),
                    },
                    18,
                ),
                row_style,
            ),
            Span::raw(" "),
            Span::styled(pad(&clean(&t.subject), subject_w), row_style),
            Span::raw(" "),
            Span::styled(
                pad(&assignee, 12),
                if assignee == "—" {
                    dim()
                } else {
                    Style::new()
                },
            ),
            Span::raw(" "),
            Span::styled(
                t.tags
                    .iter()
                    .map(|x| format!("#{x}"))
                    .collect::<Vec<_>>()
                    .join(" "),
                fg(Color::Magenta),
            ),
        ]);
        if i == app.ticket_sel {
            line = line.style(Style::new().add_modifier(Modifier::REVERSED));
        }
        lines.push(line);
    }
    if tickets.is_empty() {
        lines.push(Line::styled("   Queue is empty. 🎉", dim()));
    }
    let offset = scroll_for(app.ticket_sel + 1, lines.len(), inner.height as usize);
    f.render_widget(Paragraph::new(lines).scroll((offset as u16, 0)), inner);

    let Some(t) = app.selected_ticket() else {
        return;
    };
    // `I`: the customer beside the thread, when there is room.
    let detail_area = if app.customer_panel && detail_area.width >= 70 {
        let [thread, customer] =
            Layout::horizontal([Constraint::Min(30), Constraint::Length(38)]).areas(detail_area);
        draw_customer(f, app, &t.id, customer);
        thread
    } else {
        detail_area
    };
    let block = panel(
        Line::from(Span::styled(
            format!(
                " {} ",
                truncate(
                    &clean(&t.subject),
                    detail_area.width.saturating_sub(4) as usize
                )
            ),
            bold(),
        )),
        false,
    );
    let inner = block.inner(detail_area);
    f.render_widget(block, detail_area);
    let w = inner.width as usize;
    let mut lines = vec![Line::from(vec![
        Span::styled(format!("{} ", t.customer), bold()),
        Span::styled(
            format!(
                "· {} · {} ",
                t.inbox,
                match t.status {
                    TicketStatus::Open => "open",
                    TicketStatus::Snoozed => "snoozed",
                    TicketStatus::Closed => "closed",
                }
            ),
            dim(),
        ),
    ])];
    for m in &t.messages {
        // Status changes, assignments and tags: one quiet line, like the web app.
        if let Some(note) = &m.system {
            lines.push(Line::styled(
                format!(
                    "· {} · {}",
                    system_sentence(app, note, &m.from),
                    clock(m.at)
                ),
                dim().add_modifier(Modifier::ITALIC),
            ));
            continue;
        }
        lines.push(Line::raw(""));
        // Three kinds, each with its own bar and label: the customer's
        // message, the team's reply, and an internal note.
        let (bar, kind, colour) = message_kind(m);
        lines.push(Line::from(vec![
            Span::styled(bar, fg(colour)),
            Span::styled(
                m.from.clone(),
                author_style(&m.from).add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!(" · {kind}"), fg(colour)),
            Span::styled(format!(" · {}", clock(m.at)), dim()),
        ]));
        for mut line in markdown::render_email(&m.body, w.saturating_sub(2)) {
            line.spans.insert(0, Span::styled(bar, fg(colour)));
            if m.note {
                for span in &mut line.spans[1..] {
                    span.style = span.style.add_modifier(Modifier::ITALIC);
                }
            }
            lines.push(line);
        }
    }
    // Written-out addresses in the thread answer clicks.
    for (n, x, w, url) in markdown::link_targets(&lines, 0, &[]) {
        if n < inner.height as usize && x < inner.width {
            let rect = Rect {
                x: inner.x + x,
                y: inner.y + n as u16,
                width: w.min(inner.width - x),
                height: 1,
            };
            media.clickable.push((rect, super::media::Click::Url(url)));
        }
    }
    f.render_widget(Paragraph::new(lines), inner);
}

/// The customer panel: who they are, Inbox's fields about them, the team's notes.
fn draw_customer(f: &mut Frame, app: &App, ticket_id: &str, area: Rect) {
    let block = panel(
        Line::from(Span::styled(" Customer · I hides ", dim())),
        false,
    );
    let inner = block.inner(area);
    f.render_widget(block, area);
    let w = inner.width as usize;
    let mut lines: Vec<Line<'static>> = Vec::new();
    match app.customers.get(ticket_id) {
        None => lines.push(Line::styled("loading…", dim())),
        Some(None) => lines.push(Line::styled(
            "Inbox has no contact for this conversation.",
            dim(),
        )),
        Some(Some(c)) => {
            lines.push(Line::styled(truncate(&clean(&c.name), w), bold()));
            if c.blocked {
                lines.push(Line::styled(
                    "blocked: their messages go to Spam",
                    fg(Color::Red),
                ));
            }
            for v in [&c.email, &c.phone].into_iter().flatten() {
                lines.push(Line::raw(truncate(v, w)));
            }
            if !c.attributes.is_empty() {
                lines.push(Line::raw(""));
                let label_w = c
                    .attributes
                    .iter()
                    .map(|(l, _)| l.width())
                    .max()
                    .unwrap_or(0)
                    .min(w / 2);
                for (label, value) in &c.attributes {
                    lines.push(Line::from(vec![
                        Span::styled(pad(&truncate(label, label_w), label_w + 1), dim()),
                        Span::raw(truncate(value, w.saturating_sub(label_w + 1))),
                    ]));
                }
            }
            lines.push(Line::raw(""));
            lines.push(Line::styled(
                format!("Notes ({}) · :cnote text adds one", c.notes.len()),
                dim(),
            ));
            for n in &c.notes {
                lines.push(Line::from(vec![
                    Span::styled(app.user_name(&n.author).to_owned(), author_style(&n.author)),
                    Span::styled(format!(" · {}", day_label(n.at)), dim()),
                ]));
                for l in wrap(&clean(&n.text), w) {
                    lines.push(Line::raw(l));
                }
            }
        }
    }
    f.render_widget(Paragraph::new(lines), inner);
}

/// The bar, label and colour of a ticket message: note, reply or customer.
fn message_kind(m: &outpost_core::model::TicketMessage) -> (&'static str, &'static str, Color) {
    if m.note {
        ("┃ ", "internal note", Color::Yellow)
    } else if m.outgoing {
        ("│ ", "reply", Color::Green)
    } else {
        ("│ ", "customer", Color::Cyan)
    }
}

// ---- Overlays -------------------------------------------------------------

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width.saturating_sub(2));
    let h = h.min(area.height.saturating_sub(2));
    Rect {
        x: area.x + (area.width - w) / 2,
        y: area.y + (area.height - h) / 3,
        width: w,
        height: h,
    }
}

fn draw_palette(f: &mut Frame, app: &App) {
    let area = centered(f.area(), 70, 18);
    f.render_widget(Clear, area);
    let block = panel(
        Line::from(Span::styled(" Go to or do anything ", bold())),
        true,
    );
    let inner = block.inner(area);
    f.render_widget(block, area);
    let [input, list] = Layout::vertical([Constraint::Length(2), Constraint::Min(1)]).areas(inner);
    f.render_widget(
        Paragraph::new(vec![
            Line::from(vec![
                Span::styled("› ", fg(ACCENT)),
                Span::raw(app.palette_query.clone()),
                Span::styled("▏", fg(ACCENT)),
            ]),
            Line::styled("─".repeat(input.width as usize), dim()),
        ]),
        input,
    );
    let items = app.palette_items();
    let h = list.height as usize;
    let offset = scroll_for(app.palette_sel, items.len(), h);
    let w = list.width as usize;
    let lines: Vec<Line> = items
        .iter()
        .enumerate()
        .skip(offset)
        .take(h)
        .map(|(i, it)| {
            let hint_w = it.hint.width() + 1;
            let mut line = Line::from(vec![
                Span::raw(" "),
                Span::raw(pad(&it.label, w.saturating_sub(hint_w + 2))),
                Span::styled(format!(" {}", it.hint), dim()),
            ]);
            if i == app.palette_sel {
                line = line.style(fg(ACCENT).add_modifier(Modifier::REVERSED));
            }
            line
        })
        .collect();
    f.render_widget(Paragraph::new(lines), list);
}

fn draw_help(f: &mut Frame, app: &App) {
    let area = centered(f.area(), 76, 30);
    f.render_widget(Clear, area);
    let block = panel(
        Line::from(Span::styled(" Keys — any key closes ", bold())),
        true,
    );
    let inner = block.inner(area);
    f.render_widget(block, area);
    let mut seen = Vec::new();
    let mut entries: Vec<(String, &str)> = Vec::new();
    for b in &app.keymap.bindings {
        if let Some(e) = entries.iter_mut().find(|(_, h)| *h == b.help) {
            e.0 = format!("{} {}", e.0, b.keys);
            continue;
        }
        seen.push(b.help);
        entries.push((b.keys.clone(), b.help));
    }
    entries.push(("insert: enter".into(), "send"));
    entries.push(("insert: alt-enter".into(), "new line"));
    entries.push((":q  :status away".into(), "commands"));
    let col = (inner.width / 2) as usize;
    let rows = entries.len().div_ceil(2);
    let lines: Vec<Line> = (0..rows)
        .map(|r| {
            let mut spans = Vec::new();
            for c in 0..2 {
                if let Some((k, h)) = entries.get(r + c * rows) {
                    spans.push(Span::styled(
                        pad(&format!(" {k}"), 16),
                        fg(ACCENT).add_modifier(Modifier::BOLD),
                    ));
                    spans.push(Span::raw(pad(h, col.saturating_sub(16))));
                }
            }
            Line::from(spans)
        })
        .collect();
    f.render_widget(Paragraph::new(lines), inner);
}

fn draw_viewer(f: &mut Frame, app: &App, media: &mut Media) {
    let Some(v) = app.viewer.as_ref() else { return };
    let area = f.area().inner(ratatui::layout::Margin {
        horizontal: 2,
        vertical: 1,
    });
    f.render_widget(Clear, area);
    let Some(a) = v.items.get(v.index) else {
        return;
    };
    let paused = if v.paused { " · paused" } else { "" };
    let title = Line::from(vec![
        Span::styled(format!(" {} ", clean(&a.name)), bold()),
        Span::styled(
            format!(
                "· {}/{}{paused} · n/p next/prev · space pause · D save · O open externally · esc close ",
                v.index + 1,
                v.items.len()
            ),
            dim(),
        ),
    ]);
    let block = panel(title, true);
    let inner = block.inner(area);
    f.render_widget(block, area);
    if !media.enabled() {
        f.render_widget(
            Paragraph::new(Span::styled(
                "Images are off (OUTPOST_IMAGES=off). O opens the file externally.",
                dim(),
            )),
            inner,
        );
        return;
    }
    match media.viewer_frame(a, v.paused) {
        Some(state) => {
            // Scale to fit (up or down), centred.
            let resize = ratatui_image::Resize::Scale(Some(ratatui_image::FilterType::Triangle));
            let size = state.size_for(resize.clone(), inner.as_size());
            let rect = Rect {
                x: inner.x + inner.width.saturating_sub(size.width) / 2,
                y: inner.y + inner.height.saturating_sub(size.height) / 2,
                width: size.width.min(inner.width),
                height: size.height.min(inner.height),
            };
            f.render_stateful_widget(StatefulImage::default().resize(resize), rect, state);
            media.images_now.push(rect);
        }
        None => f.render_widget(
            Paragraph::new(Span::styled(
                "This image could not be loaded. O opens it externally.",
                dim(),
            )),
            inner,
        ),
    }
}

fn draw_preview(f: &mut Frame, app: &App) {
    let Some(p) = app.preview.as_ref() else {
        return;
    };
    let area = f.area().inner(ratatui::layout::Margin {
        horizontal: 2,
        vertical: 1,
    });
    f.render_widget(Clear, area);
    let total = p.text.lines().count();
    let block = panel(
        Line::from(vec![
            Span::styled(format!(" {} ", clean(&p.title)), bold()),
            Span::styled(
                format!("· {total} lines · j/k ctrl-d/u g/G · esc close "),
                dim(),
            ),
        ]),
        true,
    );
    let inner = block.inner(area);
    f.render_widget(block, area);
    let num_w = total.to_string().len();
    let lines: Vec<Line> = markdown::highlight(&clean(&p.text), &p.lang)
        .into_iter()
        .enumerate()
        .skip(p.scroll)
        .take(inner.height as usize)
        .map(|(i, spans)| {
            let mut l = vec![Span::styled(format!("{:>num_w$} ", i + 1), dim())];
            l.extend(spans);
            Line::from(l)
        })
        .collect();
    f.render_widget(Paragraph::new(lines), inner);
}

fn draw_tags(f: &mut Frame, app: &App, body: Rect) {
    let h = (app.data.tags.len() as u16 + 2).min(body.height);
    let area = centered(body, 44, h);
    f.render_widget(Clear, area);
    let block = panel(
        Line::from(Span::styled(
            " Tags · space toggles · enter saves · esc ",
            bold(),
        )),
        true,
    );
    let inner = block.inner(area);
    f.render_widget(block, area);
    let lines: Vec<Line> = app
        .data
        .tags
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let mark = if app.tag_marks.contains(&t.name) {
                "[x]"
            } else {
                "[ ]"
            };
            let mut l = Line::from(vec![
                Span::styled(format!(" {mark} "), fg(ACCENT)),
                Span::styled(format!("#{}", clean(&t.name)), fg(Color::Magenta)),
            ]);
            if i == app.tag_sel {
                l = l.style(Style::new().add_modifier(Modifier::REVERSED));
            }
            l
        })
        .collect();
    let offset = scroll_for(app.tag_sel, lines.len(), inner.height as usize);
    f.render_widget(Paragraph::new(lines).scroll((offset as u16, 0)), inner);
}

fn draw_attach(f: &mut Frame, app: &App, body: Rect) {
    let Some(m) = app.selected_message() else {
        return;
    };
    let verb = match app.attach_action {
        super::app::AttachAction::Open => "Open",
        super::app::AttachAction::Save => "Save",
    };
    let h = m.attachments.len() as u16 + 2;
    let area = centered(body, 60, h);
    f.render_widget(Clear, area);
    let block = panel(
        Line::from(Span::styled(
            format!(" {verb} which file? 1-9 · enter · esc "),
            bold(),
        )),
        true,
    );
    let inner = block.inner(area);
    f.render_widget(block, area);
    let lines: Vec<Line> = m
        .attachments
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let mut l = Line::from(vec![
                Span::styled(
                    format!(" {} ", i + 1),
                    fg(ACCENT).add_modifier(Modifier::BOLD),
                ),
                Span::raw(clean(&a.name)),
                Span::styled(
                    if a.size > 0 {
                        format!(" · {}", human_size(a.size))
                    } else {
                        String::new()
                    },
                    dim(),
                ),
            ]);
            if i == app.attach_sel {
                l = l.style(Style::new().add_modifier(Modifier::REVERSED));
            }
            l
        })
        .collect();
    f.render_widget(Paragraph::new(lines), inner);
}

fn draw_results(f: &mut Frame, app: &App) {
    let area = centered(f.area(), 90, 20);
    f.render_widget(Clear, area);
    let title = format!(" {} · enter jump · esc close ", app.results_title);
    let block = panel(Line::from(Span::styled(title, bold())), true);
    let inner = block.inner(area);
    f.render_widget(block, area);
    if app.results.is_empty() {
        f.render_widget(
            Paragraph::new(Span::styled(" No messages match.", dim())),
            inner,
        );
        return;
    }
    let w = inner.width as usize;
    let lines: Vec<Line> = app
        .results
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let place = app
                .data
                .channels
                .iter()
                .find(|c| c.id == m.channel_id)
                .map(|c| {
                    if c.kind == ChannelKind::Direct {
                        format!("@{}", c.name)
                    } else {
                        format!("#{}", c.name)
                    }
                })
                .unwrap_or_default();
            let head = format!(
                " {:<14} {:<10} {:>6}  ",
                truncate(&place, 14),
                truncate(app.user_name(&m.author_id), 10),
                ago(m.at)
            );
            let text = truncate(
                &clean(&m.text).replace('\n', " "),
                w.saturating_sub(head.width()),
            );
            let mut line = Line::from(vec![Span::styled(head, dim()), Span::raw(text)]);
            if i == app.results_sel {
                line = line.style(fg(ACCENT).add_modifier(Modifier::REVERSED));
            }
            line
        })
        .collect();
    let offset = scroll_for(app.results_sel, lines.len(), inner.height as usize);
    f.render_widget(Paragraph::new(lines).scroll((offset as u16, 0)), inner);
}

fn draw_react(f: &mut Frame, app: &App, body: Rect) {
    let w = (REACTIONS.len() * 5 + 4) as u16;
    let area = Rect {
        x: body.x + body.width.saturating_sub(w + 2) / 2,
        y: body.bottom().saturating_sub(6),
        width: w.min(body.width),
        height: 3,
    };
    f.render_widget(Clear, area);
    let block = panel(Line::from(" React 1-8 "), true);
    let inner = block.inner(area);
    f.render_widget(block, area);
    let spans: Vec<Span> = REACTIONS
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let style = if i == app.react_sel {
                fg(ACCENT).add_modifier(Modifier::REVERSED)
            } else {
                Style::new()
            };
            Span::styled(format!(" {}{} ", i + 1, e), style)
        })
        .collect();
    f.render_widget(Line::from(spans), inner);
}

fn draw_which_key(f: &mut Frame, app: &App, body: Rect) {
    let next = app.which_key();
    if next.is_empty() {
        return;
    }
    let prefix_len = app.pending.join(" ").len() + 1;
    let h = next.len() as u16 + 2;
    let w = 30;
    let area = Rect {
        x: body.right().saturating_sub(w + 1),
        y: body.bottom().saturating_sub(h + 1),
        width: w,
        height: h,
    };
    f.render_widget(Clear, area);
    let block = panel(
        Line::from(Span::styled(
            format!(" {} … ", app.pending.join(" ")),
            bold(),
        )),
        true,
    );
    let inner = block.inner(area);
    f.render_widget(block, area);
    let lines: Vec<Line> = next
        .iter()
        .map(|b| {
            Line::from(vec![
                Span::styled(
                    format!(" {:<4}", &b.keys[prefix_len..]),
                    fg(ACCENT).add_modifier(Modifier::BOLD),
                ),
                Span::raw(b.help),
            ])
        })
        .collect();
    f.render_widget(Paragraph::new(lines), inner);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_for_avatars() {
        assert_eq!(initials("Anna Kowalska"), "AK");
        assert_eq!(initials("Jan Maria Rokita"), "JR");
        assert_eq!(initials("kasia"), "KA");
        assert_eq!(initials("Ł"), "Ł ");
        assert_eq!(initials(""), "? ");
    }

    #[test]
    fn ticket_messages_note_reply_customer_differ() {
        use outpost_core::model::TicketMessage;
        let note = TicketMessage {
            note: true,
            ..Default::default()
        };
        let reply = TicketMessage {
            outgoing: true,
            ..Default::default()
        };
        let customer = TicketMessage::default();
        let kinds: Vec<_> = [&note, &reply, &customer]
            .map(message_kind)
            .into_iter()
            .collect();
        assert_eq!(
            kinds.iter().map(|k| k.1).collect::<Vec<_>>(),
            ["internal note", "reply", "customer"]
        );
        assert!(kinds[0].2 != kinds[1].2 && kinds[1].2 != kinds[2].2 && kinds[0].0 != kinds[1].0);
    }

    #[test]
    fn wrap_respects_width_and_wide_chars() {
        assert_eq!(wrap("one two three", 7), vec!["one two", "three"]);
        assert_eq!(wrap("abcdefgh", 3), vec!["abc", "def", "gh"]);
        assert!(wrap("🎉🎉🎉🎉", 4).iter().all(|l| l.width() <= 4));
        assert_eq!(wrap("a\nb", 10), vec!["a", "b"]);
    }

    #[test]
    fn scroll_keeps_selection_visible() {
        // 100 lines, 10 visible: default bottom; selected near top scrolls up.
        assert_eq!(message_scroll(100, 10, None), 90);
        assert_eq!(message_scroll(100, 10, Some((5, 8))), 5);
        assert_eq!(message_scroll(100, 10, Some((95, 98))), 90);
    }
}

#[cfg(test)]
mod render_tests {
    use super::super::app::App;
    use super::super::keymap::{Action, Tab};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn screen(app: &App, w: u16, h: u16) -> String {
        screen_with(app, w, h, true)
    }

    fn screen_with(app: &App, w: u16, h: u16, images: bool) -> String {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        let picker = images.then(ratatui_image::picker::Picker::halfblocks);
        t.draw(|f| super::draw(f, app, &mut super::super::media::Media::new(picker, images)))
            .unwrap();
        let buf = t.backend().buffer();
        (0..h)
            .map(|y| {
                let mut row = String::new();
                let mut x = 0;
                while x < w {
                    let sym = buf[(x, y)].symbol();
                    row.push_str(sym);
                    x += unicode_width::UnicodeWidthStr::width(sym).max(1) as u16;
                }
                row.trim_end().to_owned()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn demo_app() -> App {
        App::new(outpost_core::demo::snapshot(super::now()), true)
    }

    /// Prints demo screens for the README: `cargo test -p outpost readme_screens -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn readme_screens() {
        let mut app = demo_app();
        app.apply(Action::GoTab(Tab::Chat));
        println!("=== chat\n{}", screen_with(&app, 96, 26, false));
        app.apply(Action::GoTab(Tab::Desk));
        println!("=== desk\n{}", screen_with(&app, 96, 22, false));
    }

    #[test]
    fn dm_status_dot_follows_the_person_not_the_name() {
        use outpost_core::model::{Presence, User};
        let mut app = demo_app();
        // Live data: the DM is named after the person; the status is stored by user id.
        let dm = app
            .data
            .channels
            .iter_mut()
            .find(|c| c.id == "dm-piotr")
            .unwrap();
        dm.name = "Piotr Nowak".into();
        dm.peer = Some("u42".into());
        app.data.users.insert(
            "u42".into(),
            User {
                id: "u42".into(),
                name: "Piotr Nowak".into(),
                presence: Presence::Dnd,
                avatar: None,
                status: None,
            },
        );
        app.apply(Action::GoTab(Tab::Chat));
        let shown = screen_with(&app, 120, 30, false);
        let line = shown.lines().find(|l| l.contains("Piotr Nowak")).unwrap();
        let (dnd, _) = super::presence_dot(Presence::Dnd);
        assert!(line.contains(dnd), "{line}");
    }

    #[test]
    fn events_and_link_previews_render() {
        let mut app = demo_app();
        app.apply(Action::GoTab(Tab::Chat));
        let shown = screen_with(&app, 120, 60, false);
        assert!(shown.contains("· kasia joined the channel ·"), "{shown}");
        assert!(
            shown.contains("Team wiki · Socket reconnects: runbook"),
            "{shown}"
        );
        // Events are not counted or announced.
        let mut m = app.data.messages["backend"][0].clone();
        m.id = "ev".into();
        m.author_id = "anna".into();
        m.text = String::new();
        m.system = Some(outpost_core::model::SystemNote {
            text: "joined the channel".into(),
            people: vec![],
            actor: true,
        });
        m.channel_id = "dm-anna".into();
        let before = app.notices.len();
        app.on_event(outpost_core::model::Event::MessageCreated(m));
        assert_eq!(app.notices.len(), before);
    }

    #[test]
    fn renders_every_tab_at_odd_sizes_without_panicking() {
        let mut app = demo_app();
        for tab in [Tab::Activity, Tab::Chat, Tab::Desk] {
            app.apply(Action::GoTab(tab));
            for (w, h) in [(20, 6), (60, 16), (80, 24), (200, 60)] {
                screen(&app, w, h);
            }
        }
        app.apply(Action::GoTab(Tab::Chat));
        app.apply(Action::Open);
        for (w, h) in [(20, 6), (80, 24), (140, 40)] {
            screen(&app, w, h);
        }
    }

    #[test]
    fn chat_shows_grouped_header_and_reactions() {
        let app = demo_app();
        let s = screen(&app, 120, 60);
        assert!(s.contains("#backend"), "{s}");
        assert!(s.contains("anna ·"), "{s}");
        assert!(s.contains("↳ 2 replies"), "{s}");
        assert!(s.contains("reconnects-before-after.png"), "{s}");
    }

    /// `cargo test -p outpost print_narrow -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn print_narrow() {
        let mut app = demo_app();
        for (tab, label) in [
            (Tab::Chat, "CHAT"),
            (Tab::Activity, "ACTIVITY"),
            (Tab::Desk, "DESK"),
        ] {
            app.apply(Action::GoTab(tab));
            println!("==== {label} 80x24\n{}", screen(&app, 80, 24));
        }
        app.apply(Action::GoTab(Tab::Chat));
        app.msg_sel = app.top_level().iter().position(|m| m.id == "b4").unwrap();
        app.follow = false;
        app.apply(Action::Open);
        println!("==== THREAD 80x24\n{}", screen(&app, 80, 24));
    }

    /// `cargo test -p outpost print_screens -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn print_screens() {
        let mut app = demo_app();
        for (tab, label) in [
            (Tab::Chat, "CHAT"),
            (Tab::Activity, "ACTIVITY"),
            (Tab::Desk, "DESK"),
        ] {
            app.apply(Action::GoTab(tab));
            println!("==== {label}\n{}", screen(&app, 120, 34));
        }
        app.apply(Action::GoTab(Tab::Chat));
        app.msg_sel = app.top_level().iter().position(|m| m.id == "b4").unwrap();
        app.follow = false;
        app.apply(Action::Open);
        println!("==== THREAD\n{}", screen(&app, 120, 34));
        app.apply(Action::Palette);
        println!("==== PALETTE\n{}", screen(&app, 120, 34));
        app.mode = super::super::app::Mode::Normal;
        app.thread = None;
        app.focus = super::super::app::Focus::Messages;
        app.msg_sel = app.top_level().iter().position(|m| m.id == "b7").unwrap();
        app.apply(Action::OpenAttachment);
        app.on_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('1'),
            crossterm::event::KeyModifiers::NONE,
        ));
        println!("==== VIEWER\n{}", screen(&app, 100, 30));
    }
}
