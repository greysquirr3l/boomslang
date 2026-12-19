//! Drawing the whole screen.
//!
//! The frame is built in layers: the background, the panes, the living
//! border on whichever pane has focus, toasts, any modal over a dimmed
//! backdrop, then transitions, and last of all the colour-depth pass for
//! terminals without 24-bit colour.

use std::time::Instant;

use cornichon::adapters::ratatui::keysheet::KeySheet;
use cornichon::adapters::ratatui::paint::{self, gradient_text};
use cornichon::adapters::ratatui::pane::Pane;
use cornichon::adapters::ratatui::splash::Splash;
use cornichon::adapters::ratatui::toast::ToastView;
use cornichon::adapters::ratatui::transition::Transition;
use cornichon::{Motion, Palette, ShortcutsGroup, ShortcutsItem};
use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Margin, Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Clear, Padding, Paragraph, Scrollbar, ScrollbarOrientation,
    ScrollbarState, Wrap,
};
use unicode_width::UnicodeWidthStr;

use crate::api::chats::Chat;
use crate::tui::app::{App, Confirm, Cue, Focus, Link, Outgoing, Overlay};
use crate::tui::files::{self, FileBrowser, Kind};
use crate::tui::fx;
use crate::tui::messages::{self, View};
use crate::tui::reactions::{REACTIONS, ReactionPicker};
use crate::tui::sidebar::{self, truncate};
use crate::tui::status::StatusPicker;
use crate::tui::theme;

/// The line under the wordmark on the opening screen.
pub const TAGLINE: &str = "a terminal client for Microsoft Teams";

/// A pane's frame: rounded, filled, with a gradient title when focused.
pub fn pane(theme: &Palette, title: &str, focused: bool, t: f32, motion: Motion) -> Block<'static> {
    let phase = if motion.ambient() { t * 0.15 } else { 0.0 };
    Pane::new(theme, title)
        .focused(focused)
        .phase(phase)
        .block()
}

/// The opening screen, while the first chats load.
fn draw_splash(frame: &mut Frame, app: &App, opened: Instant, area: Rect) {
    let status = if app.live {
        format!("{} chats ready", app.chats().len())
    } else if app.chats().is_empty() {
        "signing in and fetching your chats".to_string()
    } else {
        format!("{} chats from cache · syncing", app.chats().len())
    };
    let footer = format!("v{}  ·  any key to skip", env!("CARGO_PKG_VERSION"));
    frame.render_widget(
        &Splash::new("boomslang", &app.theme)
            .tagline(TAGLINE)
            .status(&status)
            .footer(&footer)
            .time(opened.elapsed().as_secs_f32())
            .motion(app.motion),
        area,
    );
}

/// Draw the whole screen.
pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    let now = Instant::now();
    let elapsed = now.saturating_duration_since(app.last_frame);
    app.last_frame = now;
    app.prune();
    let theme = app.theme;
    let t = app.t();

    frame.render_widget(
        Block::default().style(Style::default().bg(theme.bg).fg(theme.text)),
        area,
    );

    if let Some(opened) = app.splash {
        draw_splash(frame, app, opened, area);
        finish(frame, app, elapsed, area);
        return;
    }

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(5),
            Constraint::Length(compose_height(app, area.width)),
            Constraint::Length(1),
        ])
        .split(area);
    let (Some(&header), Some(&body), Some(&compose), Some(&status)) =
        (rows.first(), rows.get(1), rows.get(2), rows.get(3))
    else {
        return;
    };

    draw_header(frame, app, header);

    // Narrow terminals show one pane at a time.
    let narrow = body.width < 64;
    let (chats_area, messages_area) = if narrow {
        if app.focus == Focus::Chats {
            (Some(body), None)
        } else {
            (None, Some(body))
        }
    } else {
        let sidebar = (body.width * 3 / 10).clamp(28, 44);
        let columns = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(sidebar), Constraint::Min(20)])
            .split(body);
        (columns.first().copied(), columns.get(1).copied())
    };

    if let Some(chats) = chats_area {
        sidebar::draw(frame, app, chats);
    } else {
        app.chats_area = Rect::default();
    }
    let messages_inner = if let Some(messages) = messages_area {
        Some(draw_messages(frame, app, messages))
    } else {
        app.messages_area = Rect::default();
        None
    };
    draw_compose(frame, app, compose);
    draw_status(frame, app, status);

    // The living border on the focused pane.
    let focused_area = match app.focus {
        Focus::Chats => chats_area,
        Focus::Messages => messages_area,
        Focus::Compose => Some(compose),
    };
    if let Some(focused) = focused_area
        && app.motion.ambient()
    {
        paint::flow_border(frame.buffer_mut(), focused, &theme, t, 1.0);
    }

    frame.render_widget(
        ToastView::new(&app.toasts, &theme, Instant::now()).motion(app.motion),
        body,
    );

    let overlay_area = draw_overlay(frame, app, area);
    // The states of the status picker are where a click can choose one.
    app.status_rows = match (&app.overlay, overlay_area) {
        (Overlay::Status(picker), Some(area)) => status_rows(picker, area),
        _ => Vec::new(),
    };
    // The entries of the browser are where a click can pick one.
    app.file_rows = match (&app.overlay, overlay_area) {
        (Overlay::Files(browser), Some(area)) => file_rows(browser, area),
        _ => Vec::new(),
    };
    // The mention picker is a popup above the compose box rather than a
    // modal over everything, so it is drawn after the overlay.
    draw_mentions(frame, app, compose);

    // Transitions, now that every area is known.
    for cue in std::mem::take(&mut app.cues) {
        let (transition, region) = match cue {
            Cue::Reveal => (Transition::Reveal, Some(area)),
            Cue::ChatSwitch => (Transition::Switch, messages_inner),
            Cue::Overlay => (Transition::Open, overlay_area),
            Cue::Theme => (Transition::Repaint, Some(area)),
            Cue::Sent => (Transition::Flash, Some(compose)),
        };
        if let Some(region) = region {
            transition.start(&mut app.fx, &theme, region);
        }
    }

    finish(frame, app, elapsed, area);
}

/// Run transitions and fit the colours to the terminal.
fn finish(frame: &mut Frame, app: &mut App, elapsed: std::time::Duration, area: Rect) {
    if app.fx.is_running() {
        app.fx
            .process_effects(elapsed.into(), frame.buffer_mut(), area);
    }
    paint::quantize(frame.buffer_mut(), area, app.depth);
}

fn compose_height(app: &App, width: u16) -> u16 {
    let inner = usize::from(width.saturating_sub(4)).max(1);
    let (rows, _) = app.compose.layout(inner);
    // The rows under the title: who the message is for, what it
    // answers, and the files that go with it.
    u16::try_from(rows.len().clamp(1, 6)).unwrap_or(1)
        + 2
        + u16::try_from(app.note_rows()).unwrap_or(0)
}

