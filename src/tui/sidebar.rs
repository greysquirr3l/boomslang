//! The chat list: a search box and a card per chat.

use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::{Margin, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState};
use unicode_width::UnicodeWidthStr;

use cornichon::Density;
use cornichon::adapters::ratatui::paint;
use cornichon::domain::color::mix;
pub use cornichon::domain::text::truncate;

use crate::api::chats::Chat;
use crate::tui::app::{App, Focus};
use crate::tui::fx;
use crate::tui::ui::pane;

/// The mark on a pinned chat's card.
///
/// An asterisk rather than a pin emoji. The emoji is two cells wide in
/// most terminals and one in some, so the time beside it lands in a
/// different place depending on the terminal, and it was the only
/// colour in a list of grey names and grey times.
const PIN: &str = "*";

/// Pad `spans` with `style` out to `width` cells.
fn fill(mut spans: Vec<Span<'static>>, width: usize, style: Style) -> Line<'static> {
    let used: usize = spans.iter().map(|s| s.content.width()).sum();
    if used < width {
        spans.push(Span::styled(" ".repeat(width - used), style));
    }
    Line::from(spans)
}

/// `text` as spans, with the characters at `hits` (character positions)
/// in `hit_style`.
fn highlighted(text: &str, hits: &[usize], style: Style, hit_style: Style) -> Vec<Span<'static>> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut run = String::new();
    let mut run_hit = false;
    for (i, ch) in text.chars().enumerate() {
        let hit = hits.binary_search(&i).is_ok();
        if hit != run_hit && !run.is_empty() {
            spans.push(Span::styled(
                std::mem::take(&mut run),
                if run_hit { hit_style } else { style },
            ));
        }
        run_hit = hit;
        run.push(ch);
    }
    if !run.is_empty() {
        spans.push(Span::styled(run, if run_hit { hit_style } else { style }));
    }
    spans
}

/// The one line under a chat's name.
fn preview(app: &App, chat: &Chat) -> (String, bool) {
    if let Some(channel) = &chat.channel {
        let kind = match channel.membership_type.as_deref() {
            Some("private") => "private channel",
            Some("shared") => "shared channel",
            _ => "channel",
        };
        // Under its team's heading the team goes without saying; search
        // results gather channels under one heading, so name it there.
        return if app.filter.is_some() {
            (format!("{} · {kind}", channel.team_name), true)
        } else {
            (kind.to_string(), true)
        };
    }
    let Some(last) = &chat.last_message else {
        let kind = match chat.conversation_type.as_deref() {
            Some("group") => format!("group · {} people", chat.members.len()),
            Some("meeting") => "meeting chat".to_string(),
            _ => "direct message".to_string(),
        };
        return (kind, true);
    };
    if last.is_event() {
        return (
            last.event_text()
                .unwrap_or_else(|| "chat event".to_string()),
            true,
        );
    }
    let mut text = last.text().replace('\n', " ");
    if text.trim().is_empty() {
        // Graph's preview leaves out attachments, so an image or a file on
        // its own arrives with no text at all.
        text = "📎 sent an attachment".to_string();
    }
    let mine = app.me.is_some() && last.author_id() == app.me.as_deref();
    let who = if mine {
        "you: ".to_string()
    } else if chat.conversation_type.as_deref() == Some("oneOnOne") {
        String::new()
    } else {
        let author = last.author();
        let first = author
            .split_whitespace()
            .next()
            .unwrap_or(&author)
            .to_string();
        format!("{first}: ")
    };
    (format!("{who}{text}"), false)
}

