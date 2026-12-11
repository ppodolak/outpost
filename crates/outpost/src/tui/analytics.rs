//! The Analytics tab: Inbox's help desk reports as tiles, charts and a table.

use outpost_core::model::{Analytics, Bucket};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Axis, Bar, BarChart, BarGroup, Block, Borders, Chart, Dataset, GraphType, Paragraph, Row, Table,
};

use super::app::App;
use super::view::{dim, fg};

/// "23 min", "5.2 h", "2.1 d", or "—".
pub fn duration(ms: Option<f64>) -> String {
    let Some(ms) = ms else { return "—".into() };
    let mins = ms / 60_000.0;
    if mins < 1.0 {
        format!("{:.0} s", ms / 1000.0)
    } else if mins < 90.0 {
        format!("{mins:.0} min")
    } else if mins < 48.0 * 60.0 {
        format!("{:.1} h", mins / 60.0)
    } else {
        format!("{:.1} d", mins / 1440.0)
    }
}

fn panel(title: &str) -> Block<'static> {
    Block::new()
        .borders(Borders::ALL)
        .border_type(ratatui::widgets::BorderType::Rounded)
        .border_style(dim())
        .title(Span::styled(format!(" {title} "), dim()))
}

pub fn draw(f: &mut Frame, app: &App, area: Rect) {
    let Some(a) = &app.analytics else {
        f.render_widget(
            Paragraph::new(Line::styled(
                format!(
                    "Loading the last {} days of help desk analytics…",
                    app.analytics_days
                ),
                dim(),
            ))
            .block(panel("Analytics")),
            area,
        );
        return;
    };
    let [tiles, charts, levels, table] = Layout::vertical([
        Constraint::Length(4),
        Constraint::Min(8),
        Constraint::Length(7),
        Constraint::Length((a.teammates.len() as u16 + 3).min(12)),
    ])
    .areas(area);
    draw_tiles(f, a, tiles);
    let [left, right] =
        Layout::horizontal([Constraint::Percentage(55), Constraint::Percentage(45)]).areas(charts);
    let unit = if a.weekly { "per week" } else { "per day" };
    draw_lines(
        f,
        &format!("New vs closed conversations, {unit}"),
        ("new", "closed"),
        &a.trend,
        left,
    );
    draw_bars(
        f,
        &format!("Closed (green) vs reopened (red), {unit}"),
        &a.closed_vs_reopened,
        right,
    );
    draw_lines(
        f,
        "Open and snoozed conversations",
        ("open", "snoozed"),
        &a.levels,
        levels,
    );
    draw_table(f, a, table);
}

fn draw_tiles(f: &mut Frame, a: &Analytics, area: Rect) {
    let tile = |label: &str, value: String| {
        Line::from(vec![
            Span::styled(value, Style::new().add_modifier(Modifier::BOLD)),
            Span::styled(format!(" {label}"), dim()),
        ])
    };
    let range = format!(
        "last {} days{}{}",
        a.days,
        if a.weekly { " · weekly" } else { "" },
        if a.clamped {
            " · shortened by your plan's history limit"
        } else {
            ""
        }
    );
    let first = Line::from(
        [
            tile("new", a.new.to_string()),
            tile("replied", a.replied.to_string()),
            tile("closed", a.closed.to_string()),
            tile("replies sent", a.replies.to_string()),
        ]
        .into_iter()
        .flat_map(|l| l.spans.into_iter().chain([Span::raw("    ")]))
        .collect::<Vec<_>>(),
    );
    let second = Line::from(
        [
            tile("first response", duration(a.median_first_response_ms)),
            tile("next response", duration(a.median_next_response_ms)),
            tile("to resolve", duration(a.median_resolution_ms)),
        ]
        .into_iter()
        .flat_map(|l| l.spans.into_iter().chain([Span::raw("    ")]))
        .chain([Span::styled("(medians)", dim())])
        .collect::<Vec<_>>(),
    );
    f.render_widget(
        Paragraph::new(vec![first, second])
            .block(panel(&format!("Help desk · {range} · r changes the range"))),
        area,
    );
}