fn draw_header(frame: &mut Frame, app: &mut App, area: Rect) {
    let theme = app.theme;
    let t = app.t();
    let ambient = app.motion.ambient();
    let base = Style::default().bg(theme.bg);

    let mut left = gradient_text("▓▒░ ", &theme, 0.0, None, Modifier::empty());
    left.extend(gradient_text(
        "BOOMSLANG",
        &theme,
        if ambient { t * 0.08 } else { 0.0 },
        ambient.then_some(t),
        Modifier::BOLD,
    ));
    left.extend(gradient_text(" ░▒▓", &theme, 0.5, None, Modifier::empty()));

    // The presence is a button, so it is drawn apart from the rest of
    // the header and where it landed is kept for the click.
    let mut presence_spans: Vec<Span> = Vec::new();
    if let Some(name) = &app.me_name {
        let presence = app.my_presence().cloned().unwrap_or_default();
        presence_spans.push(Span::styled("  ╱ ", base.fg(theme.line)));
        presence_spans.push(Span::styled(
            fx::presence_glyph(&presence),
            base.fg(fx::presence_color(&presence, &theme)),
        ));
        presence_spans.push(Span::styled(
            format!(" {name}"),
            base.fg(theme.text).add_modifier(Modifier::BOLD),
        ));
        if !presence.is_empty() {
            presence_spans.push(Span::styled(format!(" · {presence}"), base.fg(theme.faint)));
        }
        if let Some(status) = &app.my_status {
            presence_spans.push(Span::styled(format!(" · {status}"), base.fg(theme.faint)));
        }
    }
    let before: usize = left.iter().map(|s| s.content.width()).sum();
    let shown: usize = presence_spans.iter().map(|s| s.content.width()).sum();
    app.presence_area = Rect {
        // The header starts with a space of its own.
        x: area.x + 1 + u16::try_from(before).unwrap_or(0),
        y: area.y,
        width: u16::try_from(shown).unwrap_or(0),
        height: 1,
    };
    left.extend(presence_spans);

    let mut right: Vec<Span> = Vec::new();
    let unread = app.unread_chats();
    if unread > 0 {
        right.push(Span::styled(
            format!(" ✉ {unread} unread "),
            Style::default()
                .fg(theme.bg)
                .bg(theme.accent2)
                .add_modifier(Modifier::BOLD),
        ));
        right.push(Span::styled("  ", base));
    }
    let syncing = !app.loading.is_empty() || app.busy;
    let sync = match app.last_sync {
        _ if syncing => format!("{} syncing", paint::spinner(t)),
        Some(at) => format!("⟳ {}", fx::ago(at.elapsed().as_secs())),
        None => "⟳ connecting".to_string(),
    };
    let sync_color = if app.error.is_some() {
        theme.danger
    } else if app.last_sync.is_some() {
        theme.ok
    } else {
        theme.warn
    };
    right.push(Span::styled(sync, base.fg(sync_color)));
    right.push(Span::styled("  ◐ ", base.fg(theme.faint)));
    right.push(Span::styled(theme.name, base.fg(theme.muted)));
    right.push(Span::styled("  ", base));
    right.push(Span::styled(
        fx::local_time(Timestamp::now(), "%H:%M"),
        base.fg(theme.accent2).add_modifier(Modifier::BOLD),
    ));
    right.push(Span::styled(" ", base));

    let left_width: usize = left.iter().map(|s| s.content.width()).sum();
    let right_width: usize = right.iter().map(|s| s.content.width()).sum();
    let width = usize::from(area.width);
    let mut spans = vec![Span::styled(" ", base)];
    spans.extend(left);
    if left_width + right_width + 2 <= width {
        spans.push(Span::styled(
            " ".repeat(width - left_width - right_width - 1),
            base,
        ));
        spans.extend(right);
    }
    frame.render_widget(Paragraph::new(Line::from(spans)).style(base), area);
}

/// What kind of chat it is, or who is in it, for the pane's title.
fn chat_detail(app: &App, chat: &Chat) -> Line<'static> {
    let theme = app.theme;
    if let Some(channel) = &chat.channel {
        let private = match channel.membership_type.as_deref() {
            Some("private") => " · private",
            Some("shared") => " · shared",
            _ => "",
        };
        return Line::from(Span::styled(
            format!(" # {}{private} ", channel.team_name),
            Style::default().fg(theme.info),
        ));
    }
    match chat.conversation_type.as_deref() {
        Some("oneOnOne") => app.chat_presence(chat).map_or_else(
            || Line::from(Span::styled(" direct ", Style::default().fg(theme.faint))),
            |p| {
                Line::from(vec![
                    Span::styled(
                        format!(" {} ", fx::presence_glyph(&p)),
                        Style::default().fg(fx::presence_color(&p, &theme)),
                    ),
                    Span::styled(format!("{p} "), Style::default().fg(theme.muted)),
                ])
            },
        ),
        Some("meeting") => Line::from(Span::styled(
            format!(" ◷ meeting · {} people ", chat.members.len()),
            Style::default().fg(theme.info),
        )),
        _ => Line::from(Span::styled(
            format!(" # group · {} people ", chat.members.len()),
            Style::default().fg(theme.faint),
        )),
    }
}

/// The way back to the newest message, when scrolled away from it.
fn scroll_hint(app: &App) -> Option<Line<'static>> {
    if app.scroll == 0 {
        return None;
    }
    let theme = app.theme;
    let (label, style) = if app.new_below > 0 {
        (
            format!(" ↓ {} new · End ", app.new_below),
            Style::default()
                .fg(theme.bg)
                .bg(theme.accent)
                .add_modifier(Modifier::BOLD),
        )
    } else {
        (
            format!(" ↓ {} more · End ", app.scroll),
            Style::default().fg(theme.warn),
        )
    };
    Some(Line::from(Span::styled(label, style)))
}

/// Scroll so a row is on screen: at the bottom when it was above, at
/// the top when it was below. `scroll` counts rows up from the newest.
const fn reveal_row(app: &mut App, row: usize, total: usize, height: usize) {
    let end = total.saturating_sub(app.scroll);
    let start = end.saturating_sub(height);
    if row < start {
        app.scroll = total.saturating_sub(row + height);
    } else if row >= end {
        app.scroll = total.saturating_sub(row + 1);
    }
}

/// Scroll so the picked thread's first row is on screen.
fn reveal_thread(app: &mut App, threads: &[(usize, String)], total: usize, height: usize) {
    let Some(row) = app
        .selected_thread
        .as_ref()
        .and_then(|id| threads.iter().find(|(_, t)| t == id))
        .map(|(row, _)| *row)
    else {
        return;
    };
    reveal_row(app, row, total, height);
}

/// Scroll so the message under the cursor is on screen.
fn reveal_focus(app: &mut App, messages: &[(usize, String)], total: usize, height: usize) {
    let Some(row) = app
        .focused
        .as_deref()
        .and_then(|id| messages.iter().find(|(_, held)| held == id))
        .map(|(row, _)| *row)
    else {
        return;
    };
    reveal_row(app, row, total, height);
}

/// Put the cursor on the newest message of a chat that has just been
/// opened, so that it is on something from the first frame.
fn focus_newest(app: &mut App) {
    if app.focused.is_some() {
        return;
    }
    let Some(id) = app
        .selected_chat()
        .and_then(|chat| app.cache.history(&chat.id))
        .and_then(|history| history.messages.last())
        .map(|message| message.id.clone())
    else {
        return;
    };
    app.focused = Some(id);
}