pub fn draw(frame: &mut Frame, app: &mut App, area: Rect) {
    let theme = app.theme;
    let focused = app.focus == Focus::Chats;
    let t = app.t();
    let matching = app.matching_chats();
    let unread = app.unread_chats();

    let mut block = pane(&theme, " Chats ", focused, t, app.motion);
    let chats = app.chats().iter().filter(|c| !c.is_channel()).count();
    let summary = if unread > 0 {
        format!(" {chats} · {unread} unread ")
    } else {
        format!(" {chats} ")
    };
    block = block.title_bottom(
        Line::from(Span::styled(
            summary,
            Style::default().fg(if unread > 0 {
                theme.accent2
            } else {
                theme.faint
            }),
        ))
        .right_aligned(),
    );
    let inner = block.inner(area);
    frame.render_widget(block, area);
    app.chats_area = area;
    if inner.height < 3 || inner.width < 8 {
        return;
    }
    let width = usize::from(inner.width);

    frame.render_widget(
        Paragraph::new(search_line(app, width, matching.is_empty())),
        Rect::new(inner.x, inner.y, inner.width, 1),
    );

    let list = Rect::new(
        inner.x,
        inner.y + 2,
        inner.width,
        inner.height.saturating_sub(2),
    );
    let card_height: u16 = match app.density {
        Density::Cozy => 2,
        Density::Compact => 1,
    };
    let rows = layout(app, &matching);
    let height_of = |row: &Row| match row {
        Row::Heading(_) => 1,
        Row::Card(_) => card_height,
    };
    app.sidebar_offset = scroll_to_selection(app, &rows, &height_of, list.height);

    let now = Timestamp::now();
    let mut lines: Vec<Line> = Vec::new();
    let mut hits = Vec::new();
    let mut y = list.y;
    for row in rows.iter().skip(app.sidebar_offset) {
        let height = height_of(row);
        if y + height > list.bottom() {
            break;
        }
        match row {
            Row::Heading(name) => {
                lines.push(heading(app, name, width));
                hits.push((y, height, SidebarHit::Section(name.clone())));
            }
            Row::Card(index) => {
                if let Some(chat) = app.chats().get(*index) {
                    lines.extend(card(app, chat, *index == app.selected, width, now));
                    hits.push((y, height, SidebarHit::Chat(*index)));
                }
            }
        }
        y += height;
    }
    app.sidebar_hits = hits;
    frame.render_widget(Paragraph::new(lines), list);

    let total: u16 = rows.iter().map(&height_of).sum();
    if total > list.height {
        let before: u16 = rows.iter().take(app.sidebar_offset).map(&height_of).sum();
        let mut state =
            ScrollbarState::new(usize::from(total - list.height)).position(usize::from(before));
        frame.render_stateful_widget(
            Scrollbar::new(ScrollbarOrientation::VerticalRight)
                .begin_symbol(None)
                .end_symbol(None)
                .track_symbol(Some("│"))
                .thumb_symbol("┃")
                .track_style(Style::default().fg(theme.line))
                .thumb_style(Style::default().fg(theme.accent)),
            area.inner(Margin {
                vertical: 1,
                horizontal: 0,
            }),
            &mut state,
        );
    }
}

/// A line of the chat list: a section heading, or a chat's card.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Row {
    Heading(String),
    Card(usize),
}

/// What a click in the list lands on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidebarHit {
    /// A chat, by its position in the chat list.
    Chat(usize),
    /// A section heading, by the name of the section.
    Section(String),
}

/// The list's rows: the visible chats, with a heading wherever the
/// section changes. A list of chats alone needs no headings.
fn layout(app: &App, visible: &[usize]) -> Vec<Row> {
    let sections: Vec<(String, usize)> = visible
        .iter()
        .filter_map(|&i| app.chats().get(i).map(|c| (app.section(c), i)))
        .collect();
    let headed = sections.iter().any(|(name, _)| name != "Chats");
    let mut rows = Vec::with_capacity(sections.len() * 2);
    let mut current: Option<&str> = None;
    for (name, index) in &sections {
        if headed && current != Some(name.as_str()) {
            rows.push(Row::Heading(name.clone()));
            current = Some(name);
        }
        // A folded section keeps its heading and loses its cards.
        if app.is_collapsed(name) {
            continue;
        }
        rows.push(Row::Card(*index));
    }
    rows
}

