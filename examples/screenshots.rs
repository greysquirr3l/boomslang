//! Render the interface to SVG, one file per theme plus the splash screen.
//!
//! ```text
//! cargo run --example screenshots [-- <output dir>]
//! ```
//!
//! Everything shown is a made-up demo workspace; nothing is fetched and
//! nothing is read from a real account. The images in the README come from
//! here, so they always match the code.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use boomslang::tui::app::App;
use boomslang::tui::theme::THEMES;
use cornichon::Motion;
use cornichon::Palette;
use cornichon::ToastKind;
use cornichon::domain::color::rgb;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};

const WIDTH: u16 = 132;
const HEIGHT: u16 = 40;
fn demo() -> App {
    let mut app = boomslang::tui::demo::workspace();
    app.motion = Motion::Reduced;
    app.compose
        .set("Rollback plan: snapshot, flip the flag, drain 🚀");
    app
}

fn hex(color: Color, fallback: &str) -> String {
    match color {
        Color::Reset => fallback.to_string(),
        other => {
            let (r, g, b) = rgb(other);
            format!("#{r:02x}{g:02x}{b:02x}")
        }
    }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The buffer as an SVG, one rect per background run and one text per
/// cell.
fn svg(buf: &Buffer, theme: &Palette) -> String {
    const CW: f32 = 9.0;
    const CH: f32 = 19.0;
    let bg_default = hex(theme.bg, "#101010");
    let fg_default = hex(theme.text, "#e0e0e0");
    let width = f32::from(buf.area.width) * CW;
    let height = f32::from(buf.area.height) * CH;
    let mut out = String::new();
    let _ = write!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}"><rect width="100%" height="100%" fill="{bg_default}"/><g font-family="'JetBrains Mono','SF Mono',Menlo,Consolas,monospace" font-size="15">"#
    );
    for y in 0..buf.area.height {
        let mut x = 0;
        while x < buf.area.width {
            let Some(cell) = buf.cell((x, y)) else {
                break;
            };
            let color = hex(cell.bg, &bg_default);
            let start = x;
            while buf
                .cell((x, y))
                .is_some_and(|c| hex(c.bg, &bg_default) == color)
            {
                x += 1;
            }
            if color != bg_default {
                let _ = write!(
                    out,
                    r#"<rect x="{}" y="{}" width="{}" height="{CH}" fill="{color}"/>"#,
                    f32::from(start) * CW,
                    f32::from(y) * CH,
                    f32::from(x - start).mul_add(CW, 0.5),
                );
            }
            let _ = cell;
        }
        for x in 0..buf.area.width {
            let Some(cell) = buf.cell((x, y)) else {
                continue;
            };
            let symbol = cell.symbol();
            if symbol.trim().is_empty() {
                continue;
            }
            let fill = hex(cell.fg, &fg_default);
            let weight = if cell.modifier.contains(Modifier::BOLD) {
                r#" font-weight="bold""#
            } else {
                ""
            };
            let style = if cell.modifier.contains(Modifier::ITALIC) {
                r#" font-style="italic""#
            } else {
                ""
            };
            let deco = if cell.modifier.contains(Modifier::UNDERLINED) {
                r#" text-decoration="underline""#
            } else if cell.modifier.contains(Modifier::CROSSED_OUT) {
                r#" text-decoration="line-through""#
            } else {
                ""
            };
            // Block elements are drawn as shapes so they tile without gaps.
            let px = f32::from(x) * CW;
            let py = f32::from(y) * CH;
            let block = match symbol {
                "█" => Some((0.0, 0.0, 1.0, 1.0)),
                "▄" => Some((0.0, 0.5, 1.0, 0.5)),
                "▀" => Some((0.0, 0.0, 1.0, 0.5)),
                "▌" => Some((0.0, 0.0, 0.5, 1.0)),
                "▐" => Some((0.5, 0.0, 0.5, 1.0)),
                "▗" => Some((0.5, 0.5, 0.5, 0.5)),
                "▖" => Some((0.0, 0.5, 0.5, 0.5)),
                "▝" => Some((0.5, 0.0, 0.5, 0.5)),
                "▘" => Some((0.0, 0.0, 0.5, 0.5)),
                _ => None,
            };
            if let Some((bx, by, bw, bh)) = block {
                let _ = write!(
                    out,
                    r#"<rect x="{}" y="{}" width="{}" height="{}" fill="{fill}"/>"#,
                    f32::mul_add(bx, CW, px),
                    f32::mul_add(by, CH, py),
                    f32::mul_add(bw, CW, 0.3),
                    f32::mul_add(bh, CH, 0.3)
                );
                continue;
            }
            let _ = write!(
                out,
                r#"<text x="{px}" y="{}" fill="{fill}"{weight}{style}{deco}>{}</text>"#,
                CH.mul_add(0.76, py),
                escape(symbol)
            );
        }
    }
    out.push_str("</g></svg>");
    out
}

fn render(app: &mut App) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(WIDTH, HEIGHT)).expect("a test terminal");
    terminal
        .draw(|frame| boomslang::tui::ui::draw(frame, app))
        .expect("a frame");
    terminal.backend().buffer().clone()
}

fn main() -> std::io::Result<()> {
    let dir = std::env::args()
        .nth(1)
        .map_or_else(|| PathBuf::from("docs/screenshots"), PathBuf::from);
    std::fs::create_dir_all(&dir)?;

    for theme in THEMES {
        let mut app = demo();
        app.theme = theme;
        // Let the clock run a little so gradients sit mid-flow.
        app.clock = Instant::now()
            .checked_sub(Duration::from_millis(1700))
            .unwrap_or_else(Instant::now);
        if theme.name == "boomslang" {
            app.toast(
                ToastKind::Message,
                "Ada Lovelace",
                "can you review my PR before lunch?",
            );
            // Past its slide-in, so it sits where it settles.
            if let Some(toast) = app.toasts.toasts_mut().last_mut() {
                toast.born = Instant::now()
                    .checked_sub(Duration::from_millis(1200))
                    .unwrap_or(toast.born);
            }
        }
        let buf = render(&mut app);
        let path = dir.join(format!("{}.svg", theme.name));
        std::fs::write(&path, svg(&buf, &theme))?;
        println!("wrote {}", path.display());
    }

    // The splash, mid-shimmer with the snake in view.
    let mut app = demo();
    app.motion = Motion::Full;
    app.splash = Instant::now().checked_sub(Duration::from_millis(3400));
    let buf = render(&mut app);
    let path = dir.join("splash.svg");
    std::fs::write(&path, svg(&buf, &app.theme))?;
    println!("wrote {}", path.display());

    // The help sheet over the main view.
    let mut app = demo();
    app.theme = THEMES[2];
    app.overlay = boomslang::tui::app::Overlay::Help;
    let buf = render(&mut app);
    let path = dir.join("help.svg");
    std::fs::write(&path, svg(&buf, &app.theme))?;
    println!("wrote {}", path.display());

    // A channel: the team's channels under the chats, a thread picked and
    // a reply on its way into it.
    let mut app = demo();
    if let Some(general) = app.chats().iter().position(|c| c.id == "ch-general") {
        app.select(general);
    }
    // A single frame would catch the chat-switch transition at its start,
    // with the pane still blank; show where it lands instead.
    app.cues.clear();
    app.selected_thread = Some("g2".into());
    app.reveal_thread = true;
    app.compose.set("Me too — I'll bring the projector");
    let buf = render(&mut app);
    let path = dir.join("channels.svg");
    std::fs::write(&path, svg(&buf, &app.theme))?;
    println!("wrote {}", path.display());
    Ok(())
}
