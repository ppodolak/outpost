//! Message text to styled terminal lines (ADR-0009, ADR-0015).
//!
//! Chat text is CommonMark with chat conventions: single newlines are line
//! breaks, `@name` mentions, `:shortcode:` emoji. Code blocks are highlighted
//! with syntect, mapped onto the 16 ANSI colours so the user's theme applies.

use std::sync::OnceLock;

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use syntect::easy::ScopeRangeIterator;
use syntect::parsing::{ParseState, ScopeStack, SyntaxSet};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::view::{dim, fg};

pub const SHORTCODES: &[(&str, &str)] = &[
    ("+1", "👍"),
    ("thumbsup", "👍"),
    ("-1", "👎"),
    ("tada", "🎉"),
    ("joy", "😂"),
    ("smile", "😄"),
    ("eyes", "👀"),
    ("rocket", "🚀"),
    ("white_check_mark", "✅"),
    ("pray", "🙏"),
    ("fire", "🔥"),
    ("heart", "❤"),
    ("wave", "👋"),
    ("thinking", "🤔"),
    ("100", "💯"),
    ("warning", "⚠"),
    ("x", "❌"),
    ("bug", "🐛"),
    ("sparkles", "✨"),
    ("coffee", "☕"),
    ("clap", "👏"),
    ("slightly_smiling_face", "🙂"),
    ("sweat_smile", "😅"),
    ("ok_hand", "👌"),
    ("muscle", "💪"),
];

/// Display-safe text: no control characters, `:shortcodes:` replaced,
/// emoji sequences whose width terminals disagree on simplified (ADR-0015).
pub fn clean(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\n' | '\t' => out.push(if c == '\t' { ' ' } else { c }),
            c if c.is_control() => {}
            // Variation selector 16 and skin-tone modifiers change width in some terminals only.
            '\u{FE0F}' | '\u{1F3FB}'..='\u{1F3FF}' => {}
            // Zero-width joiner: keep the first emoji of the sequence, drop the rest.
            '\u{200D}' => {
                chars.next();
            }
            _ => out.push(c),
        }
    }
    replace_shortcodes(&out)
}

fn replace_shortcodes(s: &str) -> String {
    if !s.contains(':') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find(':') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let end = after.find(':').filter(|&e| {
            e > 0
                && after[..e]
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '+' || c == '-')
        });
        match end.and_then(|e| {
            SHORTCODES
                .iter()
                .find(|(k, _)| *k == &after[..e])
                .map(|(_, v)| (e, v))
        }) {
            Some((e, emoji)) => {
                out.push_str(emoji);
                rest = &after[e + 1..];
            }
            None => {
                out.push(':');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Styled word wrap: keeps span styles across line breaks.
struct Wrapper {
    width: usize,
    lines: Vec<Line<'static>>,
    cur: Vec<Span<'static>>,
    cur_w: usize,
    /// Prefix for continuation lines (indent, quote bar).
    prefix: Vec<Span<'static>>,
    prefix_w: usize,
    pending_space: bool,
}

impl Wrapper {
    fn new(width: usize) -> Self {
        Self {
            width: width.max(4),
            lines: vec![],
            cur: vec![],
            cur_w: 0,
            prefix: vec![],
            prefix_w: 0,
            pending_space: false,
        }
    }

    fn set_prefix(&mut self, prefix: Vec<Span<'static>>) {
        self.prefix_w = prefix.iter().map(|s| s.content.width()).sum();
        self.prefix = prefix;
    }

    fn start_line(&mut self, first_prefix: Option<Vec<Span<'static>>>) {
        let p = first_prefix.unwrap_or_else(|| self.prefix.clone());
        self.cur_w = p.iter().map(|s| s.content.width()).sum();
        self.cur = p;
        self.pending_space = false;
    }

    fn line_has_text(&self) -> bool {
        self.cur_w > self.prefix_w
    }

    fn break_line(&mut self) {
        let line = Line::from(std::mem::take(&mut self.cur));
        self.lines.push(line);
        self.start_line(None);
    }

    fn push_word(&mut self, word: &str, style: Style) {
        let ww = word.width();
        let space = usize::from(self.pending_space && self.line_has_text());
        if self.line_has_text() && self.cur_w + space + ww > self.width {
            self.break_line();
        } else if space == 1 {
            self.cur.push(Span::raw(" "));
            self.cur_w += 1;
        }
        self.pending_space = false;
        if self.prefix_w + ww <= self.width {
            self.cur.push(Span::styled(word.to_owned(), style));
            self.cur_w += ww;
            return;
        }
        // Longer than a line: split by characters.
        let mut chunk = String::new();
        for ch in word.chars() {
            let cw = ch.width().unwrap_or(0);
            if self.cur_w + cw > self.width {
                self.cur
                    .push(Span::styled(std::mem::take(&mut chunk), style));
                self.break_line();
            }
            chunk.push(ch);
            self.cur_w += cw;
        }
        self.cur.push(Span::styled(chunk, style));
    }

    fn push_text(&mut self, text: &str, style: Style, me_tag: &str) {
        for (i, part) in text.split('\n').enumerate() {
            if i > 0 {
                self.break_line();
            }
            for (j, word) in part.split(' ').enumerate() {
                if j > 0 {
                    self.pending_space = true;
                }
                if word.is_empty() {
                    continue;
                }
                let style = if !me_tag.is_empty()
                    && word.trim_end_matches(|c: char| !c.is_alphanumeric()) == me_tag
                {
                    style
                        .patch(fg(Color::Yellow))
                        .add_modifier(Modifier::BOLD | Modifier::REVERSED)
                } else if word.starts_with('@') && word.len() > 1 {
                    style.patch(fg(Color::Cyan))
                } else if word.starts_with("https://") || word.starts_with("http://") {
                    style
                        .patch(fg(Color::Blue))
                        .add_modifier(Modifier::UNDERLINED)
                } else {
                    style
                };
                self.push_word(word, style);
            }
        }
    }

    fn finish_block(&mut self) {
        if self.line_has_text() {
            self.break_line();
        }
    }

    fn into_lines(mut self) -> Vec<Line<'static>> {
        self.finish_block();
        while self.lines.last().is_some_and(|l| l.width() == 0) {
            self.lines.pop();
        }
        self.lines
    }
}

fn syntaxes() -> &'static SyntaxSet {
    static SET: OnceLock<SyntaxSet> = OnceLock::new();
    SET.get_or_init(SyntaxSet::load_defaults_newlines)
}