/// The first row to show so the selected card is on screen with its
/// heading, without jumping the list about and without empty space at
/// the bottom.
fn scroll_to_selection(
    app: &App,
    rows: &[Row],
    height_of: &dyn Fn(&Row) -> u16,
    height: u16,
) -> usize {
    let lines =
        |from: usize, to: usize| -> u16 { rows.iter().take(to).skip(from).map(height_of).sum() };
    let mut offset = app.sidebar_offset.min(rows.len().saturating_sub(1));
    if let Some(at) = rows.iter().position(|r| *r == Row::Card(app.selected)) {
        let top = if at > 0 && matches!(rows.get(at - 1), Some(Row::Heading(_))) {
            at - 1
        } else {
            at
        };
        offset = offset.min(top);
        while offset < at && lines(offset, at + 1) > height {
            offset += 1;
        }
    }
    while offset > 0 && lines(offset - 1, rows.len()) <= height {
        offset -= 1;
    }
    offset
}

/// A section heading: the name, then a rule.
///
/// The arrow says whether the section is open: click the heading to fold
/// it away or open it again.
fn heading(app: &App, name: &str, width: usize) -> Line<'static> {
    let theme = app.theme;
    let arrow = if app.is_collapsed(name) { "▸" } else { "▾" };
    let name = truncate(&name.to_uppercase(), width.saturating_sub(5));
    let rule = width.saturating_sub(name.width() + 4);
    fill(
        vec![
            Span::styled(" ", Style::default()),
            Span::styled(arrow, Style::default().fg(theme.accent)),
            Span::styled(" ", Style::default()),
            Span::styled(
                name,
                Style::default()
                    .fg(theme.faint)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" ", Style::default()),
            Span::styled("─".repeat(rule), Style::default().fg(theme.line)),
        ],
        width,
        Style::default().bg(theme.panel),
    )
}

/// The search box: the query while searching, a hint otherwise.
fn search_line(app: &App, width: usize, no_match: bool) -> Line<'static> {
    let theme = app.theme;
    let Some(query) = &app.filter else {
        return fill(
            vec![
                Span::styled(" ⌕ ", Style::default().fg(theme.faint)),
                Span::styled(
                    "search",
                    Style::default()
                        .fg(theme.faint)
                        .add_modifier(Modifier::ITALIC),
                ),
                Span::styled("  f", Style::default().fg(theme.line)),
            ],
            width,
            Style::default().bg(theme.panel),
        );
    };
    let raised = Style::default().bg(theme.raised);
    let mut spans = vec![
        Span::styled(" ⌕ ", raised.fg(theme.accent)),
        Span::styled(
            truncate(query, width.saturating_sub(5)),
            raised.fg(theme.text),
        ),
    ];
    if app.filter_editing && (app.t() * 2.0).fract() < 0.6 {
        spans.push(Span::styled("▏", raised.fg(theme.accent)));
    }
    if no_match {
        spans.push(Span::styled("  no match", raised.fg(theme.danger)));
    }
    fill(spans, width, raised)
}

/// A chat's card: one line in compact density, two in cozy.
fn card(
    app: &App,
    chat: &Chat,
    selected: bool,
    width: usize,
    now: Timestamp,
) -> Vec<Line<'static>> {
    let theme = app.theme;
    let count = app.unread_count(chat);
    let row_bg = if selected { theme.raised } else { theme.panel };
    let base = Style::default().bg(row_bg);
    let bar_color = if selected && app.focus == Focus::Chats {
        if app.motion.ambient() {
            theme.cycle_at(app.t() * 0.25)
        } else {
            theme.accent
        }
    } else if selected {
        mix(theme.accent, theme.panel, 0.4)
    } else {
        row_bg
    };
    let bar = Span::styled("▌", Style::default().fg(bar_color).bg(row_bg));

    let mut lines = vec![name_line(
        app,
        chat,
        bar.clone(),
        base,
        selected,
        width,
        now,
    )];
    if app.density == Density::Cozy {
        lines.push(preview_line(app, chat, bar, base, count, width));
    }
    lines
}