/// Keep the cursor on a message that is on screen.
///
/// A message that has scrolled out of view gives the cursor to the
/// topmost message that is still there. A chat that has just been
/// opened starts on its newest message.
fn keep_focus_visible(
    focused: &mut Option<String>,
    messages: &[(usize, String)],
    start: usize,
    end: usize,
) {
    let on_screen = |row: usize| (start..end).contains(&row);
    let here = focused
        .as_deref()
        .and_then(|id| messages.iter().find(|(_, held)| held == id))
        .map(|(row, _)| *row);
    match here {
        Some(row) if on_screen(row) => {}
        Some(_) => {
            // It scrolled out of view: the topmost message that is
            // left takes the cursor.
            if let Some((_, id)) = messages.iter().find(|(row, _)| on_screen(*row)) {
                *focused = Some(id.clone());
            }
        }
        None => {
            // A chat that has just been opened starts on its newest
            // message.
            *focused = messages.last().map(|(_, id)| id.clone());
        }
    }
}

/// Draw the conversation. Returns the pane's inner area.
fn draw_messages(frame: &mut Frame, app: &mut App, area: Rect) -> Rect {
    let theme = app.theme;
    let t = app.t();
    let focused = app.focus == Focus::Messages;
    let chat = app.selected_chat().cloned();
    let title = chat.as_ref().map_or_else(
        || " Messages ".to_string(),
        |c| format!(" {} ", app.label(c)),
    );
    let mut block = pane(&theme, &title, focused, t, app.motion);

    if let Some(chat) = &chat {
        block = block.title(chat_detail(app, chat).right_aligned());
    }

    let inner = block.inner(area);
    let inner = inner.inner(Margin {
        horizontal: 1,
        vertical: 0,
    });
    app.messages_area = area;
    // A chat that has just been opened starts on its newest message,
    // so that the cursor is on something from the first frame.
    focus_newest(app);

    let glow: std::collections::HashMap<String, f32> = app
        .fresh
        .keys()
        .map(|id| (id.clone(), app.glow(id)))
        .collect();
    let chat_id = chat.as_ref().map(|c| c.id.clone());
    let outbox: Vec<(String, f32)> = app
        .outbox
        .iter()
        .filter(|o| Some(&o.chat_id) == chat_id.as_ref())
        .map(|o| (pending_text(o), o.queued.elapsed().as_secs_f32()))
        .collect();
    let divider = app
        .divider
        .as_ref()
        .filter(|(id, _)| Some(id) == chat_id.as_ref())
        .map(|(_, at)| *at);
    let loading_older = chat_id
        .as_ref()
        .is_some_and(|id| app.loading_older.contains(id));
    let view = View {
        history: app.selected_history(),
        me: app.me.as_deref(),
        theme: &theme,
        width: usize::from(inner.width),
        height: usize::from(inner.height),
        density: app.density,
        motion: app.motion,
        loading: app.selected_is_loading() || (chat.is_some() && app.selected_history().is_none()),
        loading_older,
        divider,
        outbox,
        glow: &glow,
        t,
        threads: chat.as_ref().is_some_and(Chat::is_channel),
        selected_thread: app.selected_thread.as_deref(),
        focused: app.focused.as_deref(),
        images: &app.images,
        depth: app.depth,
        picture_mode: app.picture_mode,
        picture_style: app.picture_style,
        failed: &app.image_failed,
    };
    let mut rendered = messages::render(&view);

    // Anchored to the newest message; `scroll` counts rows up from it.
    let total = rendered.lines.len();
    let height = usize::from(inner.height);
    app.page_rows = height;
    app.max_scroll = total.saturating_sub(height);
    if std::mem::take(&mut app.reveal_thread) {
        reveal_thread(app, &rendered.threads, total, height);
    }
    // The cursor moved, so the view follows it.
    if std::mem::take(&mut app.reveal_focus) {
        reveal_focus(app, &rendered.messages, total, height);
    }
    app.scroll = app.scroll.min(app.max_scroll);
    let end = total.saturating_sub(app.scroll);
    let start = end.saturating_sub(height);

    // Each message keeps the row it was drawn on, so that the cursor
    // can walk over them.
    app.message_rows = std::mem::take(&mut rendered.messages);
    // The cursor is never left on a message that is off screen.
    keep_focus_visible(&mut app.focused, &app.message_rows, start, end);

    // Short conversations sit at the bottom, the way chats read.
    let shown = end - start;
    let top_pad = height.saturating_sub(shown);

    // Each link keeps the screen row it is on, so that a click can
    // find it.
    app.links = rendered
        .links
        .iter()
        .filter(|(row, _)| (start..end).contains(row))
        .map(|(row, href)| Link {
            row: inner.y + u16::try_from(row.saturating_sub(start) + top_pad).unwrap_or_default(),
            href: href.clone(),
        })
        .collect();

    let mut lines: Vec<Line> = vec![Line::default(); top_pad];
    lines.extend(rendered.lines.into_iter().skip(start).take(shown));

    if let Some(hint) = scroll_hint(app) {
        block = block.title_bottom(hint.centered());
    }

    frame.render_widget(block, area);
    frame.render_widget(Paragraph::new(lines), inner);

    draw_scrollbar(frame, app, area, total, height, &theme);
    inner
}

