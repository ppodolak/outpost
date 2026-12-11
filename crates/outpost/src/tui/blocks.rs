//! An AI teammate's visuals (Inbox's `uiBlocks`) and Jira ticket drafts as
//! terminal lines. Tables, headline figures and charts are drawn; kinds a
//! terminal can't run (interactive apps) say where to open them.

use outpost_core::model::{TicketDraft, UiBlock};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use serde_json::Value;
use unicode_width::UnicodeWidthStr;

fn dim() -> Style {
    Style::new().add_modifier(Modifier::DIM)
}

fn bold() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

/// `text` cut to `width` cells, with "…" when cut.
fn fit(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.to_owned();
    }
    let mut out = String::new();
    for c in text.chars() {
        if out.width() + c.to_string().width() + 1 > width {
            break;
        }
        out.push(c);
    }
    out.push('…');
    out
}

fn pad(text: &str, width: usize) -> String {
    let t = fit(text, width);
    let gap = width.saturating_sub(t.width());
    format!("{t}{}", " ".repeat(gap))
}

fn cell(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Number(n) => number(n.as_f64().unwrap_or(0.0)),
        other => other.to_string(),
    }
}

/// Up to two decimals, no trailing zeros, thousands separated.
fn number(n: f64) -> String {
    let s = format!("{n:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    let (int, frac) = s.split_once('.').map_or((s, None), |(a, b)| (a, Some(b)));
    let (sign, digits) = int.strip_prefix('-').map_or(("", int), |d| ("-", d));
    let mut grouped = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    match frac {
        Some(f) => format!("{sign}{grouped}.{f}"),
        None => format!("{sign}{grouped}"),
    }
}

/// Lines for one visual, indented to sit under the message text.
pub fn block_lines(b: &UiBlock, width: usize) -> Vec<Line<'static>> {
    let w = width.saturating_sub(2).max(10);
    let spec: Value = serde_json::from_str(&b.spec).unwrap_or(Value::Null);
    let mut lines = match b.kind.as_str() {
        "table" => table(&spec, w),
        "kpis" => kpis(&spec, w),
        "chart" => chart(&spec, w),
        "image" => vec![Line::from(Span::styled(
            format!(
                "🖼 {}",
                fit(spec["alt"].as_str().unwrap_or("image"), w.saturating_sub(3))
            ),
            dim(),
        ))],
        kind => vec![Line::from(Span::styled(
            format!("▣ interactive {kind} card: open this message in Inbox to use it"),
            dim(),
        ))],
    };
    if lines.is_empty() {
        lines.push(Line::from(Span::styled(
            format!("▣ {} (could not be read)", b.kind),
            dim(),
        )));
    }
    for l in &mut lines {
        l.spans.insert(0, Span::raw("  "));
    }
    lines
}

fn title(spec: &Value, w: usize) -> Option<Line<'static>> {
    spec["title"]
        .as_str()
        .map(|t| Line::from(Span::styled(fit(t, w), bold())))
}

fn table(spec: &Value, w: usize) -> Vec<Line<'static>> {
    let cols: Vec<String> = spec["columns"]
        .as_array()
        .into_iter()
        .flatten()
        .map(cell)
        .collect();
    let rows: Vec<Vec<String>> = spec["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| r.as_array().into_iter().flatten().map(cell).collect())
        .collect();
    if cols.is_empty() {
        return vec![];
    }
    // Natural widths, then shrink the widest columns until the row fits.
    let mut widths: Vec<usize> = cols.iter().map(|c| c.width()).collect();
    for r in &rows {
        for (i, c) in r.iter().enumerate().take(widths.len()) {
            widths[i] = widths[i].max(c.width());
        }
    }
    let gaps = 2 * (cols.len() - 1);
    while widths.iter().sum::<usize>() + gaps > w {
        let (i, max) = widths
            .iter()
            .copied()
            .enumerate()
            .max_by_key(|(_, x)| *x)
            .unwrap_or((0, 0));
        if max <= 4 {
            break;
        }
        widths[i] = max - 1;
    }
    let row_line = |cells: &[String], style: Style| {
        let text = cells
            .iter()
            .zip(&widths)
            .map(|(c, w)| pad(c, *w))
            .collect::<Vec<_>>()
            .join("  ");
        Line::from(Span::styled(text.trim_end().to_owned(), style))
    };
    let mut out: Vec<Line<'static>> = title(spec, w).into_iter().collect();
    out.push(row_line(&cols, bold()));
    out.push(Line::from(Span::styled(
        "─".repeat((widths.iter().sum::<usize>() + gaps).min(w)),
        dim(),
    )));
    const SHOWN: usize = 20;
    for r in rows.iter().take(SHOWN) {
        out.push(row_line(r, Style::new()));
    }
    if rows.len() > SHOWN {
        out.push(Line::from(Span::styled(
            format!("… {} more rows", rows.len() - SHOWN),
            dim(),
        )));
    }
    out
}