/// The first line of a card: avatar, name and when it last moved.
fn name_line(
    app: &App,
    chat: &Chat,
    bar: Span<'static>,
    base: Style,
    selected: bool,
    width: usize,
    now: Timestamp,
) -> Line<'static> {
    let theme = app.theme;
    let count = app.unread_count(chat);
    let label = app.label(chat);
    let avatar_name = chat
        .counterpart(app.me.as_deref())
        .and_then(|m| m.display_name.clone())
        .unwrap_or_else(|| label.clone());
    let avatar = paint::avatar(
        &avatar_name,
        theme.person(&avatar_name),
        base.bg.unwrap_or(theme.panel),
    );

    let mut when = chat
        .last_activity()
        .map_or_else(String::new, |at| fx::short_time(at, now));
    if app.is_pinned(chat) {
        when = format!("{PIN} {when}").trim_end().to_string();
    }
    if chat.is_hidden() {
        // Only a search shows a hidden chat; say why it is unusual.
        when = format!("hidden · {when}")
            .trim_end_matches([' ', '·'])
            .to_string();
    }
    let name_width = width.saturating_sub(1 + 1 + 4 + 1 + when.width() + 2);
    let name_style = if count > 0 {
        base.fg(theme.text).add_modifier(Modifier::BOLD)
    } else if selected {
        base.fg(theme.text)
    } else {
        base.fg(theme.muted)
    };
    let time_style = base.fg(if count > 0 {
        theme.accent2
    } else {
        theme.faint
    });

    let mut spans = vec![bar, Span::styled(" ", base)];
    spans.extend(avatar);
    spans.push(Span::styled(" ", base));
    spans.extend(highlighted(
        &truncate(&label, name_width),
        &app.filter_highlights(chat),
        name_style,
        name_style
            .fg(theme.accent)
            .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
    ));
    let used: usize = spans.iter().map(|s| s.content.width()).sum();
    let gap = width.saturating_sub(used + when.width() + 1);
    spans.push(Span::styled(" ".repeat(gap), base));
    spans.push(Span::styled(when, time_style));
    fill(spans, width, base)
}

/// The second line of a cozy card: presence or kind, the last message,
/// and the unread badge.
fn preview_line(
    app: &App,
    chat: &Chat,
    bar: Span<'static>,
    base: Style,
    count: usize,
    width: usize,
) -> Line<'static> {
    let theme = app.theme;
    let mentions_me = app.me.as_deref().is_some_and(|me| {
        count > 0
            && chat
                .last_message
                .as_ref()
                .is_some_and(|m| m.mentions_user(me))
    });
    let (glyph, glyph_style) = match chat.conversation_type.as_deref() {
        Some("oneOnOne") => app.chat_presence(chat).map_or_else(
            || ("○", base.fg(theme.faint)),
            |p| {
                (
                    fx::presence_glyph(&p),
                    base.fg(fx::presence_color(&p, &theme)),
                )
            },
        ),
        Some("meeting") => ("◷", base.fg(theme.info)),
        _ => ("#", base.fg(theme.faint)),
    };
    let badge = if mentions_me {
        " @ ".to_string()
    } else if count > 99 {
        " 99+ ".to_string()
    } else if count > 0 {
        format!(" {count} ")
    } else {
        String::new()
    };
    let (text, quiet) = preview(app, chat);
    let preview_width = width.saturating_sub(7 + badge.width() + 2);
    let preview_style = if count > 0 {
        base.fg(theme.text)
    } else if quiet {
        base.fg(theme.faint).add_modifier(Modifier::ITALIC)
    } else {
        base.fg(theme.faint)
    };
    let mut spans = vec![
        bar,
        Span::styled("    ", base),
        Span::styled(glyph, glyph_style),
        Span::styled(" ", base),
        Span::styled(truncate(&text, preview_width), preview_style),
    ];
    if !badge.is_empty() {
        let used: usize = spans.iter().map(|s| s.content.width()).sum();
        let gap = width.saturating_sub(used + badge.width() + 1);
        spans.push(Span::styled(" ".repeat(gap), base));
        let badge_bg = if mentions_me {
            theme.mention
        } else {
            theme.accent
        };
        spans.push(Span::styled(
            badge,
            Style::default()
                .fg(theme.bg)
                .bg(badge_bg)
                .add_modifier(Modifier::BOLD),
        ));
    }
    fill(spans, width, base)
}

