//! The conversation, drawn as bubbles.
//!
//! Other people's messages sit on the left under their avatar; yours sit
//! on the right. Consecutive messages from one person share a bubble. The
//! bubbles, rich text, avatars and skeletons are cornichon's; what is here
//! is what a Teams message carries — replies, reactions, mentions, files,
//! edits, importance, events — and how a conversation is grouped.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use jiff::{Timestamp, ZonedDateTime, civil::Date, tz::TimeZone};
use cornichon::adapters::ratatui::bubble::{Bubble, BubbleRow, Side};
use cornichon::adapters::ratatui::paint;
use cornichon::adapters::ratatui::rich::styled_rows;
use cornichon::domain::color::mix;
use cornichon::domain::motion::ease_out_cubic;
use cornichon::domain::rich::{self, RichLine};
use cornichon::domain::text::truncate;
use cornichon::{ColorDepth, Density, Motion, Palette};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use crate::api::chats::ChatMessage;
use crate::cache::{History, Older};
use crate::images;
use crate::tui::fx;

/// Columns to the left of other people's bubbles: the avatar's.
const GUTTER: usize = 6;

/// Messages from one person this close together share a bubble.
const GROUP_MINUTES: i64 = 5;

/// The widest a picture is drawn, in cells.
const MAX_PICTURE_COLS: usize = 44;

/// The tallest a picture is drawn, in rows.
const MAX_PICTURE_ROWS: usize = 12;

/// The character that draws the upper half of a cell.
const HALF_BLOCK: &str = "▀";

/// How wide a picture of a person is drawn, in cells.
const AVATAR_COLS: usize = 4;

/// What the pane needs to draw a conversation.
pub struct View<'a> {
    pub history: Option<&'a History>,
    pub me: Option<&'a str>,
    pub theme: &'a Palette,
    pub width: usize,
    pub height: usize,
    pub density: Density,
    pub motion: Motion,
    pub loading: bool,
    pub loading_older: bool,
    /// Messages after this are new since you last looked.
    pub divider: Option<Timestamp>,
    /// Your messages still on their way, oldest first, with how long
    /// each has been waiting.
    pub outbox: Vec<(&'a str, f32)>,
    /// How brightly each just-arrived message glows.
    pub glow: &'a HashMap<String, f32>,
    pub t: f32,
    /// Draw the history as a channel's threads: each post with its
    /// replies beneath it.
    pub threads: bool,
    /// The thread picked in a channel, by its root post.
    pub selected_thread: Option<&'a str>,
    /// The message the cursor is on, which is the one the keys act on.
    pub focused: Option<&'a str>,
    /// The pictures already fetched.
    pub images: &'a images::Cache,
    /// The pictures of the people in the chat, when they have arrived.
    pub avatars: &'a images::Cache,
    /// How much colour the terminal can show.
    pub depth: ColorDepth,
    /// How pictures are drawn.
    pub picture_mode: images::Pictures,
    /// The pictures that could not be fetched.
    pub failed: &'a HashSet<String>,
}

/// The pane's rows and the links on them.
#[derive(Default)]
pub struct Rendered {
    pub lines: Vec<Line<'static>>,
    /// Each link and the row it is on.
    pub links: Vec<(usize, String)>,
    /// In a channel, the row each thread starts on, by its root post.
    pub threads: Vec<(usize, String)>,
    /// Each message and the row it starts on.
    pub messages: Vec<(usize, String)>,
}

impl Rendered {
    fn push(&mut self, spans: Vec<Span<'static>>) {
        self.lines.push(Line::from(spans));
    }

    fn blank(&mut self) {
        self.lines.push(Line::default());
    }
}

/// One row of a bubble's content, with the links on it.
struct Row {
    row: BubbleRow,
    links: Vec<String>,
}

impl Row {
    fn plain(text: String, style: Style, bg: Color) -> Self {
        Self {
            row: BubbleRow::new(vec![Span::styled(text, style.bg(bg))], bg),
            links: Vec::new(),
        }
    }

    /// A row that is also a link, so that a click on it opens
    /// something.
    fn link(text: String, style: Style, bg: Color, href: String) -> Self {
        Self {
            row: BubbleRow::new(vec![Span::styled(text, style.bg(bg))], bg),
            links: vec![href],
        }
    }
}

/// A quoted reply, as the rows above a message's text.
fn quote_rows(message: &ChatMessage, theme: &Palette, width: usize, bg: Color) -> Vec<Row> {
    let Some(quote) = message.quoted_reply() else {
        return Vec::new();
    };
    let bar = Style::default().fg(theme.person(&quote.author)).bg(bg);
    let who = Style::default()
        .fg(theme.muted)
        .bg(bg)
        .add_modifier(Modifier::BOLD);
    let quoted = Style::default()
        .fg(theme.faint)
        .bg(bg)
        .add_modifier(Modifier::ITALIC);
    let mut rows = vec![Row {
        row: BubbleRow::new(
            vec![
                Span::styled("▎ ", bar),
                Span::styled(format!("↩ {}", quote.author), who),
            ],
            bg,
        ),
        links: Vec::new(),
    }];
    let wrapped = rich::wrap(&RichLine::plain(quote.preview), width.saturating_sub(2).max(4));
    let shown = wrapped.len().min(2);
    for (i, segs) in wrapped.into_iter().take(2).enumerate() {
        let mut text: String = segs.iter().map(|s| s.text.as_str()).collect();
        if i + 1 == shown && shown == 2 {
            text.push('…');
        }
        rows.push(Row {
            row: BubbleRow::new(vec![Span::styled("▎ ", bar), Span::styled(text, quoted)], bg),
            links: Vec::new(),
        });
    }
    rows
}

/// Reactions as a row of chips.
fn reaction_row(message: &ChatMessage, theme: &Palette, me: Option<&str>, bg: Color) -> Option<Row> {
    let reactions = message.reaction_summary(me);
    if reactions.is_empty() {
        return None;
    }
    let mut spans = Vec::new();
    for (i, (emoji, count, mine)) in reactions.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" ", Style::default().bg(bg)));
        }
        let chip_bg = if *mine {
            mix(bg, theme.accent, 0.35)
        } else {
            mix(bg, theme.text, 0.10)
        };
        spans.push(Span::styled(
            format!(" {emoji} {count} "),
            Style::default()
                .fg(if *mine { theme.text } else { theme.muted })
                .bg(chip_bg)
                .add_modifier(Modifier::BOLD),
        ));
    }
    Some(Row {
        row: BubbleRow::new(spans, bg),
        links: Vec::new(),
    })
}