fn scope_style(stack: &ScopeStack) -> Style {
    // Innermost scope wins.
    for scope in stack.as_slice().iter().rev() {
        let name = scope.build_string();
        let style = match () {
            _ if name.starts_with("comment") => dim().add_modifier(Modifier::ITALIC),
            _ if name.starts_with("string") => fg(Color::Green),
            _ if name.starts_with("constant.numeric") || name.starts_with("constant.language") => {
                fg(Color::Yellow)
            }
            _ if name.starts_with("keyword") || name.starts_with("storage") => fg(Color::Magenta),
            _ if name.starts_with("entity.name.function")
                || name.starts_with("support.function") =>
            {
                fg(Color::Blue)
            }
            _ if name.starts_with("entity.name") || name.starts_with("support.type") => {
                fg(Color::Cyan)
            }
            _ if name.starts_with("variable.parameter") => fg(Color::Red),
            _ => continue,
        };
        return style;
    }
    Style::new()
}

/// Highlights `code` for `lang` (a fence tag or file extension). Unknown
/// languages come back unstyled. Lines are not wrapped.
pub fn highlight(code: &str, lang: &str) -> Vec<Vec<Span<'static>>> {
    let set = syntaxes();
    let syntax = set
        .find_syntax_by_token(lang)
        .or_else(|| set.find_syntax_by_extension(lang))
        .filter(|_| !lang.is_empty());
    let Some(syntax) = syntax else {
        return code
            .lines()
            .map(|l| vec![Span::raw(l.to_owned())])
            .collect();
    };
    let mut state = ParseState::new(syntax);
    let mut stack = ScopeStack::new();
    let mut out = Vec::new();
    for line in syntect::util::LinesWithEndings::from(code) {
        let Ok(ops) = state.parse_line(line, set) else {
            out.push(vec![Span::raw(line.trim_end_matches('\n').to_owned())]);
            continue;
        };
        let mut spans = Vec::new();
        for (range, op) in ScopeRangeIterator::new(&ops, line) {
            let _ = stack.apply(op);
            let text = line[range].trim_end_matches('\n');
            if !text.is_empty() {
                spans.push(Span::styled(text.to_owned(), scope_style(&stack)));
            }
        }
        out.push(spans);
    }
    out
}

