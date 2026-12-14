//! The visual pieces that are about Teams rather than about looks:
//! presence, and how times read in the chat list.
//!
//! Everything general — gradients, avatars, the flowing border, motion —
//! comes from cornichon.

use jiff::{Timestamp, ZonedDateTime, tz::TimeZone};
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
pub fn short_time(at: Timestamp, now: Timestamp) -> String {
    let local = at.to_zoned_datetime(TimeZone::system());
    let local_now = now.to_zoned_datetime(TimeZone::system());
    let age = now - at;
    if age.as_secs() < 60 {
        "now".to_string()
    } else if age.as_secs() / 60 < 60 {
        format!("{}m", age.as_secs() / 60)
    } else if local.date() == local_now.date() {
        local_clock(&local, "%H:%M")
    } else if age.as_secs() / 86_400 < 7 {
        local_clock(&local, "%a")
    } else if local.year() == local_now.year() {
        local_clock(&local, "%b %-d")
    } else {
        local_clock(&local, "%b %Y")
    }
}

/// A moment as the local clock writes it.
///
/// The format is the one strftime speaks: the hour and the minute, the
/// name of the weekday, the month and the day, and so on.
pub fn local_time(at: Timestamp, format: &str) -> String {
    local_clock(&at.to_zoned_datetime(TimeZone::system()), format)
}

/// The same, for a moment already placed in the local zone.
fn local_clock(at: &ZonedDateTime, format: &str) -> String {
    jiff::fmt::strtime::format(format, at).unwrap_or_else(|_| at.to_string())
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
    use jiff::{civil, SignedDuration};

    use super::*;

    #[test]
    fn short_times_shrink_with_age() {
        let now = civil::date(2026, 12, 10)
            .at(12, 0, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .map_or_else(|_| Timestamp::UNIX_EPOCH, |z| z.timestamp());
        assert_eq!(short_time(now, now), "now");
        assert_eq!(short_time(now - SignedDuration::from_secs(300), now), "5m");
        let long_ago = civil::date(2024, 3, 1)
            .at(12, 0, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .map_or_else(|_| Timestamp::UNIX_EPOCH, |z| z.timestamp());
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