/// The body of one message as rows, wrapped to `width`.
fn message_rows(message: &ChatMessage, view: &View<'_>, width: usize, bg: Color) -> Vec<Row> {
    let theme = view.theme;
    let muted_italic = Style::default()
        .fg(theme.faint)
        .add_modifier(Modifier::ITALIC);

    if message.deleted_at.is_some() {
        return vec![Row::plain("⊘ this message was deleted".into(), muted_italic, bg)];
    }

    let mut rows = quote_rows(message, theme, width, bg);
    if let Some(subject) = message.subject.as_deref().filter(|s| !s.trim().is_empty()) {
        rows.push(Row::plain(
            truncate(subject, width),
            Style::default().fg(theme.text).add_modifier(Modifier::BOLD),
            bg,
        ));
    }

    let content = message
        .body
        .as_ref()
        .and_then(|b| b.content.as_deref())
        .unwrap_or_default();
    let is_html = message
        .body
        .as_ref()
        .and_then(|b| b.content_type.as_deref())
        .is_some_and(|t| t.eq_ignore_ascii_case("html"));
    let pictures = message.images();
    for line in rich::parse(content, is_html) {
        // The parser leaves a placeholder where a picture was; the
        // picture itself is drawn below.
        let line = if pictures.is_empty() {
            line
        } else {
            without_picture_placeholders(line)
        };
        for styled in styled_rows(&line, width, theme, theme.text, bg) {
            rows.push(Row {
                row: BubbleRow {
                    spans: styled.spans,
                    width: styled.width,
                    bg,
                },
                links: styled.links,
            });
        }
    }

    for attachment in &message.attachments {
        if attachment.content_type.as_deref() == Some("messageReference") {
            continue;
        }
        let name = attachment
            .name
            .clone()
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "attachment".to_string());
        let text = truncate(&format!("📎 {name}"), width);
        let style = Style::default()
            .fg(theme.link)
            .add_modifier(Modifier::UNDERLINED);
        // A file lives in OneDrive or SharePoint, and the attachment
        // says where. The link opens it in a browser, where the
        // person's own session is what signs them in.
        rows.push(match attachment.content_url.as_deref() {
            Some(url) if !url.is_empty() => Row::link(text, style, bg, url.to_string()),
            _ => Row::plain(text, style, bg),
        });
    }

    for url in &pictures {
        rows.extend(picture_rows(url, view, width, bg));
    }

    if rows.is_empty() {
        rows.push(Row::plain("(empty message)".into(), muted_italic, bg));
    }

    rows.extend(reaction_row(message, theme, view.me, bg));

    if message.is_edited()
        && let Some(last) = rows.last_mut()
        && last.row.width + 2 <= width
    {
        last.row
            .spans
            .push(Span::styled(" ✎", Style::default().fg(theme.faint).bg(bg)));
        last.row.width += 2;
    }
    rows
}

/// The picture a message carries.
///
/// The picture is drawn as a grid of half blocks, where a cell holds
/// two pixels: the upper one in the foreground and the lower one in
/// the background. Under it is a link to the picture itself, for the
/// times the blocks are not enough.
fn picture_rows(url: &str, view: &View<'_>, width: usize, bg: Color) -> Vec<Row> {
    let Some(picture) = view.images.picture(url) else {
        return waiting(view, bg, url);
    };
    let mut rows = Vec::new();
    if view.picture_mode != images::Pictures::Link {
        rows.extend(block_rows(&picture.thumb, view, width, bg));
    }
    if view.picture_mode != images::Pictures::Blocks
        && let Some(link) = picture.link.as_ref()
    {
        rows.push(Row {
            row: BubbleRow::new(
                vec![Span::styled(
                    "[image]".to_string(),
                    Style::default()
                        .fg(view.theme.link)
                        .add_modifier(Modifier::UNDERLINED),
                )],
                bg,
            ),
            links: vec![link.clone()],
        });
    }
    rows
}

/// The picture, as a grid of half blocks.
fn block_rows(thumb: &images::Thumb, view: &View<'_>, width: usize, bg: Color) -> Vec<Row> {
    let cols = width.min(MAX_PICTURE_COLS);
    let rows = images::rows_for(thumb, cols).min(MAX_PICTURE_ROWS);
    images::cells(thumb, cols, rows)
        .into_iter()
        .map(|line| {
            let spans = line
                .into_iter()
                .map(|(top, bottom)| {
                    Span::styled(
                        HALF_BLOCK,
                        Style::default()
                            .fg(pixel_color(top, view.depth, bg))
                            .bg(pixel_color(bottom, view.depth, bg)),
                    )
                })
                .collect();
            Row {
                row: BubbleRow::new(spans, bg),
                links: Vec::new(),
            }
        })
        .collect()
}

/// The line that stands in for a picture that is not here yet.
///
/// A quiet line, so the message does not jump when the picture arrives.
fn waiting(view: &View<'_>, bg: Color, url: &str) -> Vec<Row> {
    let text = if view.failed.contains(url) {
        "▒ the picture could not be fetched"
    } else {
        "▒ fetching the picture…"
    };
    vec![Row::plain(
        text.to_string(),
        Style::default().fg(view.theme.faint),
        bg,
    )]
}

/// The rich parser's stand-in for a picture, which the picture itself
/// replaces.
fn without_picture_placeholders(line: RichLine) -> RichLine {
    RichLine {
        kind: line.kind,
        segs: line
            .segs
            .into_iter()
            .filter(|seg| !is_placeholder(&seg.text))
            .collect(),
    }
}

/// Whether the text is the placeholder the parser leaves for a picture.
fn is_placeholder(text: &str) -> bool {
    let text = text.trim();
    text == "[image]" || text.starts_with("[image:")
}