fn truncate_spans(spans: Vec<Span<'static>>, width: usize) -> Vec<Span<'static>> {
    let mut out = Vec::new();
    let mut w = 0;
    for s in spans {
        let sw = s.content.width();
        if w + sw <= width {
            w += sw;
            out.push(s);
            continue;
        }
        let mut cut = String::new();
        for ch in s.content.chars() {
            let cw = ch.width().unwrap_or(0);
            if w + cw + 1 > width {
                break;
            }
            cut.push(ch);
            w += cw;
        }
        out.push(Span::styled(cut, s.style));
        out.push(Span::styled("…", dim()));
        break;
    }
    out
}

/// Renders chat markdown into lines at most `width` columns wide.
/// `me_tag` (e.g. "@you") is highlighted wherever it appears.
pub fn render(text: &str, width: usize, me_tag: &str) -> Vec<Line<'static>> {
    let text = clean(text);
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS);
    let mut w = Wrapper::new(width);
    w.start_line(None);

    let mut style_stack: Vec<Style> = vec![Style::new()];
    let mut lists: Vec<Option<u64>> = Vec::new();
    let mut quote_depth = 0usize;
    let mut code: Option<(String, String)> = None;
    let mut link: Option<String> = None;
    let mut table: Option<Vec<Vec<String>>> = None;
    let mut cell = String::new();

    let prefix_for = |quote_depth: usize, lists: &Vec<Option<u64>>| -> Vec<Span<'static>> {
        let mut p = Vec::new();
        for _ in 0..quote_depth {
            p.push(Span::styled("│ ", dim()));
        }
        if !lists.is_empty() {
            p.push(Span::raw("  ".repeat(lists.len())));
        }
        p
    };

    for event in Parser::new_ext(&text, opts) {
        let style = *style_stack.last().unwrap_or(&Style::new());
        if let Some(rows) = table.as_mut() {
            match event {
                Event::Text(t) | Event::Code(t) => cell.push_str(&t),
                Event::End(TagEnd::TableCell) => rows
                    .last_mut()
                    .map(|r| r.push(std::mem::take(&mut cell)))
                    .unwrap_or(()),
                Event::Start(Tag::TableHead | Tag::TableRow) => rows.push(Vec::new()),
                Event::End(TagEnd::Table) => {
                    let rows = table.take().unwrap_or_default();
                    render_table(&mut w, &rows);
                }
                _ => {}
            }
            continue;
        }
        match event {
            Event::Start(Tag::Paragraph) => {}
            Event::End(TagEnd::Paragraph) => {
                w.finish_block();
                if lists.is_empty() && quote_depth == 0 {
                    w.lines.push(Line::raw(""));
                }
            }
            Event::Start(Tag::Heading { level, .. }) => {
                let mut s = style.add_modifier(Modifier::BOLD);
                if level == HeadingLevel::H1 {
                    s = s.add_modifier(Modifier::UNDERLINED);
                }
                style_stack.push(s);
            }
            Event::End(TagEnd::Heading(_)) => {
                style_stack.pop();
                w.finish_block();
            }
            Event::Start(Tag::BlockQuote(_)) => {
                w.finish_block();
                quote_depth += 1;
                w.set_prefix(prefix_for(quote_depth, &lists));
                w.start_line(None);
                style_stack.push(style.add_modifier(Modifier::ITALIC));
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                w.finish_block();
                quote_depth -= 1;
                style_stack.pop();
                w.set_prefix(prefix_for(quote_depth, &lists));
                w.start_line(None);
            }
            Event::Start(Tag::List(start)) => {
                w.finish_block();
                lists.push(start);
            }
            Event::End(TagEnd::List(_)) => {
                lists.pop();
                w.set_prefix(prefix_for(quote_depth, &lists));
                w.start_line(None);
            }
            Event::Start(Tag::Item) => {
                w.finish_block();
                let depth = lists.len();
                let bullet = match lists.last_mut() {
                    Some(Some(n)) => {
                        let b = format!("{n}. ");
                        *n += 1;
                        b
                    }
                    _ => if depth > 1 { "◦ " } else { "• " }.to_owned(),
                };
                let mut first = prefix_for(quote_depth, &lists[..depth - 1].to_vec());
                first.push(Span::styled(bullet.clone(), fg(Color::Cyan)));
                let mut cont = prefix_for(quote_depth, &lists[..depth - 1].to_vec());
                cont.push(Span::raw(" ".repeat(bullet.width())));
                w.set_prefix(cont);
                w.start_line(Some(first));
            }
            Event::End(TagEnd::Item) => w.finish_block(),
            Event::TaskListMarker(done) => {
                w.push_word(if done { "☑" } else { "☐" }, fg(Color::Cyan));
                w.pending_space = true;
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                w.finish_block();
                let lang = match kind {
                    CodeBlockKind::Fenced(l) => {
                        l.split_whitespace().next().unwrap_or("").to_owned()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                code = Some((lang, String::new()));
            }
            Event::End(TagEnd::CodeBlock) => {
                let (lang, body) = code.take().unwrap_or_default();
                let bar = || Span::styled("▎ ", fg(Color::Magenta));
                if !lang.is_empty() {
                    w.lines
                        .push(Line::from(vec![bar(), Span::styled(lang.clone(), dim())]));
                }
                for spans in highlight(body.trim_end_matches('\n'), &lang) {
                    let mut line = w.prefix.clone();
                    line.push(bar());
                    line.extend(truncate_spans(
                        spans,
                        w.width.saturating_sub(w.prefix_w + 2),
                    ));
                    w.lines.push(Line::from(line));
                }
                w.lines.push(Line::raw(""));
                w.start_line(None);
            }
            Event::Text(t) => match code.as_mut() {
                Some((_, body)) => body.push_str(&t),
                None => w.push_text(&t, style, me_tag),
            },
            Event::Code(t) => w.push_word(&t, style.patch(fg(Color::Magenta))),
            Event::Start(Tag::Emphasis) => style_stack.push(style.add_modifier(Modifier::ITALIC)),
            Event::Start(Tag::Strong) => style_stack.push(style.add_modifier(Modifier::BOLD)),
            Event::Start(Tag::Strikethrough) => {
                style_stack.push(style.add_modifier(Modifier::CROSSED_OUT))
            }
            Event::End(TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough) => {
                style_stack.pop();
            }
            Event::Start(Tag::Link { dest_url, .. }) => {
                link = Some(dest_url.to_string());
                style_stack.push(
                    style
                        .patch(fg(Color::Blue))
                        .add_modifier(Modifier::UNDERLINED),
                );
            }
            Event::End(TagEnd::Link) => {
                style_stack.pop();
                // Show the target when the label hides it, so a link cannot disguise where it goes.
                if let Some(url) = link.take() {
                    let shown = w.cur.iter().rev().take(4).any(|s| {
                        s.content.contains(
                            url.trim_start_matches("https://")
                                .trim_start_matches("http://"),
                        )
                    });
                    if !shown {
                        w.pending_space = true;
                        w.push_word(&format!("({url})"), dim());
                    }
                }
            }
            Event::SoftBreak | Event::HardBreak => w.break_line(),
            Event::Rule => {
                w.finish_block();
                w.lines
                    .push(Line::styled("─".repeat(w.width.min(40)), dim()));
            }
            Event::Start(Tag::Table(_)) => {
                w.finish_block();
                table = Some(Vec::new());
            }
            // Raw HTML in chat: show as text rather than interpret it.
            Event::Html(t) | Event::InlineHtml(t) => w.push_text(&t, dim(), ""),
            _ => {}
        }
    }
    w.into_lines()
}

fn render_table(w: &mut Wrapper, rows: &[Vec<String>]) {
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..cols)
        .map(|c| {
            rows.iter()
                .filter_map(|r| r.get(c))
                .map(|s| s.width())
                .max()
                .unwrap_or(0)
        })
        .collect();
    let total: usize = widths.iter().sum::<usize>() + 3 * cols.saturating_sub(1);
    let header = rows.first().cloned().unwrap_or_default();
    if total <= w.width {
        for (i, row) in rows.iter().enumerate() {
            let mut spans = Vec::new();
            for (c, width) in widths.iter().enumerate() {
                if c > 0 {
                    spans.push(Span::styled(" │ ", dim()));
                }
                let cell = row.get(c).map(String::as_str).unwrap_or("");
                let style = if i == 0 {
                    Style::new().add_modifier(Modifier::BOLD)
                } else {
                    Style::new()
                };
                spans.push(Span::styled(
                    format!("{cell}{}", " ".repeat(width - cell.width())),
                    style,
                ));
            }
            w.lines.push(Line::from(spans));
            if i == 0 {
                w.lines.push(Line::styled("─".repeat(total), dim()));
            }
        }
    } else {
        // Too wide: one "header: value" line per cell.
        for row in rows.iter().skip(1) {
            for (c, cell) in row.iter().enumerate() {
                let label = header.get(c).cloned().unwrap_or_default();
                w.lines.push(Line::from(vec![
                    Span::styled(format!("{label}: "), dim()),
                    Span::raw(cell.clone()),
                ]));
            }
            w.lines.push(Line::raw(""));
        }
    }
    w.start_line(None);
}

