//! The visual pieces that are about Teams rather than about looks:
//! presence, and how times read in the chat list.
//!
//! Everything general — gradients, avatars, the flowing border, motion —
//! comes from cornichon.

use chrono::{DateTime, Datelike, Local, Utc};
use cornichon::Palette;
use ratatui::style::Color;

/// The colour of a presence state.
pub fn presence_color(availability: &str, theme: &Palette) -> Color {
    let lower = availability.to_ascii_lowercase();
    if lower.starts_with("available") {
        theme.ok
    } else if lower.starts_with("busy") || lower.starts_with("donotdisturb") {
        theme.danger
    } else if lower.starts_with("away") || lower.starts_with("berightback") {
        theme.warn
    } else {
        theme.faint
    }
}

/// A presence glyph: filled when reachable, hollow when not.
pub fn presence_glyph(availability: &str) -> &'static str {
    let lower = availability.to_ascii_lowercase();
    if lower.starts_with("offline") || lower.starts_with("presenceunknown") {
        "○"
    } else if lower.starts_with("donotdisturb") {
        "⊖"
    } else {
        "●"
    }
}

/// When something happened, as briefly as the chat list wants it.
pub fn short_time(at: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let local = at.with_timezone(&Local);
    let local_now = now.with_timezone(&Local);
    let age = now.signed_duration_since(at);
    if age.num_seconds() < 60 {
        "now".to_string()
    } else if age.num_minutes() < 60 {
        format!("{}m", age.num_minutes())
    } else if local.date_naive() == local_now.date_naive() {
        local.format("%H:%M").to_string()
    } else if age.num_days() < 7 {
        local.format("%a").to_string()
    } else if local.year() == local_now.year() {
        local.format("%b %-d").to_string()
    } else {
        local.format("%b %Y").to_string()
    }
}

/// How long ago, for the sync indicator.
pub fn ago(seconds: u64) -> String {
    match seconds {
        0..=4 => "just now".to_string(),
        5..=59 => format!("{seconds}s ago"),
        60..=3599 => format!("{}m ago", seconds / 60),
        _ => format!("{}h ago", seconds / 3600),
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    #[test]
    fn short_times_shrink_with_age() {
        let now = Utc.with_ymd_and_hms(2026, 12, 10, 12, 0, 0).single().unwrap_or_default();
        assert_eq!(short_time(now, now), "now");
        assert_eq!(short_time(now - chrono::Duration::minutes(5), now), "5m");
        let long_ago = Utc.with_ymd_and_hms(2024, 3, 1, 12, 0, 0).single().unwrap_or_default();
        assert_eq!(short_time(long_ago, now), "Mar 2024");
    }

    #[test]
    fn presence_reads_at_a_glance() {
        let theme = crate::tui::theme::BOOMSLANG;
        assert_eq!(presence_color("Available", &theme), theme.ok);
        assert_eq!(presence_color("DoNotDisturb", &theme), theme.danger);
        assert_eq!(presence_glyph("Offline"), "○");
    }
}