fn kpis(spec: &Value, w: usize) -> Vec<Line<'static>> {
    spec["items"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|i| {
            let value = match &i["value"] {
                Value::Number(n) => number(n.as_f64().unwrap_or(0.0)),
                v => cell(v),
            };
            let unit = i["unit"]
                .as_str()
                .map(|u| format!(" {u}"))
                .unwrap_or_default();
            let mut spans = vec![
                Span::styled(
                    format!("{}  ", fit(i["label"].as_str().unwrap_or(""), w / 2)),
                    dim(),
                ),
                Span::styled(format!("{value}{unit}"), bold()),
            ];
            if let Some(d) = i["deltaPercent"].as_f64() {
                let (arrow, color) = if d >= 0.0 {
                    ("▲", Color::Green)
                } else {
                    ("▼", Color::Red)
                };
                spans.push(Span::styled(
                    format!("  {arrow} {}%", number(d.abs())),
                    Style::new().fg(color),
                ));
            }
            Line::from(spans)
        })
        .collect()
}

const SPARK: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

fn chart(spec: &Value, w: usize) -> Vec<Line<'static>> {
    let labels: Vec<String> = spec["labels"]
        .as_array()
        .into_iter()
        .flatten()
        .map(cell)
        .collect();
    let series: Vec<(String, Vec<f64>)> = spec["series"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|s| {
            (
                s["name"].as_str().unwrap_or("").to_owned(),
                s["values"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_f64)
                    .collect(),
            )
        })
        .collect();
    if series.is_empty() {
        return vec![];
    }
    let unit = spec["unit"]
        .as_str()
        .map(|u| format!(" {u}"))
        .unwrap_or_default();
    let mut out: Vec<Line<'static>> = title(spec, w).into_iter().collect();
    let bar = spec["type"] == "bar" && series.len() == 1;
    if bar {
        // One bar per label, scaled to the largest value.
        let values = &series[0].1;
        let max = values
            .iter()
            .copied()
            .fold(0.0_f64, f64::max)
            .max(f64::MIN_POSITIVE);
        let label_w = labels
            .iter()
            .map(|l| l.width())
            .max()
            .unwrap_or(0)
            .min(w / 3);
        let bar_w = w.saturating_sub(label_w + 14).max(4);
        for (l, v) in labels.iter().zip(values).take(20) {
            let n = ((v / max) * bar_w as f64).round().max(0.0) as usize;
            out.push(Line::from(vec![
                Span::styled(pad(l, label_w), dim()),
                Span::raw(" "),
                Span::styled(
                    "█".repeat(n.max(usize::from(*v > 0.0))),
                    Style::new().fg(Color::Cyan),
                ),
                Span::raw(format!(" {}{unit}", number(*v))),
            ]));
        }
    } else {
        // A sparkline per series: the shape over time, with its range.
        let name_w = series
            .iter()
            .map(|(n, _)| n.width())
            .max()
            .unwrap_or(0)
            .min(w / 3);
        for (name, values) in &series {
            let (lo, hi) = values
                .iter()
                .fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
            let span = (hi - lo).max(f64::MIN_POSITIVE);
            let spark: String = values
                .iter()
                .take(w.saturating_sub(name_w + 24))
                .map(|v| SPARK[(((v - lo) / span) * 7.0).round() as usize])
                .collect();
            out.push(Line::from(vec![
                Span::styled(pad(name, name_w), dim()),
                Span::raw(" "),
                Span::styled(spark, Style::new().fg(Color::Cyan)),
                Span::styled(format!(" {}–{}{unit}", number(lo), number(hi)), dim()),
            ]));
        }
        if let (Some(first), Some(last)) = (labels.first(), labels.last()) {
            out.push(Line::from(Span::styled(
                format!("{} → {}", fit(first, 20), fit(last, 20)),
                dim(),
            )));
        }
    }
    out
}