/// Plain email body: wrapped, with quoted history (`>` lines) collapsed.
pub fn render_email(body: &str, width: usize) -> Vec<Line<'static>> {
    let body = clean(body);
    let mut out = Vec::new();
    let mut quoted = 0usize;
    let flush = |out: &mut Vec<Line<'static>>, quoted: &mut usize| {
        if *quoted > 0 {
            out.push(Line::styled(format!("[… quoted {} lines]", *quoted), dim()));
            *quoted = 0;
        }
    };
    let mut signature = false;
    for line in body.lines() {
        if line.trim_start().starts_with('>') {
            quoted += 1;
            continue;
        }
        flush(&mut out, &mut quoted);
        signature |= line == "-- ";
        let mut wr = Wrapper::new(width);
        wr.start_line(None);
        wr.push_text(line, if signature { dim() } else { Style::new() }, "");
        let lines = wr.into_lines();
        if lines.is_empty() {
            out.push(Line::raw(""));
        }
        out.extend(lines);
    }
    flush(&mut out, &mut quoted);
    out
}

/// The `(label, url)` of each `<a href>` in an HTML template.
pub fn html_links(html: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(i) = rest.find("<a ") {
        rest = &rest[i..];
        let Some(end) = rest.find('>') else { break };
        let tag = &rest[..end];
        let url = tag.find("href=").and_then(|h| {
            let v = &tag[h + 5..];
            let q = v.chars().next()?;
            if q == '"' || q == '\'' {
                v[1..].find(q).map(|e| v[1..1 + e].to_owned())
            } else {
                Some(v.split_whitespace().next().unwrap_or("").to_owned())
            }
        });
        let body = &rest[end + 1..];
        let close = body.find("</a>").unwrap_or(body.len());
        let mut label = String::new();
        let mut in_tag = false;
        for c in body[..close].chars() {
            match c {
                '<' => in_tag = true,
                '>' => in_tag = false,
                c if !in_tag => label.push(c),
                _ => {}
            }
        }
        if let Some(url) = url {
            let decode = |t: &str| {
                t.replace("&amp;", "&")
                    .replace("&quot;", "\"")
                    .replace("&#39;", "'")
                    .replace("&lt;", "<")
                    .replace("&gt;", ">")
            };
            out.push((
                decode(&label)
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
                decode(&url),
            ));
        }
        rest = &body[close..];
    }
    out
}