/// The scrollbar down the side of the conversation.
fn draw_scrollbar(
    frame: &mut Frame,
    app: &App,
    area: Rect,
    total: usize,
    height: usize,
    theme: &Palette,
) {
    if total <= height {
        return;
    }
    let mut state = ScrollbarState::new(app.max_scroll).position(app.max_scroll - app.scroll);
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

/// What the compose box will do with what is written in it.
fn compose_title(app: &App) -> String {
    if app.is_new_chat() {
        return " ✎ New chat ".to_string();
    }
    let Some(chat) = app.selected_chat() else {
        return " ✎ Message ".to_string();
    };
    let name = truncate(&app.label(chat), 40);
    if !chat.is_channel() {
        return format!(" ✎ Message {name} ");
    }
    let Some(root) = app.selected_thread.as_deref() else {
        return format!(" ✎ New post in #{name} ");
    };
    let about = app
        .selected_history()
        .and_then(|h| h.messages.iter().find(|m| m.id == root))
        .map_or_else(String::new, |m| {
            let subject = m.subject.clone().filter(|s| !s.trim().is_empty());
            subject.unwrap_or_else(|| m.text().replace('\n', " "))
        });
    format!(" ↳ Reply in #{name}: {} ", truncate(&about, 40))
}

fn draw_compose(frame: &mut Frame, app: &mut App, area: Rect) {
    let theme = app.theme;
    let t = app.t();
    let focused = app.focus == Focus::Compose;
    let target = app.selected_chat().map(|c| app.label(c));
    let title = compose_title(app);
    let mut block = pane(&theme, &title, focused, t, app.motion);
    if focused {
        let hint = if app.is_new_chat() {
            " ⏎ send · ⌥⏎ newline · @ change who · Esc back "
        } else {
            " ⏎ send · ⌥⏎ newline · @mention · ^O attach · Esc back "
        };
        block = block.title_bottom(
            Line::from(Span::styled(hint, Style::default().fg(theme.faint))).right_aligned(),
        );
    }
    let count = app.compose.text().chars().count();
    if count > 0 {
        block = block.title(
            Line::from(Span::styled(
                format!(" {count} "),
                Style::default().fg(theme.faint),
            ))
            .right_aligned(),
        );
    }
    let inner = block.inner(area).inner(Margin {
        horizontal: 1,
        vertical: 0,
    });
    app.compose_area = area;
    frame.render_widget(block, area);

    // A new chat says who it is for, a quoted reply says what it
    // answers, and the files say what goes with it; each of them is a
    // row of its own, and the editor sits below them.
    let mut notes: Vec<Line<'static>> = Vec::new();
    if app.is_new_chat() {
        notes.push(to_row(app, inner.width));
    }
    if app.quote.is_some() {
        notes.push(quote_row(app, inner.width));
    }
    if !app.attachments.is_empty() {
        notes.push(attachment_row(app, inner.width));
    }
    let notes_height = u16::try_from(notes.len()).unwrap_or(0);
    for (row, note) in notes.iter().enumerate() {
        let line = Rect {
            x: inner.x,
            y: inner.y + u16::try_from(row).unwrap_or(0),
            width: inner.width,
            height: 1,
        };
        frame.render_widget(Paragraph::new(note.clone()), line);
    }
    let inner = Rect {
        x: inner.x,
        y: inner.y + notes_height,
        width: inner.width,
        height: inner.height.saturating_sub(notes_height),
    };

    let width = usize::from(inner.width).max(1);
    let (rows, (cursor_row, cursor_col)) = app.compose.layout(width);
    let visible = usize::from(inner.height).max(1);
    let skip = (cursor_row + 1).saturating_sub(visible);

    if app.compose.text().is_empty() {
        let hint = if app.is_new_chat() {
            app.recipient().map_or_else(
                || "Choose who you are writing to…".to_string(),
                |person| format!("Write to {}…", person.name),
            )
        } else {
            match (&target, focused) {
                (Some(name), true) => format!("Write to {name}…"),
                (Some(_), false) => "Press i or Enter to write".to_string(),
                (None, _) => "Pick a chat to start writing".to_string(),
            }
        };
        frame.render_widget(
            Paragraph::new(Span::styled(
                truncate(&hint, width),
                Style::default()
                    .fg(theme.faint)
                    .add_modifier(Modifier::ITALIC),
            )),
            inner,
        );
    } else {
        let lines: Vec<Line> = rows
            .iter()
            .skip(skip)
            .take(visible)
            .map(|r| Line::from(Span::styled(r.clone(), Style::default().fg(theme.text))))
            .collect();
        frame.render_widget(Paragraph::new(lines), inner);
    }

    if focused && !app.overlay_is_open() && app.splash.is_none() {
        let x = inner.x + u16::try_from(cursor_col).unwrap_or(0);
        let y = inner.y + u16::try_from(cursor_row - skip).unwrap_or(0);
        frame.set_cursor_position(Position::new(x.min(inner.right()), y.min(inner.bottom())));
    }
}

/// The mention picker, drawn just above the compose box.
/// The row that says who a new chat is for.
fn to_row(app: &App, width: u16) -> Line<'static> {
    let theme = app.theme;
    let label = Span::styled("To: ", Style::default().fg(theme.faint));
    match app.recipient() {
        Some(person) => {
            let name = truncate(
                &format!("@{}", person.name),
                usize::from(width).saturating_sub(4),
            );
            Line::from(vec![
                label,
                Span::styled(
                    name,
                    Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
            ])
        }
        None => Line::from(vec![
            label,
            Span::styled(
                "pick someone…",
                Style::default()
                    .fg(theme.faint)
                    .add_modifier(Modifier::ITALIC),
            ),
        ]),
    }
}

/// The row that says what the reply answers.
fn quote_row(app: &App, width: u16) -> Line<'static> {
    let theme = app.theme;
    let Some(message) = app.quoted_message() else {
        return Line::default();
    };
    let text = format!(
        "quoting {}: {}",
        message.author(),
        message.text().replace('\n', " ")
    );
    Line::from(vec![
        Span::styled("↩ ", Style::default().fg(theme.accent)),
        Span::styled(
            truncate(&text, usize::from(width).saturating_sub(2)),
            Style::default().fg(theme.muted),
        ),
    ])
}

/// What the pending bubble says: the words that were written, and
/// the files that go with them.
fn pending_text(outgoing: &Outgoing) -> String {
    let mut text = outgoing.text.clone();
    if !outgoing.attachments.is_empty() {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str("📎 ");
        let names: Vec<String> = outgoing
            .attachments
            .iter()
            .map(|file| file.name.clone())
            .collect();
        text.push_str(&names.join(", "));
    }
    text
}

/// The row that says which files go with the message.
fn attachment_row(app: &App, width: u16) -> Line<'static> {
    let theme = app.theme;
    let mut text = String::from("📎 ");
    for (i, file) in app.attachments.iter().enumerate() {
        if i > 0 {
            text.push_str(" · ");
        }
        text.push_str(&file.name);
        text.push_str(" (");
        text.push_str(&files::size_label(file.size));
        text.push(')');
    }
    Line::from(Span::styled(
        truncate(&text, usize::from(width)),
        Style::default().fg(theme.text),
    ))
}

fn draw_mentions(frame: &mut Frame, app: &App, compose: Rect) {
    let Overlay::Mentions(picker) = &app.overlay else {
        return;
    };
    let theme = app.theme;
    let people = picker.visible();
    if people.is_empty() {
        return;
    }
    let rows = u16::try_from(people.len().min(8)).unwrap_or(8);
    let width = compose.width.min(64);
    let height = rows.saturating_add(2);
    let x = compose.x + compose.width.saturating_sub(width) / 2;
    let y = compose.y.saturating_sub(height);
    let popup = Rect {
        x,
        y,
        width,
        height,
    };
    frame.render_widget(Clear, popup);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.accent))
        .style(Style::default().bg(theme.panel))
        .title(Line::from(Span::styled(
            format!(
                " {} {} ",
                if app.is_new_chat() { "To" } else { "Mention" },
                picker.query()
            ),
            Style::default().fg(theme.accent),
        )));
    let inner = block.inner(popup);
    frame.render_widget(block, popup);
    let lines: Vec<Line> = people
        .iter()
        .enumerate()
        .map(|(row, person)| {
            let chosen = row == picker.cursor();
            let style = if chosen {
                Style::default().fg(theme.bg).bg(theme.accent)
            } else {
                Style::default().fg(theme.text)
            };
            let email = person.email.clone().unwrap_or_default();
            Line::from(vec![
                Span::styled(format!(" {} ", person.draft.name), style),
                Span::styled(email, style.fg(theme.muted)),
            ])
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);
}

/// The keys that matter most while a message is being written.
const fn compose_hints(app: &App) -> &'static [(&'static str, &'static str)] {
    if app.is_new_chat() {
        return &[
            ("⏎", "send"),
            ("⌥⏎", "newline"),
            ("@", "change who"),
            ("Esc", "back"),
        ];
    }
    &[
        ("⏎", "send"),
        ("⌥⏎", "newline"),
        ("^W", "word"),
        ("^U", "clear"),
        ("Esc", "back"),
    ]
}