/// A Jira ticket drafted from a message: what it is and where it stands.
pub fn ticket_draft_lines(d: &TicketDraft, width: usize) -> Vec<Line<'static>> {
    let w = width.saturating_sub(4).max(10);
    let (state, color) = match d.status.as_str() {
        "Accepted" => ("created", Color::Green),
        "Rejected" => ("dismissed", Color::DarkGray),
        "Failed" => ("failed", Color::Red),
        "Drafting" => ("drafting…", Color::Yellow),
        "Accepting" => ("creating…", Color::Yellow),
        _ => ("waiting for review", Color::Yellow),
    };
    let bar = || Span::styled("  ▎ ", Style::new().fg(Color::Blue));
    let mut out = vec![Line::from(vec![
        bar(),
        Span::styled("🎫 Jira ticket ", bold()),
        Span::styled(state, Style::new().fg(color)),
    ])];
    if let Some(t) = &d.title {
        out.push(Line::from(vec![bar(), Span::styled(fit(t, w), bold())]));
    }
    let meta: Vec<String> = [d.issue_type.clone(), d.priority.clone()]
        .into_iter()
        .flatten()
        .chain((!d.labels.is_empty()).then(|| d.labels.join(", ")))
        .collect();
    if !meta.is_empty() {
        out.push(Line::from(vec![
            bar(),
            Span::styled(fit(&meta.join(" · "), w), dim()),
        ]));
    }
    match (&d.jira_key, &d.jira_url, &d.failed_reason) {
        (Some(k), url, _) => out.push(Line::from(vec![
            bar(),
            Span::styled(k.clone(), bold()),
            Span::styled(
                url.as_deref().map(|u| format!("  {u}")).unwrap_or_default(),
                dim(),
            ),
        ])),
        (None, _, Some(reason)) if d.status == "Failed" => out.push(Line::from(vec![
            bar(),
            Span::styled(fit(reason, w), Style::new().fg(Color::Red)),
        ])),
        _ => {}
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(lines: &[Line]) -> String {
        lines
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn block(kind: &str, spec: &str) -> UiBlock {
        UiBlock {
            kind: kind.into(),
            spec: spec.into(),
        }
    }

    #[test]
    fn tables_align_and_fit() {
        let t = text(&block_lines(
            &block(
                "table",
                r#"{"title":"Top customers","columns":["Customer","Tickets"],"rows":[["Acme",12],["Northwind Traders",3.5]]}"#,
            ),
            40,
        ));
        assert!(t.contains("Top customers"));
        assert!(t.contains("Customer           Tickets"), "{t}");
        assert!(t.contains("Northwind Traders  3.5"), "{t}");
        assert!(t.lines().all(|l| l.width() <= 40), "{t}");
    }

    #[test]
    fn kpis_and_charts_render() {
        let k = text(&block_lines(
            &block(
                "kpis",
                r#"{"items":[{"label":"Revenue","value":12500,"unit":"EUR","deltaPercent":-3.25}]}"#,
            ),
            60,
        ));
        assert!(k.contains("Revenue  12,500 EUR  ▼ 3.25%"), "{k}");
        let bars = text(&block_lines(
            &block(
                "chart",
                r#"{"type":"bar","title":"Tickets","labels":["Mon","Tue"],"series":[{"name":"x","values":[10,5]}]}"#,
            ),
            40,
        ));
        assert!(
            bars.contains("Mon ") && bars.contains("█") && bars.contains(" 10"),
            "{bars}"
        );
        let line = text(&block_lines(
            &block(
                "chart",
                r#"{"type":"line","title":"Reconnects","unit":"/h","labels":["d1","d3"],"series":[{"name":"prod","values":[1200,600,90]}]}"#,
            ),
            60,
        ));
        assert!(
            line.contains("█") && line.contains("▁") && line.contains("90–1,200 /h"),
            "{line}"
        );
        let other = text(&block_lines(&block("mcp-app", "{}"), 60));
        assert!(other.contains("open this message in Inbox"), "{other}");
    }

    #[test]
    fn jira_drafts_show_state_and_key() {
        let d = TicketDraft {
            status: "Accepted".into(),
            title: Some("Login loop after reset".into()),
            issue_type: Some("Bug".into()),
            priority: Some("High".into()),
            labels: vec!["auth".into()],
            jira_key: Some("SUP-42".into()),
            jira_url: Some("https://jira.example/browse/SUP-42".into()),
            failed_reason: None,
        };
        let t = text(&ticket_draft_lines(&d, 80));
        assert!(
            t.contains("Jira ticket created")
                && t.contains("Bug · High · auth")
                && t.contains("SUP-42"),
            "{t}"
        );
    }
}