fn draw_lines(f: &mut Frame, title: &str, names: (&str, &str), points: &[Bucket], area: Rect) {
    if points.is_empty() {
        f.render_widget(
            Paragraph::new(Line::styled("no data", dim())).block(panel(title)),
            area,
        );
        return;
    }
    let a: Vec<(f64, f64)> = points
        .iter()
        .enumerate()
        .map(|(i, p)| (i as f64, p.a as f64))
        .collect();
    let b: Vec<(f64, f64)> = points
        .iter()
        .enumerate()
        .map(|(i, p)| (i as f64, p.b as f64))
        .collect();
    let max = points
        .iter()
        .map(|p| p.a.max(p.b))
        .max()
        .unwrap_or(1)
        .max(1) as f64;
    let last = (points.len().max(2) - 1) as f64;
    let first_label = points.first().map(|p| short(&p.label)).unwrap_or_default();
    let last_label = points.last().map(|p| short(&p.label)).unwrap_or_default();
    let chart = Chart::new(vec![
        Dataset::default()
            .name(names.0.to_owned())
            .marker(Marker::Braille)
            .graph_type(GraphType::Line)
            .style(fg(Color::Cyan))
            .data(&a),
        Dataset::default()
            .name(names.1.to_owned())
            .marker(Marker::Braille)
            .graph_type(GraphType::Line)
            .style(fg(Color::Green))
            .data(&b),
    ])
    .block(panel(title))
    .x_axis(
        Axis::default()
            .bounds([0.0, last])
            .labels([first_label, last_label])
            .style(dim()),
    )
    .y_axis(
        Axis::default()
            .bounds([0.0, max * 1.1])
            .labels(["0".to_owned(), format!("{max:.0}")])
            .style(dim()),
    );
    f.render_widget(chart, area);
}

/// "2026-12-04" → "Dec 4"; anything else as it came.
fn short(label: &str) -> String {
    let date = label
        .get(..10)
        .and_then(|d| d.parse::<jiff::civil::Date>().ok());
    date.map(|d| d.strftime("%b %-d").to_string())
        .unwrap_or_else(|| label.to_owned())
}

fn draw_bars(f: &mut Frame, title: &str, points: &[Bucket], area: Rect) {
    if points.is_empty() {
        f.render_widget(
            Paragraph::new(Line::styled("no data", dim())).block(panel(title)),
            area,
        );
        return;
    }
    // As many groups as fit (two bars and a gap each); few groups get wider bars.
    let inner = area.width.saturating_sub(2);
    let fit = (inner / 3).max(1) as usize;
    let shown = &points[points.len().saturating_sub(fit)..];
    let bar_w = (inner / (shown.len() as u16 * 2 + shown.len() as u16)).clamp(1, 4);
    let groups: Vec<BarGroup> = shown
        .iter()
        .map(|p| {
            BarGroup::default().bars(&[
                Bar::default()
                    .value(p.a)
                    .style(fg(Color::Green))
                    .text_value(String::new()),
                Bar::default()
                    .value(p.b)
                    .style(fg(Color::Red))
                    .text_value(String::new()),
            ])
        })
        .collect();
    let mut chart = BarChart::default()
        .block(panel(title))
        .bar_width(bar_w)
        .bar_gap(0)
        .group_gap(1);
    for g in groups {
        chart = chart.data(g);
    }
    f.render_widget(chart, area);
}

fn draw_table(f: &mut Frame, a: &Analytics, area: Rect) {
    let mut lines = Vec::new();
    if let Some(ai) = &a.ai {
        lines.push(format!(
            "AI teammate: {} handled · {} resolved · {} handed to people · {} taken over · {} in progress",
            ai.handled, ai.resolved, ai.handed_over, ai.taken_over, ai.in_progress
        ));
    }
    let header = Row::new([
        "Teammate",
        "Assigned",
        "Replied to",
        "Replies",
        "Closed",
        "First response",
        "To resolve",
    ])
    .style(Style::new().add_modifier(Modifier::BOLD));
    let rows: Vec<Row> = a
        .teammates
        .iter()
        .map(|t| {
            Row::new([
                t.name.clone(),
                t.assigned.to_string(),
                t.replied_to.to_string(),
                t.replies.to_string(),
                t.closed.to_string(),
                duration(t.median_first_response_ms),
                duration(t.median_resolution_ms),
            ])
        })
        .collect();
    let widths = [
        Constraint::Min(14),
        Constraint::Length(9),
        Constraint::Length(11),
        Constraint::Length(8),
        Constraint::Length(7),
        Constraint::Length(15),
        Constraint::Length(11),
    ];
    let title = lines.first().cloned().unwrap_or_else(|| "Teammates".into());
    f.render_widget(
        Table::new(rows, widths).header(header).block(panel(&title)),
        area,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_read_naturally() {
        assert_eq!(duration(None), "—");
        assert_eq!(duration(Some(45_000.0)), "45 s");
        assert_eq!(duration(Some(23.0 * 60_000.0)), "23 min");
        assert_eq!(duration(Some(5.2 * 3_600_000.0)), "5.2 h");
        assert_eq!(duration(Some(3.0 * 86_400_000.0)), "3.0 d");
        assert_eq!(short("2026-12-04T00:00:00.000Z"), "Dec 4");
    }
}