/// The `(label, url)` of each link in a Markdown message.
pub fn markdown_links(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut cur: Option<(String, String)> = None;
    for ev in Parser::new(text) {
        match ev {
            Event::Start(Tag::Link { dest_url, .. }) => {
                cur = Some((String::new(), dest_url.to_string()))
            }
            Event::Text(t) | Event::Code(t) => {
                if let Some((label, _)) = cur.as_mut() {
                    label.push_str(&t);
                }
            }
            Event::End(TagEnd::Link) => out.extend(cur.take()),
            _ => {}
        }
    }
    out
}

/// Web addresses written out in plain text.
pub fn bare_urls(text: &str) -> Vec<(String, String)> {
    text.split_whitespace()
        .map(|w| {
            w.trim_start_matches(['<', '('])
                .trim_end_matches(['>', ')', ',', '.', ';'])
        })
        .filter(|w| w.starts_with("https://") || w.starts_with("http://"))
        .map(|w| (String::new(), w.to_owned()))
        .collect()
}

/// Every link in a chat message: its template's or Markdown's links, written-out
/// addresses and the link preview; each address once.
pub fn message_links(m: &outpost_core::model::Message) -> Vec<(String, String)> {
    let mut links = match &m.rich_html {
        Some(html) => html_links(html),
        None => {
            let mut l = markdown_links(&m.text);
            l.extend(bare_urls(&m.text));
            l
        }
    };
    if let Some(p) = &m.link {
        links.push((p.title.clone().unwrap_or_default(), p.url.clone()));
    }
    dedupe_links(links)
}

/// One entry per address, keeping the first label that is not empty.
pub fn dedupe_links(links: Vec<(String, String)>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (label, url) in links {
        match out.iter_mut().find(|(_, u)| *u == url) {
            Some(e) if e.0.is_empty() => e.0 = label,
            Some(_) => {}
            None => out.push((label, url)),
        }
    }
    out
}