#[allow(clippy::too_many_lines)]
fn draw_status(frame: &mut Frame, app: &App, area: Rect) {
    let theme = app.theme;
    let t = app.t();
    let mode = if app.filter_editing {
        "SEARCH"
    } else if app.overlay_is_open() {
        "MENU"
    } else {
        app.focus.label()
    };
    let pill_bg = if app.motion.ambient() {
        theme.cycle_at(t * 0.05)
    } else {
        theme.accent
    };
    let mut spans = paint::mode_pill(mode, pill_bg, theme.bg);
    if !app.mouse {
        // The mouse is with the terminal, so text can be selected.
        spans.push(Span::styled(
            " mouse off ",
            Style::default()
                .fg(theme.bg)
                .bg(theme.warn)
                .add_modifier(Modifier::BOLD),
        ));
    }

    let in_channel = app.selected_chat().is_some_and(Chat::is_channel);
    let hints: &[(&str, &str)] = if app.filter_editing {
        &[("type", "search"), ("⏎", "done"), ("Esc", "clear")]
    } else if matches!(app.overlay, Overlay::Mentions(_)) {
        &[
            ("type", "find"),
            ("↑↓", "move"),
            ("⏎", if app.is_new_chat() { "pick" } else { "mention" }),
            ("Esc", "cancel"),
        ]
    } else if in_channel && app.focus == Focus::Messages {
        &[
            ("[ ]", "pick thread"),
            (
                "⏎",
                if app.selected_thread.is_some() {
                    "reply"
                } else {
                    "new post"
                },
            ),
            ("Esc", "new post"),
            ("PgUp", "older"),
            ("?", "help"),
        ]
    } else {
        match app.focus {
            Focus::Chats => &[
                ("↑↓", "move"),
                ("click", "fold"),
                ("⏎", "write"),
                ("f", "search"),
                ("n", "next unread"),
                ("T", "theme"),
                ("/", "commands"),
                ("?", "help"),
            ],
            Focus::Messages => &[
                ("PgUp", "older"),
                ("End", "latest"),
                ("o", "open link"),
                ("i", "write"),
                ("z", "density"),
                ("?", "help"),
            ],
            Focus::Compose => compose_hints(app),
        }
    };

    // What is happening, on the right.
    let mut right: Vec<Span> = Vec::new();
    if let Some(err) = &app.error {
        right.push(Span::styled(
            format!("✖ {} ", truncate(err, 60)),
            Style::default()
                .fg(theme.danger)
                .add_modifier(Modifier::BOLD),
        ));
    } else if app.busy {
        right.push(Span::styled(
            format!("{} {} ", paint::spinner(t), app.status),
            Style::default().fg(theme.accent),
        ));
    } else {
        right.push(Span::styled(
            format!("{} ", app.status),
            Style::default().fg(theme.faint),
        ));
    }
    let right_width: usize = right.iter().map(|s| s.content.width()).sum();
    let width = usize::from(area.width);

    let mut used: usize = spans.iter().map(|s| s.content.width()).sum();
    for (key, what) in hints {
        let cap = paint::keycap(key, what, &theme);
        let w: usize = cap.iter().map(|s| s.content.width()).sum();
        if used + w + right_width + 1 > width {
            break;
        }
        used += w;
        spans.extend(cap);
    }
    if used + right_width < width {
        spans.push(Span::raw(" ".repeat(width - used - right_width)));
        spans.extend(right);
    }
    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::default().bg(theme.bg)),
        area,
    );
}

/// The keyboard reference, as groups the key sheet lays out.
fn help_groups() -> Vec<ShortcutsGroup> {
    let group = |id: &str, label: &str, keys: &[(&str, &str)]| {
        ShortcutsGroup::new(
            id,
            label,
            keys.iter()
                .map(|(key, what)| ShortcutsItem::new(*what, *key))
                .collect(),
        )
    };
    vec![
        group(
            "everywhere",
            "Everywhere",
            &[
                ("Tab ⇧Tab", "next / previous pane"),
                ("^P", "jump to a chat"),
                ("/", "command palette"),
                ("T", "next theme"),
                ("E", "cycle motion level"),
                ("z", "cozy / compact"),
                ("r", "refresh now"),
                ("m", "mouse on / off"),
                ("click", "your own status"),
                ("q  ^C", "quit"),
            ],
        ),
        group(
            "chats",
            "Chats",
            &[
                ("↑↓  j k", "move"),
                ("g G", "first / last"),
                ("f", "search chats"),
                ("c", "new chat"),
                ("n", "next unread"),
                ("p", "pin / unpin"),
                ("x", "hide / show"),
                ("X", "leave the chat"),
                ("⏎  i", "write a message"),
                ("click", "fold or open a section"),
            ],
        ),
        group(
            "messages",
            "Messages",
            &[
                ("↑↓  j k", "move the cursor"),
                ("Home End", "oldest / newest message"),
                ("e", "react to it"),
                ("d", "delete it"),
                ("y", "quote it in a reply"),
                ("PgUp PgDn", "page (also wheel)"),
                ("o", "open the newest link"),
                ("click", "open the link under the cursor"),
            ],
        ),
        group(
            "channels",
            "Channels",
            &[
                ("[ ]", "pick an older / newer thread"),
                ("⏎  i", "reply in it, or a new post"),
                ("Esc", "unpick: write a new post"),
            ],
        ),
        group(
            "files",
            "Files",
            &[
                ("^O", "attach a file"),
                ("⏎", "pick the file, or the folder"),
                ("space", "mark it, to send it with others"),
                ("type", "narrow the list"),
                ("⌫", "up a folder"),
            ],
        ),
        group(
            "writing",
            "Writing",
            &[
                ("⏎", "send"),
                ("⌥⏎ ⇧⏎", "new line"),
                ("← → ⌥← ⌥→", "move by letter / word"),
                ("^W  ^U", "delete word / clear"),
                (":name:", "emoji, e.g. :rocket: :+1:"),
                ("@name", "mention someone in the chat"),
            ],
        ),
    ]
}

/// Draw the open modal, if any, over a dimmed backdrop. Returns its area.
fn draw_overlay(frame: &mut Frame, app: &App, area: Rect) -> Option<Rect> {
    let theme = app.theme;
    if !app.overlay_is_open() {
        return None;
    }
    if matches!(app.overlay, Overlay::Mentions(_)) {
        // The mention picker sits above the compose box and leaves the
        // rest of the screen alone.
        return None;
    }
    paint::dim_area(frame.buffer_mut(), area, theme.bg, 0.6);
    let box_area = match &app.overlay {
        Overlay::None | Overlay::Mentions(_) => return None,
        Overlay::Commands(menu) => {
            let area = centered(area, 64, 18);
            frame.render_widget(Clear, area);
            frame.render_widget(
                Block::default().style(Style::default().bg(theme.panel)),
                area,
            );
            frame.render_widget(menu, area);
            area
        }
        Overlay::ChatPicker(menu) => {
            let area = centered(area, 70, 24);
            frame.render_widget(Clear, area);
            frame.render_widget(
                Block::default().style(Style::default().bg(theme.panel)),
                area,
            );
            frame.render_widget(menu, area);
            area
        }
        Overlay::Help => draw_help(frame, app, area),
        Overlay::Confirm(confirm) => draw_confirm(frame, app, confirm, area),
        Overlay::Reactions(picker) => draw_reactions(frame, app, picker, area),
        Overlay::Status(picker) => draw_status_picker(frame, app, picker, area),
        Overlay::Files(browser) => draw_file_browser(frame, app, browser, area),
    };
    if app.motion.ambient() {
        paint::flow_border(frame.buffer_mut(), box_area, &theme, app.t(), 1.0);
    }
    Some(box_area)
}

