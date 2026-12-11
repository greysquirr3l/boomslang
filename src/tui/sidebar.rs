//! The chat list: a search box and a card per chat.

use chrono::Utc;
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

/// Pad `spans` with `style` out to `width` cells.
fn fill(mut spans: Vec<Span<'static>>, width: usize, style: Style) -> Line<'static> {
    let used: usize = spans.iter().map(|s| s.content.width()).sum();
    if used < width {
        spans.push(Span::styled(" ".repeat(width - used), style));
    }
    Line::from(spans)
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
    let panel = Style::default().bg(theme.panel);

    // The search box.
    let search = match &app.filter {
        Some(query) => {
            let mut spans = vec![
                Span::styled(" ⌕ ", Style::default().fg(theme.accent).bg(theme.raised)),
                Span::styled(
                    truncate(query, width.saturating_sub(5)),
                    Style::default().fg(theme.text).bg(theme.raised),
                ),
            ];
            if app.filter_editing && (t * 2.0).fract() < 0.6 {
                spans.push(Span::styled("▏", Style::default().fg(theme.accent).bg(theme.raised)));
            }
            if visible.is_empty() {
                spans.push(Span::styled(
                    "  no match",
                    Style::default().fg(theme.danger).bg(theme.raised),
                ));
            }
            fill(spans, width, Style::default().bg(theme.raised))
        }
        None => fill(
            vec![
                Span::styled(" ⌕ ", Style::default().fg(theme.faint)),
                Span::styled("search", Style::default().fg(theme.faint).add_modifier(Modifier::ITALIC)),
                Span::styled("  f", Style::default().fg(theme.line)),
            ],
            width,
            panel,
        ),
    };
    frame.render_widget(
        Paragraph::new(search),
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
    let mut lines: Vec<Line> = Vec::new();
    for &index in visible.iter().skip(app.sidebar_offset).take(per_page) {
        let Some(chat) = app.chats().get(index) else {
            continue;
        };
        let selected = index == app.selected;
        let count = app.unread_count(chat);
        let label = app.label(chat);
        let mentions_me = app.me.as_deref().is_some_and(|me| {
            count > 0 && chat.last_message.as_ref().is_some_and(|m| m.mentions_user(me))
        });

        let row_bg = if selected { theme.raised } else { theme.panel };
        let base = Style::default().bg(row_bg);
        let bar_color = if selected && focused {
            if app.motion.ambient() {
                theme.cycle_at(t * 0.25)
            } else {
                theme.accent
            }
        } else if selected {
            mix(theme.accent, theme.panel, 0.4)
        } else {
            row_bg
        };
        let bar = Span::styled("▌", Style::default().fg(bar_color).bg(row_bg));

        let avatar_name = chat
            .counterpart(app.me.as_deref())
            .and_then(|m| m.display_name.clone())
            .unwrap_or_else(|| label.clone());
        let avatar = paint::avatar(&avatar_name, theme.person(&avatar_name), row_bg);

        let when = chat.last_activity().map(|at| fx::short_time(at, now)).unwrap_or_default();
        let name_width = width.saturating_sub(1 + 1 + 4 + 1 + when.width() + 2);
        let name_style = if count > 0 {
            base.fg(theme.text).add_modifier(Modifier::BOLD)
        } else if selected {
            base.fg(theme.text)
        } else {
            base.fg(theme.muted)
        };
        let time_style = base.fg(if count > 0 { theme.accent2 } else { theme.faint });

        let mut first = vec![bar.clone(), Span::styled(" ", base)];
        first.extend(avatar);
        first.push(Span::styled(" ", base));
        first.push(Span::styled(truncate(&label, name_width), name_style));
        let used: usize = first.iter().map(|s| s.content.width()).sum();
        let gap = width.saturating_sub(used + when.width() + 1);
        first.push(Span::styled(" ".repeat(gap), base));
        first.push(Span::styled(when, time_style));
        lines.push(fill(first, width, base));

        if app.density == Density::Cozy {
            let (glyph, glyph_style) = match chat.conversation_type.as_deref() {
                Some("oneOnOne") => match app.chat_presence(chat) {
                    Some(p) => (fx::presence_glyph(&p), base.fg(fx::presence_color(&p, &theme))),
                    None => ("○", base.fg(theme.faint)),
                },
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
            let mut second = vec![
                bar,
                Span::styled("    ", base),
                Span::styled(glyph, glyph_style),
                Span::styled(" ", base),
                Span::styled(truncate(&text, preview_width), preview_style),
            ];
            if !badge.is_empty() {
                let used: usize = second.iter().map(|s| s.content.width()).sum();
                let gap = width.saturating_sub(used + badge.width() + 1);
                second.push(Span::styled(" ".repeat(gap), base));
                let badge_bg = if mentions_me { theme.mention } else { theme.accent };
                second.push(Span::styled(
                    badge,
                    Style::default()
                        .fg(theme.bg)
                        .bg(badge_bg)
                        .add_modifier(Modifier::BOLD),
                ));
            }
            lines.push(fill(second, width, base));
        }
    }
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
}