/// The colour of one pixel, at the depth the terminal can show.
///
/// The picture is drawn over the bubble, so a transparent pixel shows
/// the bubble's own colour.
fn pixel_color(pixel: [u8; 4], depth: ColorDepth, bg: Color) -> Color {
    let [r, g, b, a] = pixel;
    let (r, g, b) = match bg {
        Color::Rgb(under_r, under_g, under_b) if a < 255 => (
            blend(r, a, under_r),
            blend(g, a, under_g),
            blend(b, a, under_b),
        ),
        _ => (r, g, b),
    };
    if depth == ColorDepth::TrueColor {
        return Color::Rgb(r, g, b);
    }
    // The 256-colour cube.
    let level = |value: u8| u16::from(value) * 5 / 255;
    let index = 16 + 36 * level(r) + 6 * level(g) + level(b);
    Color::Indexed(u8::try_from(index).unwrap_or(0))
}

/// One colour over another, by how opaque the first is.
fn blend(over: u8, alpha: u8, under: u8) -> u8 {
    let alpha = u16::from(alpha);
    let value = (u16::from(over) * alpha + u16::from(under) * (255 - alpha)) / 255;
    u8::try_from(value).unwrap_or(0)
}

/// A full-width rule naming the day, centred.
fn day_rule(day: Date, view: &View<'_>) -> Vec<Span<'static>> {
    let today = ZonedDateTime::now().date();
    let yesterday = today.checked_sub(jiff::Span::new().days(1)).ok();
    let label = if day == today {
        "Today".to_string()
    } else if yesterday == Some(day) {
        "Yesterday".to_string()
    } else {
        jiff::fmt::strtime::format("%A, %-d %B %Y", day).unwrap_or_else(|_| day.to_string())
    };
    let theme = view.theme;
    let width = view.width;
    let label = truncate(&format!(" ◆ {label} ◆ "), width);
    let label_width = label.width();
    let left = width.saturating_sub(label_width) / 2;
    let right = width.saturating_sub(label_width + left);
    let rule = |from: usize, count: usize| -> Vec<Span<'static>> {
        (from..from + count)
            .map(|i| {
                #[allow(clippy::cast_precision_loss)]
                let x = i as f32 / width.max(1) as f32;
                Span::styled("─", Style::default().fg(mix(theme.panel, theme.gradient_at(x), 0.55)))
            })
            .collect()
    };
    let mut spans = rule(0, left);
    spans.push(Span::styled(
        label,
        Style::default()
            .fg(theme.accent2)
            .add_modifier(Modifier::BOLD),
    ));
    spans.extend(rule(left + label_width, right));
    spans
}