fn draw_confirm(frame: &mut Frame, app: &App, confirm: &Confirm, area: Rect) -> Rect {
    let theme = app.theme;
    let width: u16 = 60;
    let inner_width = usize::from(width.saturating_sub(4)).max(1);
    let body = Style::default().bg(theme.panel);
    let lines = vec![
        Line::from(Span::styled(
            truncate(&confirm.title, inner_width),
            body.fg(theme.text).add_modifier(Modifier::BOLD),
        )),
        Line::default(),
        Line::from(Span::styled(confirm.detail.clone(), body.fg(theme.muted))),
        Line::default(),
        Line::from(vec![
            Span::styled(
                " y ",
                Style::default()
                    .fg(theme.bg)
                    .bg(theme.danger)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" yes    ", body.fg(theme.text)),
            Span::styled(
                " n ",
                Style::default()
                    .fg(theme.bg)
                    .bg(theme.faint)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" Esc  no", body.fg(theme.muted)),
        ]),
    ];
    // Word wrapping can take a line or two more than the plain division.
    let detail_rows = confirm.detail.width().div_ceil(inner_width) + 1;
    let height = u16::try_from(detail_rows + 4 + 2).unwrap_or(12);
    let box_area = centered(area, width, height);
    frame.render_widget(Clear, box_area);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.danger))
        .style(body)
        .padding(Padding::horizontal(1));
    frame.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: true }).block(block),
        box_area,
    );
    box_area
}

/// The row of reactions on offer for the message under the cursor.
fn draw_reactions(frame: &mut Frame, app: &App, picker: &ReactionPicker, area: Rect) -> Rect {
    let theme = app.theme;
    let body = Style::default().bg(theme.panel);
    let mut chips: Vec<Span<'static>> = Vec::new();
    for (index, (emoji, _)) in REACTIONS.iter().enumerate() {
        if index > 0 {
            chips.push(Span::styled(" ", body));
        }
        let chosen = index == picker.cursor();
        let style = if chosen {
            Style::default()
                .fg(theme.bg)
                .bg(theme.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            body.fg(theme.text)
        };
        chips.push(Span::styled(format!(" {} {emoji} ", index + 1), style));
    }
    let lines = vec![
        Line::from(Span::styled(
            "React to this message",
            body.fg(theme.text).add_modifier(Modifier::BOLD),
        )),
        Line::default(),
        Line::from(chips),
        Line::default(),
        Line::from(Span::styled(
            " 1…6 pick · ←→ move · ⏎ react · Esc no ",
            body.fg(theme.muted),
        )),
    ];
    let box_area = centered(area, 54, 7);
    frame.render_widget(Clear, box_area);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.accent))
        .style(body)
        .padding(Padding::horizontal(1));
    frame.render_widget(Paragraph::new(lines).block(block), box_area);
    box_area
}

/// The label in front of the message, and the room the words have.
const MESSAGE_LABEL: &str = " Message  ";

/// The rows the states of the status picker were drawn on, and what
/// each of them is.
///
/// The list starts under the title and the blank line below it.
fn status_rows(picker: &StatusPicker, box_area: Rect) -> Vec<(Rect, &'static str)> {
    let first = box_area.y + 3;
    picker
        .visible()
        .iter()
        .enumerate()
        .map(|(index, state)| {
            let y = first + u16::try_from(index).unwrap_or(0);
            (Rect::new(box_area.x, y, box_area.width, 1), state.name)
        })
        .collect()
}

/// The modal that sets your own presence and status message.
fn draw_status_picker(frame: &mut Frame, app: &App, picker: &StatusPicker, area: Rect) -> Rect {
    let theme = app.theme;
    let body = Style::default().bg(theme.panel);
    let width: u16 = 58;
    let inner = usize::from(width.saturating_sub(4)).max(1);
    let label = MESSAGE_LABEL.chars().count();
    let text_width = inner.saturating_sub(label).max(1);
    let mut lines = vec![
        Line::from(Span::styled(
            "Your status",
            body.fg(theme.text).add_modifier(Modifier::BOLD),
        )),
        Line::default(),
    ];
    for state in picker.visible() {
        let chosen = state.name == picker.state();
        let style = if chosen {
            body.fg(theme.bg)
                .bg(theme.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            body.fg(theme.text)
        };
        lines.push(Line::from(vec![
            Span::styled(if chosen { " ▸ " } else { "   " }, body),
            Span::styled(
                fx::presence_glyph(state.availability()),
                body.fg(fx::presence_color(state.availability(), &theme)),
            ),
            Span::styled(format!(" {}", state.label), style),
        ]));
    }
    lines.push(Line::default());
    // The message is shown on the row the cursor is on, so the end of a
    // long one is what is on show.
    let (rows, (cursor_row, cursor_col)) = picker.message_layout(text_width);
    let shown = rows.get(cursor_row).cloned().unwrap_or_default();
    let message_row = lines.len();
    lines.push(Line::from(vec![
        Span::styled(MESSAGE_LABEL, body.fg(theme.faint)),
        Span::styled(shown, body.fg(theme.text)),
    ]));
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(
        " ↑↓ or click a state · type a message · ⏎ apply · Esc ",
        body.fg(theme.muted),
    )));
    let height = u16::try_from(lines.len() + 2).unwrap_or(12);
    let box_area = centered(area, width, height);
    frame.render_widget(Clear, box_area);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.accent))
        .style(body)
        .padding(Padding::horizontal(1));
    let inner_area = block.inner(box_area);
    frame.render_widget(Paragraph::new(lines).block(block), box_area);
    // The cursor sits in the message, so it is clear where the words go.
    let x =
        inner_area.x + u16::try_from(label).unwrap_or(0) + u16::try_from(cursor_col).unwrap_or(0);
    let y = inner_area.y + u16::try_from(message_row).unwrap_or(0);
    frame.set_cursor_position(Position::new(
        x.min(inner_area.right()),
        y.min(inner_area.bottom()),
    ));
    box_area
}

