use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::Frame;

use crate::tui::app::{App, Focus, Overlay};

fn border(title: &str, focused: bool) -> Block<'static> {
    let border_style = if focused {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default().fg(Color::DarkGray)
    };
    Block::default()
        .borders(Borders::ALL)
        .border_style(border_style)
        .title(Span::styled(
            format!(" {title} "),
            Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD),
        ))
}

/// Draw the whole screen.
pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(5),
            Constraint::Length(3),
            Constraint::Length(1),
        ])
        .split(area);

    let mut rows = chunks.iter();
    let (Some(body_area), Some(compose_area), Some(status_area)) =
        (rows.next(), rows.next(), rows.next())
    else {
        return;
    };

    let body = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(30), Constraint::Min(20)])
        .split(*body_area);

    let mut columns = body.iter();
    let (Some(chats_area), Some(messages_area)) = (columns.next(), columns.next()) else {
        return;
    };

    draw_chats(frame, app, *chats_area);
    draw_messages(frame, app, *messages_area);
    draw_compose(frame, app, *compose_area);
    draw_status(frame, app, *status_area);

    match &app.overlay {
        Overlay::None => {}
        Overlay::Commands(menu) => {
            let area = centered(area, 70, 40);
            frame.render_widget(Clear, area);
            frame.render_widget(menu, area);
        }
        Overlay::ChatPicker(menu) => {
            let area = centered(area, 70, 60);
            frame.render_widget(Clear, area);
            frame.render_widget(menu, area);
        }
        Overlay::Shortcuts(modal) => {
            let area = centered(area, 80, 70);
            frame.render_widget(Clear, area);
            frame.render_widget(modal, area);
        }
    }
}

/// A rectangle in the middle of `area`.
fn centered(area: Rect, percent_x: u16, percent_y: u16) -> Rect {
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(area);

    let Some(middle) = vertical.get(1) else {
        return area;
    };
    let horizontal = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(*middle);

    horizontal.get(1).copied().unwrap_or(area)
}

fn draw_chats(frame: &mut Frame, app: &App, area: Rect) {
    let focused = app.focus == Focus::Chats;
    let items: Vec<ListItem> = app
        .chats
        .iter()
        .map(|chat| {
            let marker = if chat.conversation_type.as_deref() == Some("group") {
                "#"
            } else {
                "@"
            };
            ListItem::new(Line::from(vec![
                Span::styled(format!("{marker} "), Style::default().fg(Color::DarkGray)),
                Span::raw(chat.label()),
            ]))
        })
        .collect();

    let list = List::new(items).block(border("Chats", focused)).highlight_style(
        Style::default()
            .fg(Color::Black)
            .bg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    );

    let mut state = ListState::default();
    if !app.chats.is_empty() {
        state.select(Some(app.selected));
    }
    frame.render_stateful_widget(list, area, &mut state);
}

fn draw_messages(frame: &mut Frame, app: &App, area: Rect) {
    let focused = app.focus == Focus::Messages;
    let title = app.selected_chat().map_or_else(
        || "Messages".to_string(),
        |c| {
            format!(
                "{} — {}",
                c.label(),
                c.conversation_type.clone().unwrap_or_default()
            )
        },
    );

    let mut lines: Vec<Line> = Vec::new();
    if app.messages.is_empty() {
        lines.push(Line::from(Span::styled(
            "no messages yet",
            Style::default().fg(Color::DarkGray),
        )));
    }
    // Newest at the bottom, the way a chat reads.
    for message in app.messages.iter().rev() {
        let who = message.author();
        let when = message
            .created_at
            .map_or_else(String::new, |t| t.format("%H:%M").to_string());
        lines.push(Line::from(vec![
            Span::styled(
                format!("{who} "),
                Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!("{when} "), Style::default().fg(Color::DarkGray)),
            Span::raw(message.text()),
        ]));
    }

    let paragraph = Paragraph::new(lines)
        .block(border(&title, focused))
        .wrap(Wrap { trim: false });
    frame.render_widget(paragraph, area);
}

fn draw_compose(frame: &mut Frame, app: &App, area: Rect) {
    let focused = app.focus == Focus::Compose;
    let paragraph = Paragraph::new(app.compose.as_str())
        .block(border("Compose (Enter sends, Esc leaves)", focused))
        .wrap(Wrap { trim: false });
    frame.render_widget(paragraph, area);
}

fn draw_status(frame: &mut Frame, app: &mut App, area: Rect) {
    let columns = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(3), Constraint::Min(20)])
        .split(area);

    let mut iter = columns.iter();
    let (Some(spinner_area), Some(text_area)) = (iter.next(), iter.next()) else {
        return;
    };

    if app.busy {
        app.spinner.advance(std::time::Duration::from_millis(80));
        frame.render_widget(&app.spinner, *spinner_area);
    }

    let mut spans = Vec::new();
    if let Some(err) = &app.error {
        spans.push(Span::styled(
            format!("{err}  "),
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        ));
    }
    spans.push(Span::raw(app.status.clone()));
    if let Some(presence) = app.selected_presence() {
        spans.push(Span::styled(
            format!("  ·  {presence}"),
            Style::default().fg(Color::Green),
        ));
    }
    spans.push(Span::styled(
        "  ·  ? help  / commands  q quit",
        Style::default().fg(Color::DarkGray),
    ));

    frame.render_widget(Paragraph::new(Line::from(spans)), *text_area);
}
