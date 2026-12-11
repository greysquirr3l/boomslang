//! The chat list: a search box and a card per chat.

use chrono::{DateTime, Utc};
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
const PIN: &str = "📌";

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
            spans.push(Span::styled(std::mem::take(&mut run), if run_hit { hit_style } else { style }));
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
    let Some(last) = &chat.last_message else {
        let kind = match chat.conversation_type.as_deref() {
            Some("group") => format!("group · {} people", chat.members.len()),
            Some("meeting") => "meeting chat".to_string(),
            _ => "direct message".to_string(),
        };
        return (kind, true);
    };
    if last.is_event() {
        return (last.event_text().unwrap_or_else(|| "chat event".to_string()), true);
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
        let first = author.split_whitespace().next().unwrap_or(&author).to_string();
        format!("{first}: ")
    };
    (format!("{who}{text}"), false)
}

pub fn draw(frame: &mut Frame, app: &mut App, area: Rect) {
    let theme = app.theme;
    let focused = app.focus == Focus::Chats;
    let t = app.t();
    let visible = app.visible_chats();
    let unread = app.unread_chats();

    let mut block = pane(&theme, " Chats ", focused, t, app.motion);
    let summary = if unread > 0 {
        format!(" {} · {unread} unread ", app.chats().len())
    } else {
        format!(" {} ", app.chats().len())
    };
    block = block.title_bottom(Line::from(Span::styled(
        summary,
        Style::default().fg(if unread > 0 { theme.accent2 } else { theme.faint }),
    )).right_aligned());
    let inner = block.inner(area);
    frame.render_widget(block, area);
    app.chats_area = area;
    if inner.height < 3 || inner.width < 8 {
        return;
    }
    let width = usize::from(inner.width);

    frame.render_widget(
        Paragraph::new(search_line(app, width, visible.is_empty())),
        Rect::new(inner.x, inner.y, inner.width, 1),
    );

    let list = Rect::new(inner.x, inner.y + 2, inner.width, inner.height.saturating_sub(2));
    let item_height: usize = match app.density {
        Density::Cozy => 2,
        Density::Compact => 1,
    };
    let per_page = (usize::from(list.height) / item_height).max(1);

    // Keep the selection on screen without jumping the list about.
    let position = visible.iter().position(|i| *i == app.selected).unwrap_or(0);
    if position < app.sidebar_offset {
        app.sidebar_offset = position;
    } else if position >= app.sidebar_offset + per_page {
        app.sidebar_offset = position + 1 - per_page;
    }
    app.sidebar_offset = app
        .sidebar_offset
        .min(visible.len().saturating_sub(per_page));
    app.sidebar_top = list.y;
    app.sidebar_item_height = u16::try_from(item_height).unwrap_or(1);

    let now = Utc::now();
    let lines: Vec<Line> = visible
        .iter()
        .skip(app.sidebar_offset)
        .take(per_page)
        .filter_map(|&index| app.chats().get(index).map(|chat| (index, chat)))
        .flat_map(|(index, chat)| card(app, chat, index == app.selected, width, now))
        .collect();
    frame.render_widget(Paragraph::new(lines), list);

    if visible.len() > per_page {
        let mut state = ScrollbarState::new(visible.len().saturating_sub(per_page))
            .position(app.sidebar_offset);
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

/// The search box: the query while searching, a hint otherwise.
fn search_line(app: &App, width: usize, no_match: bool) -> Line<'static> {
    let theme = app.theme;
    let Some(query) = &app.filter else {
        return fill(
            vec![
                Span::styled(" ⌕ ", Style::default().fg(theme.faint)),
                Span::styled("search", Style::default().fg(theme.faint).add_modifier(Modifier::ITALIC)),
                Span::styled("  f", Style::default().fg(theme.line)),
            ],
            width,
            Style::default().bg(theme.panel),
        );
    };
    let raised = Style::default().bg(theme.raised);
    let mut spans = vec![
        Span::styled(" ⌕ ", raised.fg(theme.accent)),
        Span::styled(truncate(query, width.saturating_sub(5)), raised.fg(theme.text)),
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
fn card(app: &App, chat: &Chat, selected: bool, width: usize, now: DateTime<Utc>) -> Vec<Line<'static>> {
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

    let mut lines = vec![name_line(app, chat, bar.clone(), base, selected, width, now)];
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
    now: DateTime<Utc>,
) -> Line<'static> {
    let theme = app.theme;
    let count = app.unread_count(chat);
    let label = app.label(chat);
    let avatar_name = chat
        .counterpart(app.me.as_deref())
        .and_then(|m| m.display_name.clone())
        .unwrap_or_else(|| label.clone());
    let avatar = paint::avatar(&avatar_name, theme.person(&avatar_name), base.bg.unwrap_or(theme.panel));

    let mut when = chat.last_activity().map_or_else(String::new, |at| fx::short_time(at, now));
    if app.is_pinned(chat) {
        when = format!("{PIN} {when}").trim_end().to_string();
    }
    if chat.is_hidden() {
        // Only a search shows a hidden chat; say why it is unusual.
        when = format!("hidden · {when}").trim_end_matches([' ', '·']).to_string();
    }
    let name_width = width.saturating_sub(1 + 1 + 4 + 1 + when.width() + 2);
    let name_style = if count > 0 {
        base.fg(theme.text).add_modifier(Modifier::BOLD)
    } else if selected {
        base.fg(theme.text)
    } else {
        base.fg(theme.muted)
    };
    let time_style = base.fg(if count > 0 { theme.accent2 } else { theme.faint });

    let mut spans = vec![bar, Span::styled(" ", base)];
    spans.extend(avatar);
    spans.push(Span::styled(" ", base));
    spans.extend(highlighted(
        &truncate(&label, name_width),
        &app.filter_highlights(chat),
        name_style,
        name_style.fg(theme.accent).add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
    ));
    let used: usize = spans.iter().map(|s| s.content.width()).sum();
    let gap = width.saturating_sub(used + when.width() + 1);
    spans.push(Span::styled(" ".repeat(gap), base));
    spans.push(Span::styled(when, time_style));
    fill(spans, width, base)
}

/// The second line of a cozy card: presence or kind, the last message,
/// and the unread badge.
fn preview_line(app: &App, chat: &Chat, bar: Span<'static>, base: Style, count: usize, width: usize) -> Line<'static> {
    let theme = app.theme;
    let mentions_me = app.me.as_deref().is_some_and(|me| {
        count > 0 && chat.last_message.as_ref().is_some_and(|m| m.mentions_user(me))
    });
    let (glyph, glyph_style) = match chat.conversation_type.as_deref() {
        Some("oneOnOne") => app.chat_presence(chat).map_or_else(
            || ("○", base.fg(theme.faint)),
            |p| (fx::presence_glyph(&p), base.fg(fx::presence_color(&p, &theme))),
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
        let badge_bg = if mentions_me { theme.mention } else { theme.accent };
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

/// The chat under a click in the list, if any.
pub fn hit(app: &App, row: u16) -> Option<usize> {
    let height = app.sidebar_item_height.max(1);
    let offset = usize::from(row.checked_sub(app.sidebar_top)? / height);
    app.visible_chats().get(app.sidebar_offset + offset).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(parts, vec![("Z", true), ("oë ", false), ("Ö", true), ("rn", false)]);
    }
}