/// The browser of the files on this machine.
fn draw_file_browser(frame: &mut Frame, app: &App, browser: &FileBrowser, area: Rect) -> Rect {
    let theme = app.theme;
    let body = Style::default().bg(theme.panel);
    let width: u16 = 74;
    let inner = usize::from(width.saturating_sub(4)).max(1);

    let mut lines = vec![Line::from(Span::styled(
        truncate(&browser.dir().display().to_string(), inner),
        body.fg(theme.text).add_modifier(Modifier::BOLD),
    ))];

    // The filter, and what it is finding.
    let query = browser.query();
    lines.push(Line::from(vec![
        Span::styled("find: ", body.fg(theme.faint)),
        Span::styled(
            if query.is_empty() {
                "type to narrow the list".to_string()
            } else {
                query.to_string()
            },
            body.fg(if query.is_empty() {
                theme.muted
            } else {
                theme.text
            }),
        ),
    ]));

    if let Some(error) = browser.error() {
        lines.push(Line::from(Span::styled(
            truncate(error, inner),
            body.fg(theme.danger),
        )));
    }

    let entries = browser.visible();
    for (row, entry) in entries.iter().enumerate() {
        let chosen = browser.cursor() == row;
        let marked = browser.is_marked(&entry.path);
        let style = if chosen {
            body.fg(theme.bg)
                .bg(theme.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            body.fg(theme.text)
        };
        let glyph = match entry.kind {
            Kind::Parent => "↰",
            Kind::Dir => "📁",
            Kind::File => "📄",
        };
        let size = if entry.kind == Kind::File {
            files::size_label(entry.size)
        } else {
            String::new()
        };
        let name = truncate(&entry.name, inner.saturating_sub(12));
        let mut spans = vec![
            Span::styled(if chosen { "▸ " } else { "  " }, body),
            Span::styled(if marked { "✓ " } else { "  " }, body.fg(theme.accent)),
            Span::styled(format!("{glyph} "), body.fg(theme.muted)),
            Span::styled(name, style),
        ];
        if !size.is_empty() {
            spans.push(Span::styled(format!(" {size}"), body.fg(theme.faint)));
        }
        lines.push(Line::from(spans));
    }

    // The files that are marked go together.
    let marked = browser.marked();
    if !marked.is_empty() {
        let names: Vec<String> = marked
            .iter()
            .filter_map(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .collect();
        lines.push(Line::from(vec![
            Span::styled("marked: ", body.fg(theme.faint)),
            Span::styled(
                truncate(&names.join(", "), inner.saturating_sub(8)),
                body.fg(theme.accent),
            ),
        ]));
    }

    lines.push(Line::from(Span::styled(
        " ↑↓ move · ⏎ pick · space mark · ⌫ up · Esc close ",
        body.fg(theme.muted),
    )));

    let height = u16::try_from(lines.len() + 2).unwrap_or(12);
    let box_area = centered(area, width, height);
    frame.render_widget(Clear, box_area);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.accent))
        .style(body)
        .padding(Padding::horizontal(1));
    frame.render_widget(Paragraph::new(lines).block(block), box_area);
    box_area
}

/// Where each entry of the browser was drawn, so a click can pick it.
fn file_rows(browser: &FileBrowser, area: Rect) -> Vec<(Rect, usize)> {
    let inner = area.inner(Margin {
        horizontal: 2,
        vertical: 1,
    });
    let first = inner.y.saturating_add(2);
    browser
        .visible()
        .iter()
        .enumerate()
        .map(|(row, _)| {
            let y = first.saturating_add(u16::try_from(row).unwrap_or(0));
            (Rect::new(inner.x, y, inner.width, 1), row)
        })
        .collect()
}

fn draw_help(frame: &mut Frame, app: &App, area: Rect) -> Rect {
    let theme = app.theme;
    let mut themes = vec![Span::styled("themes  ", Style::default().fg(theme.faint))];
    for (i, t) in theme::THEMES.iter().enumerate() {
        if i > 0 {
            themes.push(Span::styled(" · ", Style::default().fg(theme.line)));
        }
        let style = if t.name == theme.name {
            Style::default()
                .fg(t.accent)
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
        } else {
            Style::default().fg(t.accent)
        };
        themes.push(Span::styled(t.name, style));
    }
    let groups = help_groups();
    let phase = if app.motion.ambient() {
        app.t() * 0.15
    } else {
        0.0
    };
    let sheet = KeySheet::new(&groups, &theme)
        .title("boomslang · keys")
        .footer(Line::from(themes))
        .phase(phase);
    let box_area = centered(area, 88, sheet.height());
    frame.render_widget(&sheet, box_area);
    box_area
}