/// The chat or section under a click in the list, if any.
pub fn hit(app: &App, row: u16) -> Option<SidebarHit> {
    app.sidebar_hits
        .iter()
        .find(|(top, height, _)| (*top..top + height).contains(&row))
        .map(|(_, _, what)| what.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::testkit::OrDie;

    fn chat(id: &str) -> Chat {
        Chat {
            id: id.into(),
            topic: Some(id.into()),
            ..Chat::default()
        }
    }

    #[test]
    fn a_folded_section_keeps_its_heading_and_loses_its_chats() {
        let mut app = App::default();
        app.pinned = vec!["a".to_string()];
        app.set_chats(vec![chat("a"), chat("b")]);
        assert_eq!(
            layout(&app, &app.matching_chats()),
            vec![
                Row::Heading("Pinned".to_string()),
                Row::Card(0),
                Row::Heading("Chats".to_string()),
                Row::Card(1),
            ]
        );

        app.toggle_collapse("Chats");
        assert_eq!(
            layout(&app, &app.matching_chats()),
            vec![
                Row::Heading("Pinned".to_string()),
                Row::Card(0),
                Row::Heading("Chats".to_string()),
            ]
        );
    }

    #[test]
    fn a_click_on_a_heading_finds_the_section() {
        let mut app = App::default();
        app.sidebar_hits = vec![(3, 1, SidebarHit::Section("Chats".to_string()))];
        assert_eq!(hit(&app, 3), Some(SidebarHit::Section("Chats".to_string())));
        assert_eq!(hit(&app, 9), None);
    }

    #[test]
    fn a_pinned_chat_is_marked_in_ascii() {
        let mut app = App::default();
        app.set_chats(vec![chat("a"), chat("b")]);
        app.pinned = vec!["a".to_string()];
        let card = |app: &App, id: &str| -> String {
            let chat = app.chats().iter().find(|c| c.id == id).or_die("the chat");
            name_line(
                app,
                chat,
                Span::styled("▌", Style::default()),
                Style::default(),
                false,
                40,
                Timestamp::now(),
            )
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect()
        };
        let pinned = card(&app, "a");
        let plain = card(&app, "b");
        assert!(pinned.contains('*'), "the pinned card reads {pinned:?}");
        assert!(!plain.contains('*'), "the other card reads {plain:?}");
        // One cell of plain text, not a two-cell emoji.
        assert!(!pinned.contains('\u{1F4CC}'), "the card reads {pinned:?}");
    }

    #[test]
    fn truncation_respects_width() {
        assert_eq!(truncate("hello", 10), "hello");
        assert_eq!(truncate("hello world", 6), "hello…");
        assert_eq!(truncate("🐍🐍🐍", 4), "🐍…");
        assert!(truncate("abcdef", 3).width() <= 3);
    }

    #[test]
    fn highlighting_splits_runs_by_character() {
        let plain = Style::default();
        let hit = Style::default().add_modifier(Modifier::BOLD);
        let spans = highlighted("Zoë Örn", &[0, 4], plain, hit);
        let parts: Vec<(&str, bool)> = spans
            .iter()
            .map(|s| (s.content.as_ref(), s.style == hit))
            .collect();
        assert_eq!(
            parts,
            vec![("Z", true), ("oë ", false), ("Ö", true), ("rn", false)]
        );
    }
}