/// Text centred across the pane in a pill.
fn centered_pill(text: &str, view: &View<'_>, fg: Color, bg: Color) -> Vec<Span<'static>> {
    let pill = truncate(&format!(" {text} "), view.width.saturating_sub(2));
    let left = view.width.saturating_sub(pill.width() + 2) / 2;
    let edge = Style::default().fg(bg);
    vec![
        Span::raw(" ".repeat(left)),
        Span::styled("▐", edge),
        Span::styled(pill, Style::default().fg(fg).bg(bg)),
        Span::styled("▌", edge),
    ]
}

fn header_badges(group: &[&ChatMessage], view: &View<'_>) -> Vec<Span<'static>> {
    let theme = view.theme;
    let mut spans = Vec::new();
    if group.iter().any(|m| m.importance.as_deref() == Some("urgent")) {
        spans.push(Span::raw(" "));
        spans.push(Span::styled(
            " ‼ URGENT ",
            Style::default()
                .fg(theme.bg)
                .bg(theme.danger)
                .add_modifier(Modifier::BOLD),
        ));
    } else if group.iter().any(|m| m.is_important()) {
        spans.push(Span::raw(" "));
        spans.push(Span::styled(
            " ! important ",
            Style::default()
                .fg(theme.danger)
                .add_modifier(Modifier::BOLD),
        ));
    }
    if let Some(me) = view.me
        && group.iter().any(|m| m.mentions_user(me))
    {
        spans.push(Span::raw(" "));
        spans.push(Span::styled(
            " @you ",
            Style::default()
                .fg(theme.bg)
                .bg(theme.mention)
                .add_modifier(Modifier::BOLD),
        ));
    }
    spans
}

fn spans_width(spans: &[Span<'_>]) -> usize {
    spans.iter().map(|s| s.content.width()).sum()
}

/// The avatar of a person: their picture when it has arrived, and the
/// initials of their name when it has not.
///
/// The picture is drawn as a row of half blocks: each cell holds the
/// two pixels it covers, the upper one in the foreground and the lower
/// one in the background. It is a small picture, but it is theirs.
fn avatar_spans(view: &View<'_>, message: &ChatMessage, color: Color) -> Vec<Span<'static>> {
    if let Some(url) = message.author_photo()
        && let Some(thumb) = view.avatars.get(&url)
    {
        return images::cells(thumb, AVATAR_COLS, 1)
            .into_iter()
            .flatten()
            .map(|(top, bottom)| {
                Span::styled(
                    HALF_BLOCK,
                    Style::default()
                        .fg(pixel_color(top, view.depth, Color::Reset))
                        .bg(pixel_color(bottom, view.depth, Color::Reset)),
                )
            })
            .collect();
    }
    paint::avatar(&message.author(), color, Color::Reset)
}

/// The header over a bubble: avatar, name and time on the left for other
/// people; time and "you" on the right for you. `indent` moves it in with
/// the bubble under it, as for a reply in a thread, which also keeps
/// yours on the left.
fn group_header(
    first: &ChatMessage,
    group: &[&ChatMessage],
    view: &View<'_>,
    (mine, indent): (bool, usize),
    color: Color,
) -> Vec<Span<'static>> {
    let theme = view.theme;
    let when = first
        .created_at
        .map_or_else(String::new, |t| fx::local_time(t, "%H:%M"));
    let badges = header_badges(group, view);
    let name_style = Style::default().fg(color).add_modifier(Modifier::BOLD);
    let time_style = Style::default().fg(theme.faint);
    if mine && indent == 0 {
        let mut spans = badges;
        spans.push(Span::styled(format!("  {when}  "), time_style));
        spans.push(Span::styled("you", name_style));
        spans.push(Span::raw(" "));
        if spans_width(&spans) > view.width {
            spans = vec![Span::styled(truncate(&format!("{when} you "), view.width), name_style)];
        }
        let pad = view.width.saturating_sub(spans_width(&spans));
        spans.insert(0, Span::raw(" ".repeat(pad)));
        spans
    } else {
        let author = first.author();
        let name = if mine { "you".to_string() } else { author };
        let when = format!("  {when}");
        let room = view.width.saturating_sub(GUTTER + indent + when.width());
        let mut spans = vec![Span::raw(" ".repeat(1 + indent))];
        spans.extend(avatar_spans(view, first, color));
        spans.push(Span::raw(" "));
        spans.push(Span::styled(truncate(&name, room), name_style));
        spans.push(Span::styled(when, time_style));
        if spans_width(&spans) + spans_width(&badges) <= view.width {
            spans.extend(badges);
        }
        if spans_width(&spans) > view.width {
            spans = vec![Span::styled(truncate(&first.author(), view.width), name_style)];
        }
        spans
    }
}

/// Draw one bubble's worth of messages from one person.
fn draw_group(out: &mut Rendered, group: &[&ChatMessage], view: &View<'_>, indent: usize) {
    let Some(first) = group.first() else {
        return;
    };
    let theme = view.theme;
    let mine = view.me.is_some() && first.author_id() == view.me;
    let key = first
        .author_id()
        .map_or_else(|| first.author(), str::to_string);
    let color = if mine { theme.own } else { theme.person(&key) };
    let fill = theme.tint(color, if mine { 0.22 } else { 0.13 });
    // Replies stay under their post on the left, yours included; colour
    // still tells them apart.
    let (side, inset) = if mine && indent == 0 {
        (Side::Right, 0)
    } else {
        (Side::Left, GUTTER + indent)
    };
    let width = Bubble::content_width(view.width, inset);

    let mut rows: Vec<Row> = Vec::new();
    // Where each message's own rows begin, and how many they are.
    let mut spans: Vec<(usize, usize)> = Vec::with_capacity(group.len());
    for message in group {
        let start = rows.len();
        let mut bg = fill;
        if view.me.is_some_and(|me| message.mentions_user(me)) {
            bg = mix(bg, theme.mention, 0.12);
        }
        let glow = view.glow.get(&message.id).copied().unwrap_or(0.0);
        if glow > 0.0 {
            bg = mix(bg, theme.accent, 0.45 * ease_out_cubic(glow));
        }
        // The message under the cursor is brighter, so it is plain
        // which one the keys will act on.
        if view.focused == Some(message.id.as_str()) {
            bg = mix(bg, theme.accent, 0.25);
        }
        rows.extend(message_rows(message, view, width, bg));
        spans.push((start, rows.len() - start));
    }
    let focused = group
        .iter()
        .zip(spans.iter())
        .find(|(message, _)| view.focused == Some(message.id.as_str()))
        .map(|(_, span)| *span);

    let header = out.lines.len();
    out.push(group_header(first, group, view, (mine, indent), color));
    let cozy = view.density == Density::Cozy;
    let first_row = out.lines.len() + usize::from(cozy);
    for (i, row) in rows.iter().enumerate() {
        for link in &row.links {
            out.links.push((first_row + i, link.clone()));
        }
    }
    // Each message keeps the row it starts on, so that the cursor can
    // walk over them.
    for (message, (start, _)) in group.iter().zip(spans.iter()) {
        out.messages.push((first_row + start, message.id.clone()));
    }
    out.lines.extend(
        Bubble::new(side, view.width, fill)
            .inset(inset)
            .density(view.density)
            .rows(rows.into_iter().map(|r| r.row))
            .lines(),
    );
    // The bar in the gutter marks the message under the cursor.
    if let Some((start, len)) = focused {
        for row in first_row + start..first_row + start + len {
            if let Some(line) = out.lines.get_mut(row) {
                mark(line, theme);
            }
        }
        // The header belongs to the first message of the group.
        if start == 0
            && let Some(line) = out.lines.get_mut(header)
        {
            mark(line, theme);
        }
    }
}

/// Put a bar in the first cell of a row, in the gutter.
///
/// The row starts with the space the bubble sits in, so the bar is
/// drawn over the first of them; a row with no gutter is left alone.
fn mark(line: &mut Line<'static>, theme: &Palette) {
    let Some(first) = line.spans.first_mut() else {
        return;
    };
    let mut text = first.content.to_string();
    if !text.starts_with(' ') {
        return;
    }
    text.replace_range(0..1, "▌");
    first.content = Cow::Owned(text);
    first.style = first.style.fg(theme.accent);
}

/// A message of yours that has not been confirmed yet.
fn draw_pending(out: &mut Rendered, text: &str, waited: f32, view: &View<'_>) {
    let theme = view.theme;
    let fill = mix(theme.tint(theme.own, 0.22), theme.panel, 0.45);
    let width = Bubble::content_width(view.width, 0);
    let rows = text.split('\n').flat_map(|part| {
        rich::wrap(&RichLine::plain(part), width)
            .into_iter()
            .map(|segs| {
                let row: String = segs.iter().map(|s| s.text.as_str()).collect();
                BubbleRow::text(row, theme.muted, fill)
            })
            .collect::<Vec<_>>()
    });
    out.lines.extend(
        Bubble::new(Side::Right, view.width, fill)
            .density(view.density)
            .rows(rows)
            .lines(),
    );
    let status = if view.motion.transitions() {
        format!("{} sending", paint::spinner(view.t + waited))
    } else {
        "… sending".to_string()
    };
    let pad = view.width.saturating_sub(status.width() + 1);
    out.push(vec![
        Span::raw(" ".repeat(pad)),
        Span::styled(status, Style::default().fg(theme.faint).add_modifier(Modifier::ITALIC)),
    ]);
}

/// Placeholder bubbles with a shimmer, while a chat loads for the first
/// time.
fn skeleton(out: &mut Rendered, view: &View<'_>) {
    let theme = view.theme;
    let w = view.width;
    let t = if view.motion.transitions() { view.t } else { 0.0 };
    let shapes: [(bool, usize, usize); 6] = [
        (false, 3, 2),
        (true, 2, 1),
        (false, 2, 3),
        (false, 5, 1),
        (true, 4, 2),
        (false, 3, 2),
    ];
    for (mine, header, lines) in shapes.iter().cycle().take(view.height / 4 + 1) {
        let bubble = (w * (header + 3) / 10).clamp(8, w.saturating_sub(GUTTER + 2).max(8));
        if *mine {
            let x = w.saturating_sub(bubble + 1);
            out.push(paint::skeleton_bar(w.saturating_sub(10), 8, w, theme, t));
            for _ in 0..*lines {
                out.push(paint::skeleton_bar(x, bubble, w, theme, t));
            }
        } else {
            out.push(paint::skeleton_bar(1, 4 + header * 3, w, theme, t));
            for _ in 0..*lines {
                out.push(paint::skeleton_bar(GUTTER, bubble, w, theme, t));
            }
        }
        out.blank();
    }
}

/// The pane for a chat with nothing in it yet.
fn empty(out: &mut Rendered, view: &View<'_>) {
    for _ in 0..view.height.saturating_sub(3) / 2 {
        out.blank();
    }
    let text = truncate("✦ no messages yet — say hello ✦", view.width);
    let pad = view.width.saturating_sub(text.width()) / 2;
    let mut spans = vec![Span::raw(" ".repeat(pad))];
    spans.extend(paint::gradient_text(
        &text,
        view.theme,
        view.t * 0.1,
        view.motion.ambient().then_some(view.t),
        Modifier::BOLD,
    ));
    out.push(spans);
}

/// What is above the oldest message held.
fn top_line(out: &mut Rendered, history: &History, view: &View<'_>) {
    let top = if view.loading_older {
        format!("{} loading older messages", paint::spinner(view.t))
    } else if history.older == Older::Done {
        "✦ the beginning of this conversation ✦".to_string()
    } else {
        "↑ scroll up for older messages".to_string()
    };
    let top = truncate(&top, view.width);
    let pad = view.width.saturating_sub(top.width()) / 2;
    if history.older == Older::Done && !view.loading_older {
        let mut spans = vec![Span::raw(" ".repeat(pad))];
        spans.extend(paint::gradient_text(&top, view.theme, 0.0, None, Modifier::ITALIC));
        out.push(spans);
    } else {
        out.push(vec![
            Span::raw(" ".repeat(pad)),
            Span::styled(top, Style::default().fg(view.theme.muted).add_modifier(Modifier::ITALIC)),
        ]);
    }
}

/// The rule above the first unread message.
fn new_rule(view: &View<'_>) -> Vec<Span<'static>> {
    let theme = view.theme;
    let label = " NEW ";
    let line_width = view.width.saturating_sub(label.width() + 1);
    vec![
        Span::styled("─".repeat(line_width), Style::default().fg(theme.danger)),
        Span::styled(
            label,
            Style::default()
                .fg(theme.bg)
                .bg(theme.danger)
                .add_modifier(Modifier::BOLD),
        ),
    ]
}

/// The run of messages from `start` that share one bubble: the same
/// author, close together, on one day, and not across the unread rule.
fn gather<'m>(messages: &'m [ChatMessage], start: usize, view: &View<'_>, divider_drawn: bool) -> Vec<&'m ChatMessage> {
    let Some(first) = messages.get(start) else {
        return Vec::new();
    };
    let key = first.author_id();
    let mut group = vec![first];
    let mut last_at = first.created_at;
    for next in messages.iter().skip(start + 1) {
        let same_author = !next.is_event() && next.author_id() == key && next.author() == first.author();
        let close = matches!(
            (last_at, next.created_at),
            (Some(a), Some(b)) if (b - a).as_secs() / 60 < GROUP_MINUTES
                && a.to_zoned_datetime(TimeZone::system()).date()
                    == b.to_zoned_datetime(TimeZone::system()).date()
        );
        let crosses_divider = view.divider.is_some_and(|from| {
            !divider_drawn
                && next.created_at.is_some_and(|c| c > from)
                && next.author_id() != view.me
        });
        if !same_author || !close || crosses_divider {
            break;
        }
        group.push(next);
        last_at = next.created_at;
    }
    group
}

/// How far replies sit in from their post.
const REPLY_INDENT: usize = 4;

/// How many of a thread's latest replies show while it is not picked.
const REPLIES_SHOWN: usize = 2;

/// A channel: each post on its own, its replies indented beneath it. The
/// picked thread shows every reply; the others show their latest few.
fn draw_threads(out: &mut Rendered, history: &History, view: &View<'_>) {
    let theme = view.theme;
    let mut last_day: Option<Date> = None;
    for root in &history.messages {
        if let Some(day) = root.created_at.map(|t| t.to_zoned_datetime(TimeZone::system()).date())
            && last_day != Some(day)
        {
            out.blank();
            out.push(day_rule(day, view));
            last_day = Some(day);
        }
        if root.is_event() {
            let text = root.event_text().unwrap_or_else(|| root.text());
            if !text.trim().is_empty() {
                out.blank();
                out.push(centered_pill(&text, view, theme.muted, theme.raised));
            }
            continue;
        }

        out.blank();
        out.threads.push((out.lines.len(), root.id.clone()));
        let picked = view.selected_thread == Some(root.id.as_str());
        if picked {
            let label = " ▸ replying here · [ ] move · Esc new post ";
            let rule = view.width.saturating_sub(label.width());
            out.push(vec![
                Span::styled(label, Style::default().fg(theme.bg).bg(theme.accent).add_modifier(Modifier::BOLD)),
                Span::styled("─".repeat(rule), Style::default().fg(theme.accent)),
            ]);
        }
        draw_group(out, &[root], view, 0);

        let count = root.replies.len();
        let shown = if picked { count } else { count.min(REPLIES_SHOWN) };
        if count > shown {
            let more = count - shown;
            let noun = if more == 1 { "reply" } else { "replies" };
            out.push(vec![
                Span::raw(" ".repeat(GUTTER + REPLY_INDENT)),
                Span::styled(
                    format!("↳ {more} earlier {noun}"),
                    Style::default().fg(theme.faint).add_modifier(Modifier::ITALIC),
                ),
            ]);
        }
        for reply in root.replies.iter().skip(count - shown) {
            draw_group(out, &[reply], view, REPLY_INDENT);
        }
    }
}

/// The whole pane, top to bottom.
pub fn render(view: &View<'_>) -> Rendered {
    let mut out = Rendered::default();
    let theme = view.theme;

    let Some(history) = view.history.filter(|h| !h.messages.is_empty()) else {
        if view.loading {
            skeleton(&mut out, view);
        } else {
            empty(&mut out, view);
        }
        for (text, waited) in &view.outbox {
            draw_pending(&mut out, text, *waited, view);
        }
        return out;
    };

    top_line(&mut out, history, view);
    if view.threads {
        draw_threads(&mut out, history, view);
        for (text, waited) in &view.outbox {
            out.blank();
            draw_pending(&mut out, text, *waited, view);
        }
        return out;
    }

    let mut last_day: Option<Date> = None;
    let mut divider_drawn = false;
    let messages = &history.messages;
    let mut i = 0;
    while let Some(message) = messages.get(i) {
        let at = message.created_at.map(|t| t.to_zoned_datetime(TimeZone::system()));

        if let Some(day) = at.map(|t| t.date())
            && last_day != Some(day)
        {
            out.blank();
            out.push(day_rule(day, view));
            last_day = Some(day);
        }

        if !divider_drawn
            && let (Some(from), Some(created)) = (view.divider, message.created_at)
            && created > from
            && message.author_id() != view.me
        {
            divider_drawn = true;
            out.blank();
            out.push(new_rule(view));
        }

        if message.is_event() {
            let text = message.event_text().unwrap_or_else(|| message.text());
            if !text.trim().is_empty() {
                out.blank();
                out.push(centered_pill(&text, view, theme.muted, theme.raised));
            }
            i += 1;
            continue;
        }

        let group = gather(messages, i, view, divider_drawn);
        out.blank();
        draw_group(&mut out, &group, view, 0);
        i += group.len().max(1);
    }

    for (text, waited) in &view.outbox {
        out.blank();
        draw_pending(&mut out, text, *waited, view);
    }
    out
}

#[cfg(test)]
mod tests {
    use std::sync::OnceLock;

    /// The pictures of the people in the chat, for the length of the
    /// test run.
    static AVATARS: OnceLock<images::Cache> = OnceLock::new();

    use jiff::civil;

    use super::*;
    use crate::api::chats::{IdentitySet, MessageBody, Reaction, User};
    use crate::tui::theme::BOOMSLANG;

    fn message(id: &str, author: &str, minute: u32, html: &str) -> ChatMessage {
        ChatMessage {
            id: id.into(),
            created_at: civil::date(2026, 12, 9)
                .at(20, i8::try_from(minute).unwrap_or(0), 0, 0)
                .to_zoned_datetime(TimeZone::UTC)
                .map(|z| z.timestamp())
                .ok(),
            kind: Some("message".into()),
            from: Some(IdentitySet {
                user: Some(User {
                    id: Some(author.into()),
                    display_name: Some(author.into()),
                    principal_name: None,
                }),
            }),
            body: Some(MessageBody {
                content: Some(html.into()),
                content_type: Some("html".into()),
            }),
            ..ChatMessage::default()
        }
    }

    fn view<'a>(history: &'a History, glow: &'a HashMap<String, f32>, width: usize) -> View<'a> {
        static CACHE: OnceLock<images::Cache> = OnceLock::new();
        let cache = CACHE.get_or_init(images::Cache::default);
        view_with(history, glow, cache, AVATARS.get_or_init(images::Cache::default), width)
    }

    fn view_with<'a>(
        history: &'a History,
        glow: &'a HashMap<String, f32>,
        cache: &'a images::Cache,
        avatars: &'a images::Cache,
        width: usize,
    ) -> View<'a> {
        View {
            history: Some(history),
            me: Some("Nick Campbell"),
            theme: &BOOMSLANG,
            width,
            height: 30,
            density: Density::Cozy,
            motion: Motion::Off,
            loading: false,
            loading_older: false,
            divider: None,
            outbox: Vec::new(),
            glow,
            t: 0.0,
            threads: false,
            selected_thread: None,
            focused: None,
            images: cache,
            avatars,
            depth: ColorDepth::TrueColor,
            picture_mode: images::Pictures::Both,
            failed: failed(),
        }
    }

    /// The pictures that could not be fetched.
    fn failed() -> &'static HashSet<String> {
        static FAILED: OnceLock<HashSet<String>> = OnceLock::new();
        FAILED.get_or_init(HashSet::new)
    }

    fn text(rendered: &Rendered) -> Vec<String> {
        rendered.lines.iter().map(ToString::to_string).collect()
    }

    fn history(messages: Vec<ChatMessage>) -> History {
        History {
            messages,
            older: Older::Done,
        }
    }

    fn thread() -> History {
        let mut root = message("root", "Ada", 1, "<p>release notes?</p>");
        root.subject = Some("Release 2.4".into());
        root.replies = (2..6)
            .map(|minute| {
                let mut reply = message(&format!("r{minute}"), "Grace", minute, &format!("<p>reply {minute}</p>"));
                reply.reply_to_id = Some("root".into());
                reply
            })
            .collect();
        history(vec![root])
    }

    #[test]
    fn the_picture_of_a_person_is_drawn_when_it_has_arrived() {
        let h = history(vec![message("1", "Steven Baker", 7, "<p>hello</p>")]);
        let glow = HashMap::new();
        let cache = images::Cache::default();
        let mut avatars = images::Cache::default();
        avatars.put(
            "/users/Steven Baker/photo/$value",
            images::Thumb::solid(4, 2, [10, 20, 30, 255]),
            None,
        );
        let rows = text(&render(&view_with(&h, &glow, &cache, &avatars, 60)));
        assert!(rows.join("\n").contains(HALF_BLOCK), "{rows:#?}");
    }

    #[test]
    fn a_picture_is_drawn_where_the_placeholder_was() {
        let url = "https://graph.microsoft.com/v1.0/chats/c/messages/m/hostedContents/abc";
        let body = format!("<p>look at this</p><p><img src=\"{url}\"></p>");
        let h = history(vec![message("1", "Steven Baker", 7, &body)]);
        let glow = HashMap::new();
        let mut cache = images::Cache::default();
        cache.put(
            url,
            images::Thumb::solid(4, 2, [10, 20, 30, 255]),
            None,
        );
        let rows = text(&render(&view_with(&h, &glow, &cache, AVATARS.get_or_init(images::Cache::default), 60)));
        let drawn = rows.iter().filter(|row| row.contains(HALF_BLOCK)).count();
        assert!(drawn > 0, "{rows:#?}");
        // The placeholder is gone, and what was said is still there.
        assert!(!rows.join("\n").contains("[image]"), "{rows:#?}");
        assert!(rows.join("\n").contains("look at this"), "{rows:#?}");
    }

    #[test]
    fn a_picture_comes_with_a_link_to_it() {
        let url = "https://graph.microsoft.com/v1.0/chats/c/messages/m/hostedContents/abc";
        let body = format!("<p>look at this</p><p><img src=\"{url}\"></p>");
        let h = history(vec![message("1", "Steven Baker", 7, &body)]);
        let glow = HashMap::new();
        let mut cache = images::Cache::default();
        cache.put(
            url,
            images::Thumb::solid(4, 2, [10, 20, 30, 255]),
            Some("file:///tmp/picture.png".to_string()),
        );
        let rendered = render(&view_with(&h, &glow, &cache, AVATARS.get_or_init(images::Cache::default), 60));
        let rows = text(&rendered);
        // The picture is still drawn, and there is a way to see it
        // properly as well.
        assert!(rows.join("\n").contains(HALF_BLOCK), "{rows:#?}");
        assert!(rows.join("\n").contains("[image]"), "{rows:#?}");
        assert!(
            rendered
                .links
                .iter()
                .any(|(_, link)| link == "file:///tmp/picture.png"),
            "{:?}",
            rendered.links
        );
    }

    #[test]
    fn a_file_comes_with_a_link_to_it() {
        let mut m = message("1", "Steven Baker", 7, "<p>the plan</p>");
        m.attachments.push(crate::api::chats::Attachment {
            content_type: Some("reference".into()),
            name: Some("plan.pdf".into()),
            content_url: Some("https://contoso.sharepoint.com/plan.pdf".into()),
            ..Default::default()
        });
        let h = history(vec![m]);
        let glow = HashMap::new();
        let rendered = render(&view(&h, &glow, 60));
        assert_eq!(
            rendered.links.first().map(|(_, href)| href.as_str()),
            Some("https://contoso.sharepoint.com/plan.pdf")
        );
        let rows = text(&rendered);
        assert!(rows.join("\n").contains("plan.pdf"), "{rows:#?}");
    }

    #[test]
    fn a_card_without_a_url_is_not_a_link() {
        let mut m = message("1", "Steven Baker", 7, "<p>hello</p>");
        m.attachments.push(crate::api::chats::Attachment {
            content_type: Some("application/vnd.microsoft.card.adaptive".into()),
            ..Default::default()
        });
        let h = history(vec![m]);
        let glow = HashMap::new();
        let rendered = render(&view(&h, &glow, 60));
        assert!(rendered.links.is_empty(), "{:?}", rendered.links);
    }

    #[test]
    fn a_picture_can_be_a_link() {
        let url = "https://graph.microsoft.com/v1.0/chats/c/messages/m/hostedContents/abc";
        let body = format!("<p>look at this</p><p><img src=\"{url}\"></p>");
        let h = history(vec![message("1", "Steven Baker", 7, &body)]);
        let glow = HashMap::new();
        let mut cache = images::Cache::default();
        cache.put(
            url,
            images::Thumb::solid(4, 2, [10, 20, 30, 255]),
            Some("file:///tmp/picture.png".to_string()),
        );
        let mut v = view_with(&h, &glow, &cache, AVATARS.get_or_init(images::Cache::default), 60);
        v.picture_mode = images::Pictures::Link;
        let rendered = render(&v);
        let rows = text(&rendered);
        // Only the link, no blocks of our own.
        let blocks = rows.join("\n").matches(HALF_BLOCK).count();
        assert!(blocks < 100, "{rows:#?}");
        assert!(rows.join("\n").contains("[image]"), "{rows:#?}");
        assert!(
            rendered
                .links
                .iter()
                .any(|(_, link)| link == "file:///tmp/picture.png"),
            "{:?}",
            rendered.links
        );
    }

    #[test]
    fn a_picture_that_has_not_arrived_says_so() {
        let url = "https://graph.microsoft.com/v1.0/chats/c/messages/m/hostedContents/abc";
        let body = format!("<p><img src=\"{url}\"></p>");
        let h = history(vec![message("1", "Steven Baker", 7, &body)]);
        let glow = HashMap::new();
        let cache = images::Cache::default();
        let rows = text(&render(&view_with(&h, &glow, &cache, AVATARS.get_or_init(images::Cache::default), 60)));
        assert!(rows.join("\n").contains("fetching the picture"), "{rows:#?}");
    }

    #[test]
    fn a_thread_shows_its_latest_replies_until_picked() {
        let held = thread();
        let glow = HashMap::new();
        let mut v = view(&held, &glow, 60);
        v.threads = true;
        let shut = render(&v);
        let lines = text(&shut).join("\n");
        assert!(lines.contains("Release 2.4"), "{lines}");
        assert!(lines.contains("2 earlier replies"), "{lines}");
        assert!(!lines.contains("reply 2"), "{lines}");
        assert!(lines.contains("reply 5"), "{lines}");
        assert_eq!(shut.threads.first().map(|(_, id)| id.as_str()), Some("root"));

        v.selected_thread = Some("root");
        let open = text(&render(&v)).join("\n");
        assert!(open.contains("replying here"), "{open}");
        assert!(open.contains("reply 2"), "{open}");
        assert!(!open.contains("earlier"), "{open}");
    }

    #[test]
    fn a_run_from_one_person_shares_a_bubble() {
        let h = history(vec![
            message("1", "Steven Baker", 7, "<p>first</p>"),
            message("2", "Steven Baker", 8, "<p>second</p>"),
            message("3", "Ben Crowley", 9, "<p>reply</p>"),
        ]);
        let glow = HashMap::new();
        let rows = text(&render(&view(&h, &glow, 60)));
        let headers = rows.iter().filter(|r| r.contains("Steven Baker")).count();
        assert_eq!(headers, 1, "{rows:#?}");
        assert_eq!(rows.iter().filter(|r| r.contains('▗')).count(), 2, "{rows:#?}");
    }

    #[test]
    fn your_messages_sit_on_the_right() {
        let h = history(vec![message("1", "Nick Campbell", 7, "<p>mine</p>")]);
        let glow = HashMap::new();
        let rendered = render(&view(&h, &glow, 40));
        let rows = text(&rendered);
        let body = rows.iter().find(|r| r.contains("mine")).cloned().unwrap_or_default();
        assert!(body.starts_with("    "), "{body:?}");
        assert!(rows.iter().any(|r| r.trim_end().ends_with("you")), "{rows:#?}");
    }

    #[test]
    fn no_row_is_wider_than_the_pane() {
        let long = "word ".repeat(80);
        let h = history(vec![
            message("1", "Steven Baker", 7, &format!("<p>{long}</p>")),
            message("2", "Nick Campbell", 8, &format!("<p>{long}</p>")),
            message("3", "Ben Crowley", 9, "<pre><code>a very long line of code that will need to be wrapped somewhere</code></pre>"),
        ]);
        let glow = HashMap::new();
        for width in [20, 33, 60, 120] {
            let rendered = render(&view(&h, &glow, width));
            for line in &rendered.lines {
                assert!(line.width() <= width, "width {width}: {:?}", line.to_string());
            }
        }
    }

    #[test]
    fn reactions_and_replies_are_shown() {
        let mut m = message("1", "Steven Baker", 7, "<p>sure</p>");
        m.reactions.push(Reaction {
            reaction_type: Some("like".into()),
            user: None,
        });
        m.reactions.push(Reaction {
            reaction_type: Some("like".into()),
            user: None,
        });
        m.attachments.push(crate::api::chats::Attachment {
            content_type: Some("messageReference".into()),
            content: Some(
                r#"{"messagePreview":"can you check the IP?","messageSender":{"user":{"displayName":"Ben Crowley"}}}"#
                    .into(),
            ),
            ..Default::default()
        });
        let h = history(vec![m]);
        let glow = HashMap::new();
        let rows = text(&render(&view(&h, &glow, 60)));
        assert!(rows.iter().any(|r| r.contains("👍 2")), "{rows:#?}");
        assert!(rows.iter().any(|r| r.contains("↩ Ben Crowley")), "{rows:#?}");
        assert!(rows.iter().any(|r| r.contains("can you check the IP?")), "{rows:#?}");
    }

    #[test]
    fn links_are_reported_with_their_rows() {
        let h = history(vec![message(
            "1",
            "Steven Baker",
            7,
            r#"<p>see <a href="https://example.com">the doc</a></p>"#,
        )]);
        let glow = HashMap::new();
        let rendered = render(&view(&h, &glow, 60));
        let (row, href) = rendered.links.first().cloned().unwrap_or_default();
        assert_eq!(href, "https://example.com");
        assert!(rendered.lines.get(row).is_some_and(|l| l.to_string().contains("the doc")));
    }

    #[test]
    fn the_message_under_the_cursor_is_marked() {
        let h = history(vec![
            message("1", "Steven Baker", 7, "<p>first</p>"),
            message("2", "Grace Hopper", 8, "<p>second</p>"),
        ]);
        let glow = HashMap::new();
        let mut view = view(&h, &glow, 60);
        view.focused = Some("2");
        let rows = text(&render(&view));
        let marked = rows.iter().filter(|row| row.starts_with('▌')).count();
        assert!(marked > 0, "{rows:#?}");
    }

    #[test]
    fn a_message_that_is_not_focused_is_not_marked() {
        let h = history(vec![message("1", "Steven Baker", 7, "<p>first</p>")]);
        let glow = HashMap::new();
        let rows = text(&render(&view(&h, &glow, 60)));
        assert!(!rows.iter().any(|row| row.starts_with('▌')), "{rows:#?}");
    }

    #[test]
    fn each_message_reports_the_row_it_starts_on() {
        let h = history(vec![
            message("1", "Steven Baker", 7, "<p>first</p>"),
            message("2", "Grace Hopper", 8, "<p>second</p>"),
        ]);
        let glow = HashMap::new();
        let rendered = render(&view(&h, &glow, 60));
        let ids: Vec<&str> = rendered
            .messages
            .iter()
            .map(|(_, id)| id.as_str())
            .collect();
        assert_eq!(ids, ["1", "2"]);
        let rows: Vec<usize> = rendered.messages.iter().map(|(row, _)| *row).collect();
        assert!(rows.first() < rows.last(), "{rows:?}");
    }

    #[test]
    fn the_new_divider_sits_before_the_first_unread_message() {
        let h = history(vec![
            message("1", "Steven Baker", 7, "<p>old</p>"),
            message("2", "Steven Baker", 8, "<p>new</p>"),
        ]);
        let glow = HashMap::new();
        let mut v = view(&h, &glow, 60);
        v.divider = civil::date(2026, 12, 9)
            .at(20, 7, 30, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .map(|z| z.timestamp())
            .ok();
        let rows = text(&render(&v));
        let divider = rows.iter().position(|r| r.contains("NEW"));
        let old = rows.iter().position(|r| r.contains("old"));
        let new = rows.iter().position(|r| r.contains("new"));
        assert!(old < divider && divider < new, "{rows:#?}");
    }

    #[test]
    fn compact_bubbles_have_no_caps() {
        let h = history(vec![message("1", "Steven Baker", 7, "<p>hi</p>")]);
        let glow = HashMap::new();
        let mut v = view(&h, &glow, 40);
        v.density = Density::Compact;
        let rows = text(&render(&v));
        assert!(!rows.iter().any(|r| r.contains('▗')));
    }

    #[test]
    fn pending_messages_say_they_are_sending() {
        let h = history(vec![message("1", "Steven Baker", 7, "<p>hi</p>")]);
        let glow = HashMap::new();
        let mut v = view(&h, &glow, 40);
        v.outbox = vec![("on my way", 0.0)];
        let rows = text(&render(&v));
        assert!(rows.iter().any(|r| r.contains("on my way")));
        assert!(rows.iter().any(|r| r.contains("sending")));
    }

    #[test]
    fn loading_shows_skeletons_and_empty_says_hello() {
        let glow = HashMap::new();
        let empty = History::default();
        let mut v = View {
            history: None,
            loading: true,
            ..view(&empty, &glow, 40)
        };
        assert!(render(&v).lines.len() > 4);
        v.loading = false;
        let rows = text(&render(&v));
        assert!(rows.iter().any(|r| r.contains("say hello")));
    }
}