/// A box of at most `width` × `height` in the middle of `area`.
fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let w = width.min(area.width.saturating_sub(2));
    let h = height.min(area.height.saturating_sub(2));
    Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    )
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;
    use crate::api::chats::{Chat, ChatMessage, IdentitySet, MessageBody, MessagePage, User};
    use crate::cache::MessageCache;
    use crate::testkit::OrDie;
    use cornichon::{ColorDepth, Density, ToastKind};

    fn message(id: &str, author: &str, minute: u32, text: &str) -> ChatMessage {
        ChatMessage {
            id: id.into(),
            created_at: jiff::civil::date(2026, 12, 9)
                .at(20, i8::try_from(minute).unwrap_or(0), 0, 0)
                .to_zoned_datetime(jiff::tz::TimeZone::UTC)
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
                content: Some(text.into()),
                content_type: Some("html".into()),
            }),
            ..ChatMessage::default()
        }
    }

    fn app() -> App {
        let mut cache = MessageCache::new();
        cache.set_chats(vec![
            Chat {
                id: "c".into(),
                topic: Some("Chaos".into()),
                conversation_type: Some("group".into()),
                ..Chat::default()
            },
            Chat {
                id: "d".into(),
                topic: Some("Marketing Folks".into()),
                ..Chat::default()
            },
        ]);
        cache.merge_latest(
            "c",
            MessagePage {
                messages: vec![
                    message("2", "Nick Campbell", 8, "<p>on it</p>"),
                    message(
                        "1",
                        "Steven Baker",
                        7,
                        "<p>can you look at the <b>IP</b>?</p>",
                    ),
                ],
                older: None,
            },
        );
        let mut app = App::new(cache);
        app.me = Some("Nick Campbell".into());
        app.me_name = Some("Nick Campbell".into());
        app.live = true;
        app
    }

    fn screen(app: &mut App, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("terminal");
        terminal.draw(|f| draw(f, app)).expect("draw");
        let buffer = terminal.backend().buffer().clone();
        (0..height)
            .map(|y| {
                (0..width)
                    .map(|x| buffer.cell((x, y)).map_or(" ", |c| c.symbol()).to_string())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn the_command_palette_lists_its_commands() {
        let mut a = app();
        a.motion = Motion::Off;
        let palette = crate::cornichon_menu::command_menu(&theme::BOOMSLANG);
        let Some(palette) = palette.ok() else {
            return;
        };
        a.overlay = Overlay::Commands(palette);
        let text = screen(&mut a, 120, 40);
        assert!(text.contains("/status"), "{text}");
        assert!(text.contains("your own presence"), "{text}");
    }

    #[test]
    fn the_browser_shows_the_files_of_the_folder() {
        let mut a = app();
        a.motion = Motion::Off;
        let dir = std::env::temp_dir().join(format!("boomslang-ui-{}", std::process::id()));
        std::fs::create_dir_all(&dir).or_die("a folder");
        std::fs::write(dir.join("notes.txt"), b"notes").or_die("a file");
        a.overlay = Overlay::Files(FileBrowser::new(&dir));
        let text = screen(&mut a, 120, 40);
        assert!(text.contains("notes.txt"), "{text}");
        assert!(text.contains("find:"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_files_that_go_with_the_message_are_shown() {
        let mut a = app();
        a.attachments.push(crate::tui::files::Attachment {
            name: "notes.txt".into(),
            path: std::path::PathBuf::from("/tmp/notes.txt"),
            size: 2048,
        });
        let text = screen(&mut a, 120, 40);
        assert!(text.contains("notes.txt"), "{text}");
        assert!(text.contains("2 KB"), "{text}");
    }

    #[test]
    fn the_message_under_the_cursor_is_marked_in_the_pane() {
        let mut app = app();
        app.focused = Some("1".into());
        let screen = screen(&mut app, 80, 24);
        assert!(screen.contains('▌'), "{screen}");
    }

    #[test]
    fn the_presence_is_where_the_header_puts_it() {
        let mut a = app();
        a.motion = Motion::Off;
        a.presence.insert("Nick Campbell".into(), "Away".into());
        let text = screen(&mut a, 120, 32);
        let row = text.lines().next().unwrap_or_default();
        // The row is counted in cells, not in bytes.
        let cell = |needle: &str| -> u16 {
            let at = row.find(needle).unwrap_or(0);
            u16::try_from(row[..at].chars().count()).unwrap_or(0)
        };
        assert!(
            a.presence_area
                .contains(Position::new(cell("Nick Campbell"), 0)),
            "{:?} does not hold the name",
            a.presence_area
        );
        // The state beside it is part of the same thing.
        assert!(
            a.presence_area.contains(Position::new(cell("Away"), 0)),
            "{:?} does not hold the state",
            a.presence_area
        );
    }

    #[test]
    fn the_status_picker_shows_the_states_and_the_message() {
        let mut a = app();
        a.motion = Motion::Off;
        a.presence.insert("Nick Campbell".into(), "Away".into());
        a.overlay = Overlay::Status(StatusPicker::new(Some("Away"), Some("heads down")));
        let text = screen(&mut a, 120, 32);
        assert!(text.contains("Your status"), "{text}");
        assert!(text.contains("Away"), "{text}");
        assert!(text.contains("heads down"), "{text}");
        assert!(text.contains("apply"), "{text}");
    }

    #[test]
    fn the_states_of_the_picker_are_where_they_were_drawn() {
        let mut a = app();
        a.motion = Motion::Off;
        a.overlay = Overlay::Status(StatusPicker::new(None, None));
        let text = screen(&mut a, 120, 32);
        let row = text
            .lines()
            .position(|line| line.contains("Available"))
            .unwrap_or(0);
        let at = u16::try_from(row).unwrap_or(0);
        assert!(
            a.status_rows
                .iter()
                .any(|(rect, name)| *name == "available" && rect.y == at),
            "{:?} does not hold the row of Available at {at}",
            a.status_rows
        );
    }

    #[test]
    fn the_whole_screen_draws_in_every_theme_and_mode() {
        for theme in theme::THEMES {
            for motion in [Motion::Full, Motion::Reduced, Motion::Off] {
                for density in [Density::Cozy, Density::Compact] {
                    for depth in [ColorDepth::TrueColor, ColorDepth::Ansi256] {
                        let mut a = app();
                        a.theme = theme;
                        a.motion = motion;
                        a.density = density;
                        a.depth = depth;
                        for (w, h) in [(120, 40), (60, 20), (20, 8)] {
                            let _ = screen(&mut a, w, h);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_conversation_and_chrome_are_on_screen() {
        let mut a = app();
        a.motion = Motion::Off;
        let text = screen(&mut a, 120, 32);
        assert!(text.contains("BOOMSLANG"), "{text}");
        assert!(text.contains("Chaos"), "{text}");
        assert!(text.contains("Steven Baker"), "{text}");
        assert!(text.contains("on it"), "{text}");
        assert!(text.contains("CHATS"), "{text}");
    }

    #[test]
    fn overlays_and_toasts_draw() {
        let mut a = app();
        a.motion = Motion::Off;
        a.overlay = Overlay::Help;
        a.toast(ToastKind::Message, "Steven Baker · Chaos", "can you look?");
        let text = screen(&mut a, 120, 40);
        assert!(text.contains("keys"), "{text}");
        assert!(text.contains("next unread"), "{text}");
    }

    #[test]
    fn channels_sit_under_their_team_heading() {
        let mut a = crate::tui::demo::workspace();
        a.motion = Motion::Off;
        a.focus = Focus::Chats;
        let text = screen(&mut a, 120, 60);
        assert!(text.contains("CHATS"), "{text}");
        assert!(text.contains("PLATFORM ENGINEERING"), "{text}");
        assert!(text.contains("General"), "{text}");
    }

    #[test]
    fn the_leave_question_draws() {
        let mut a = app();
        a.motion = Motion::Off;
        a.overlay = Overlay::Confirm(Confirm {
            title: "Leave Platform ops?".into(),
            detail: "You'll stop getting its messages.".into(),
            then: crate::tui::app::Confirmed::Leave("c".into()),
        });
        let text = screen(&mut a, 100, 30);
        assert!(text.contains("Leave Platform ops?"), "{text}");
        assert!(text.contains("yes"), "{text}");
    }

    #[test]
    fn the_splash_comes_first() {
        let mut a = app();
        a.motion = Motion::Reduced;
        a.open_splash();
        let text = screen(&mut a, 120, 40);
        // The wordmark is still decrypting at this instant; the status
        // line is there from the first frame.
        assert!(text.contains("chats ready"), "{text}");
        assert!(a.splash.is_some());
    }

    #[test]
    fn transitions_run_and_finish() {
        let mut a = app();
        a.motion = Motion::Reduced;
        a.cue(Cue::Reveal);
        a.cue(Cue::Theme);
        let _ = screen(&mut a, 100, 30);
        assert!(a.fx.is_running());
        a.last_frame = Instant::now()
            .checked_sub(std::time::Duration::from_secs(5))
            .unwrap_or_else(Instant::now);
        let _ = screen(&mut a, 100, 30);
        let _ = screen(&mut a, 100, 30);
        assert!(!a.fx.is_running());
    }

    #[test]
    fn a_link_keeps_the_row_it_is_drawn_on() {
        let mut cache = MessageCache::new();
        cache.set_chats(vec![Chat {
            id: "c".into(),
            topic: Some("Chaos".into()),
            ..Chat::default()
        }]);
        cache.merge_latest(
            "c",
            MessagePage {
                messages: vec![message(
                    "1",
                    "Steven Baker",
                    7,
                    r#"<p>see <a href="https://example.com">the doc</a></p>"#,
                )],
                older: None,
            },
        );
        let mut a = App::new(cache);
        a.motion = Motion::Off;
        let text = screen(&mut a, 120, 32);
        let link = a.links.first().cloned();
        assert_eq!(
            link.as_ref().map(|l| l.href.as_str()),
            Some("https://example.com"),
            "{:?}",
            a.links
        );
        // The row is where the link is drawn, so a click on it finds it.
        let rows: Vec<&str> = text.split('\n').collect();
        let row = link.map_or(0, |l| usize::from(l.row));
        assert!(
            rows.get(row).is_some_and(|r| r.contains("the doc")),
            "row {row} does not hold the link: {:?}",
            rows.get(row)
        );
    }
}