/// Click targets for the underlined runs of `lines[from..]`: (line, column, width, address).
pub fn link_targets(
    lines: &[Line<'_>],
    from: usize,
    links: &[(String, String)],
) -> Vec<(usize, u16, u16, String)> {
    let mut out = Vec::new();
    for (n, l) in lines.iter().enumerate().skip(from) {
        let mut x = 0u16;
        for span in &l.spans {
            let w = span.content.width() as u16;
            if span.style.add_modifier.contains(Modifier::UNDERLINED)
                && let Some(url) = link_for(&span.content, links)
            {
                out.push((n, x, w, url));
            }
            x += w;
        }
    }
    out
}

/// The address behind a piece of underlined text: the text itself when it is
/// an address, else the link whose label it is part of.
pub fn link_for(text: &str, links: &[(String, String)]) -> Option<String> {
    let t = text.trim().trim_end_matches([')', ',', '.', ';']);
    if t.starts_with("https://") || t.starts_with("http://") {
        return Some(t.to_owned());
    }
    if t.is_empty() {
        return None;
    }
    links
        .iter()
        .find(|(label, _)| !label.is_empty() && (label.contains(t) || t.contains(label.as_str())))
        .map(|(_, url)| url.clone())
}

/// A colour worth keeping on any terminal background: saturated enough to be
/// a colour rather than a grey, with luminance inside `lo..=hi`.
fn meaningful(c: &html2text::Colour, lo: f64, hi: f64) -> bool {
    let [r, g, b] = [c.r, c.g, c.b].map(|v| f64::from(v) / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let saturation = if max == 0.0 { 0.0 } else { (max - min) / max };
    let luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    saturation >= 0.35 && (lo..=hi).contains(&luminance)
}

/// HTML with inline colours (an incoming webhook's template, e.g.
/// `<span style="color:#e11d48">FIRING</span>`) as terminal lines: colours,
/// bold, italics, code and links kept. `NO_COLOR` drops the colours.
pub fn render_rich_html(html: &str, width: usize) -> Vec<Line<'static>> {
    use html2text::render::RichAnnotation as A;
    let width = width.max(10);
    // Tables are layout in these templates: aligned text, no box-drawing borders.
    let Ok(lines) = html2text::config::rich()
        .use_doc_css()
        .no_table_borders()
        .allow_width_overflow()
        .lines_from_read(html.as_bytes(), width)
    else {
        return vec![Line::raw(clean(
            &html2text::from_read(html.as_bytes(), width).unwrap_or_default(),
        ))];
    };
    let colours = !super::view::no_color();
    let rgb = |c: &html2text::Colour| Color::Rgb(c.r, c.g, c.b);
    // Templates are designed for a white email page. Keep the colours that say
    // something (a red FIRING, a green badge); drop near-black text, white and
    // pale backgrounds, which vanish or glare on a dark terminal.
    let keep_fg = |c: &html2text::Colour| meaningful(c, 0.12, 0.92);
    let keep_bg = |c: &html2text::Colour| meaningful(c, 0.12, 0.70);
    let mut out: Vec<Line<'static>> = lines
        .iter()
        .map(|line| {
            Line::from(
                line.tagged_strings()
                    .map(|ts| {
                        let mut style = Style::new();
                        for a in &ts.tag {
                            style = match a {
                                A::Strong => style.add_modifier(Modifier::BOLD),
                                A::Emphasis => style.add_modifier(Modifier::ITALIC),
                                A::Strikeout => style.add_modifier(Modifier::CROSSED_OUT),
                                A::Code | A::Preformat(_) => style.patch(fg(Color::Magenta)),
                                A::Link(_) => style.add_modifier(Modifier::UNDERLINED),
                                A::Colour(c) if colours && keep_fg(c) => style.fg(rgb(c)),
                                A::BgColour(c) if colours && keep_bg(c) => style.bg(rgb(c)),
                                _ => style,
                            };
                        }
                        // The text is ours to show, never terminal control codes.
                        Span::styled(clean(&ts.s), style)
                    })
                    .collect::<Vec<_>>(),
            )
        })
        .collect();
    while out.last().is_some_and(|l| l.width() == 0) {
        out.pop();
    }
    // The card's accent (its coloured left border or the gradient behind its
    // title: green for resolved, red for firing) as a stripe down the message.
    if colours && let Some(c) = accent_colour(html) {
        for l in &mut out {
            l.spans.insert(0, Span::styled("▎ ", Style::new().fg(c)));
        }
    }
    out
}

/// The first meaningful colour in a template's `border-left` or a
/// `linear-gradient(…)`: what the web app shows as the card's stripe.
fn accent_colour(html: &str) -> Option<Color> {
    let lower = html.to_ascii_lowercase();
    let hex_after = |from: usize| -> Option<Color> {
        let rest = &lower[from..];
        let end = rest.find([';', '"', '\'']).unwrap_or(rest.len());
        let decl = &rest[..end];
        let i = decl.find('#')?;
        let hex: String = decl[i + 1..]
            .chars()
            .take_while(|c| c.is_ascii_hexdigit())
            .collect();
        let hex = match hex.len() {
            3 | 4 => hex.chars().take(3).flat_map(|c| [c, c]).collect::<String>(),
            6 | 8 => hex[..6].to_owned(),
            _ => return None,
        };
        let v = u32::from_str_radix(&hex, 16).ok()?;
        let c = html2text::Colour {
            r: (v >> 16) as u8,
            g: (v >> 8) as u8,
            b: v as u8,
        };
        meaningful(&c, 0.12, 0.85).then_some(Color::Rgb(c.r, c.g, c.b))
    };
    ["border-left:", "border-left-color:", "linear-gradient("]
        .iter()
        .flat_map(|key| {
            lower
                .match_indices(key)
                .map(|(i, k)| i + k.len())
                .collect::<Vec<_>>()
        })
        .find_map(hex_after)
}

#[cfg(test)]
mod tests {

    #[test]
    fn webhook_html_keeps_its_colours() {
        let html = r#"<p><strong>Grafana</strong> alert: <span style="color:#e11d48">FIRING</span></p><p style="background-color:#dc2626">CRITICAL</p>"#;
        let lines = render_rich_html(html, 60);
        let spans: Vec<_> = lines.iter().flat_map(|l| l.spans.iter()).collect();
        let firing = spans
            .iter()
            .find(|s| s.content.contains("FIRING"))
            .expect("text kept");
        assert_eq!(
            firing.style.fg,
            Some(Color::Rgb(0xe1, 0x1d, 0x48)),
            "{lines:?}"
        );
        let grafana = spans
            .iter()
            .find(|s| s.content.contains("Grafana"))
            .unwrap();
        assert!(grafana.style.add_modifier.contains(Modifier::BOLD));
        let badge = spans
            .iter()
            .find(|s| s.content.contains("CRITICAL"))
            .unwrap();
        assert_eq!(
            badge.style.bg,
            Some(Color::Rgb(0xdc, 0x26, 0x26)),
            "{lines:?}"
        );
    }

    /// Renders a saved message's HTML for a look by hand:
    /// `OUTPOST_HTML_FILE=alert.html cargo test -p outpost show_html_file -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn show_html_file() {
        let html = std::fs::read_to_string(std::env::var("OUTPOST_HTML_FILE").unwrap()).unwrap();
        for l in render_rich_html(&html, 80) {
            let marks: String = l
                .spans
                .iter()
                .filter(|s| s.style.fg.is_some() || s.style.bg.is_some())
                .map(|s| format!(" [{:?}/{:?}: {}]", s.style.fg, s.style.bg, s.content.trim()))
                .collect();
            println!(
                "{}{}",
                l.spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>(),
                marks
            );
        }
    }

    /// Alert templates in the wild: tables for layout, colours for a white page.
    #[test]
    fn webhook_tables_and_page_colours_fit_a_terminal() {
        let html = r#"<div style="background:#ffffff;max-width:560px"><div style="padding:11px 16px;background:#f8fafc"><strong style="color:#0f172a">Disk almost full</strong> <span style="color:#16a34a">OK</span></div>
<table style="border-collapse:collapse"><tr><td style="color:#64748b">host</td><td style="color:#0f172a">db-1</td></tr><tr><td style="color:#64748b">usage</td><td style="color:#0f172a">93%</td></tr></table></div>"#;
        let lines = render_rich_html(html, 60);
        let text: String = lines
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>()
                    + "\n"
            })
            .collect();
        assert!(
            !text.chars().any(|c| ('\u{2500}'..='\u{257f}').contains(&c)),
            "no table borders: {text}"
        );
        assert!(
            text.contains("host") && text.contains("db-1") && text.contains("93%"),
            "{text}"
        );
        let spans: Vec<_> = lines.iter().flat_map(|l| l.spans.iter()).collect();
        let span = |t: &str| spans.iter().find(|s| s.content.contains(t)).unwrap();
        // Near-black text and grey labels take the terminal's own colour; white and pale backgrounds go.
        assert_eq!(span("db-1").style.fg, None);
        assert_eq!(span("host").style.fg, None);
        assert_eq!(span("Disk").style.bg, None);
        // A status colour stays.
        assert_eq!(span("OK").style.fg, Some(Color::Rgb(0x16, 0xa3, 0x4a)));
    }

    #[test]
    fn links_are_found_for_clicks() {
        let html = r#"<p>Rule <a href="https://wiki.example/rules?id=1&amp;x=2" style="color:#ea580c">100831 (level 10)</a> <a href='https://wiki.example/meaning'>(what this rule means)</a></p>"#;
        let links = html_links(html);
        assert_eq!(
            links[0],
            (
                "100831 (level 10)".to_owned(),
                "https://wiki.example/rules?id=1&x=2".to_owned()
            )
        );
        assert_eq!(
            link_for("(level 10)", &links).as_deref(),
            Some("https://wiki.example/rules?id=1&x=2")
        );
        assert_eq!(
            link_for("https://a.example/x)", &[]).as_deref(),
            Some("https://a.example/x")
        );
        let md = markdown_links("see [Open event](https://soc.example/e/1) now");
        assert_eq!(
            link_for("Open event", &md).as_deref(),
            Some("https://soc.example/e/1")
        );
        assert_eq!(link_for("unrelated", &md), None);
    }

    #[test]
    fn webhook_card_accent_becomes_a_stripe() {
        let resolved = r#"<div style="border-left:4px solid #2EB886;padding:8px"><div style="background:linear-gradient(90deg, #2EB88622, #ffffff)">KeepalivedMasterChanged · resolved</div><p>Severity critical</p></div>"#;
        let lines = render_rich_html(resolved, 60);
        assert!(
            lines.iter().all(|l| l.spans[0].content == "▎ "
                && l.spans[0].style.fg == Some(Color::Rgb(0x2e, 0xb8, 0x86))),
            "{lines:?}"
        );
        let firing =
            r#"<div style="background:linear-gradient(90deg,#e01e5a22,#fff)">Disk FIRING</div>"#;
        assert_eq!(
            render_rich_html(firing, 60)[0].spans[0].style.fg,
            Some(Color::Rgb(0xe0, 0x1e, 0x5a))
        );
        // No accent, no stripe.
        assert!(
            render_rich_html("<p>plain</p>", 60)
                .iter()
                .all(|l| l.spans[0].content != "▎ ")
        );
    }

    use super::*;

    fn text(lines: &[Line]) -> Vec<String> {
        lines
            .iter()
            .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect()
    }

    fn has_mod(lines: &[Line], word: &str, m: Modifier) -> bool {
        lines
            .iter()
            .flat_map(|l| &l.spans)
            .any(|s| s.content.contains(word) && s.style.add_modifier.contains(m))
    }

    #[test]
    fn inline_styles() {
        let l = render("a **bold** and *it* and ~~gone~~ `code`", 80, "@you");
        assert_eq!(text(&l), vec!["a bold and it and gone code"]);
        assert!(has_mod(&l, "bold", Modifier::BOLD));
        assert!(has_mod(&l, "it", Modifier::ITALIC));
        assert!(has_mod(&l, "gone", Modifier::CROSSED_OUT));
    }

    #[test]
    fn newlines_are_breaks_and_mentions_highlight() {
        let l = render("hi @you,\nsecond line", 80, "@you");
        assert_eq!(text(&l), vec!["hi @you,", "second line"]);
        assert!(has_mod(&l, "@you", Modifier::REVERSED));
    }

    #[test]
    fn wraps_with_hanging_indent_in_lists() {
        let l = render("- one two three four five\n- six", 14, "");
        assert_eq!(
            text(&l),
            vec!["• one two", "  three four", "  five", "• six"]
        );
        let n = render("1. first\n2. second", 20, "");
        assert_eq!(text(&n), vec!["1. first", "2. second"]);
    }

    #[test]
    fn code_block_is_highlighted_and_not_wrapped() {
        let l = render("```rust\nfn main() { let x = 1; }\n```", 14, "");
        let t = text(&l);
        assert_eq!(t[0], "▎ rust");
        assert!(
            t[1].starts_with("▎ fn main()") && t[1].ends_with('…'),
            "{t:?}"
        );
        assert!(
            l[1].spans
                .iter()
                .any(|s| s.content == "fn" && s.style.fg == Some(Color::Magenta))
        );
    }

    #[test]
    fn links_show_hidden_targets() {
        assert_eq!(
            text(&render("[docs](https://evil.example)", 80, "")),
            vec!["docs (https://evil.example)"]
        );
        assert_eq!(
            text(&render("<https://ok.example>", 80, "")),
            vec!["https://ok.example"]
        );
    }

    #[test]
    fn quotes_tables_tasks() {
        assert_eq!(
            text(&render("> quoted text", 80, "")),
            vec!["│ quoted text"]
        );
        let t = text(&render("| a | bb |\n|---|---|\n| 1 | 2 |", 80, ""));
        assert_eq!(t, vec!["a │ bb", "──────", "1 │ 2 "]);
        assert_eq!(
            text(&render("- [x] done\n- [ ] todo", 80, "")),
            vec!["• ☑ done", "• ☐ todo"]
        );
    }

    #[test]
    fn clean_handles_emoji_and_escapes() {
        assert_eq!(clean("ok :tada: :nope: 10:30"), "ok 🎉 :nope: 10:30");
        assert_eq!(clean("👩\u{200D}💻 dev"), "👩 dev");
        assert_eq!(clean("👍\u{1F3FD} ❤\u{FE0F}"), "👍 ❤");
        assert_eq!(clean("a\x1b[2Jb\x07"), "a[2Jb");
    }

    #[test]
    fn email_collapses_quotes() {
        let l = render_email("Thanks!\n\n> old\n> older\n-- \nJan", 40);
        assert_eq!(
            text(&l),
            vec!["Thanks!", "", "[… quoted 2 lines]", "--", "Jan"]
        );
    }
}
