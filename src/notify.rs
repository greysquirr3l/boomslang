//! Notifications that leave the terminal.
//!
//! There are two ways out, and which one is used is a matter of
//! setting.
//!
//! The terminal can raise one itself, with an escape sequence that it
//! turns into a system notification: OSC 9, which iTerm2, WezTerm,
//! Ghostty, kitty and foot all answer to. Terminals that do not know
//! it — gnome-terminal, Alacritty, Konsole, xterm — ignore it.
//!
//! The desktop's own notification daemon can be asked instead, over
//! D-Bus. That is the freedesktop notification specification, so
//! GNOME, KDE Plasma, XFCE, Cinnamon and MATE all answer to the same
//! call, and so do the daemons that window managers use — dunst, mako,
//! swaync, waybar. One call covers every desktop and every window
//! manager, so there is no per-desktop work to do here.
//!
//! The daemon is asked first when it is one of the destinations, and
//! the terminal is the fallback: a notification that the daemon refuses
//! still goes out through the terminal rather than nowhere.

use std::io::Write;
use std::time::Duration;

/// The name the daemon shows the notification under.
const APP_NAME: &str = "boomslang";

/// How long the daemon has to answer before the notification is given
/// up on. A daemon that hangs must not hang the interface with it.
const DESKTOP_TIMEOUT: Duration = Duration::from_secs(2);

/// How many words of a title or a body are kept. Enough to say who
/// wrote and what they wrote, short enough to read at a glance.
const LIMIT: usize = 180;

/// Where a notification goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Channel {
    /// The desktop's daemon when it answers, the terminal otherwise.
    #[default]
    Auto,
    /// The terminal, as an escape sequence.
    Terminal,
    /// The desktop's notification daemon.
    Desktop,
    /// Both, so that a message arrives whichever way it is watched for.
    Both,
}

impl Channel {
    /// The channel a setting names, or nothing when it names none.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "terminal" => Some(Self::Terminal),
            "desktop" => Some(Self::Desktop),
            "both" => Some(Self::Both),
            _ => None,
        }
    }
}

/// What the environment says about where a notification can go.
///
/// The inputs are separated out from the environment, so that the
/// rules can be tested without touching the machine's real variables.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Environment {
    /// The session is remote. The bus on this machine belongs to the
    /// machine, not to the screen the person is looking at, so a
    /// notification sent to it would be seen by nobody.
    pub remote: bool,
}

impl Environment {
    /// The environment this process is running in.
    pub fn current() -> Self {
        Self {
            remote: ["SSH_CONNECTION", "SSH_TTY", "SSH_CLIENT"]
                .iter()
                .any(|name| std::env::var_os(name).is_some()),
        }
    }
}

/// The notifications boomslang raises, and where they go.
#[derive(Debug, Clone, Copy)]
pub struct Notifier {
    /// Whether notifications are wanted at all.
    enabled: bool,
    /// Where they were asked to go.
    channel: Channel,
    /// Whether the terminal is one of the destinations.
    terminal: bool,
    /// Whether the desktop's daemon is one of the destinations.
    desktop: bool,
}

impl Default for Notifier {
    fn default() -> Self {
        Self::new(true, Channel::Auto)
    }
}

impl Notifier {
    /// A notifier for a channel, in the environment this process is
    /// running in.
    pub fn new(enabled: bool, channel: Channel) -> Self {
        Self::in_environment(enabled, channel, Environment::current())
    }

    /// A notifier for a channel, in a known environment.
    pub fn in_environment(enabled: bool, channel: Channel, env: Environment) -> Self {
        let (terminal, desktop) = match channel {
            Channel::Terminal => (true, false),
            Channel::Desktop => (false, true),
            Channel::Both => (true, true),
            // The daemon answers for the screen in front of the person.
            // A remote session has a bus of its own, and nobody is
            // watching it, so the terminal is the way through.
            Channel::Auto if env.remote => (true, false),
            Channel::Auto => (false, true),
        };
        Self {
            enabled,
            channel,
            terminal,
            desktop,
        }
    }

    /// Whether notifications are wanted at all.
    pub const fn enabled(&self) -> bool {
        self.enabled
    }

    /// Where the notifications were asked to go.
    pub const fn channel(&self) -> Channel {
        self.channel
    }

    /// Raise a notification.
    ///
    /// The terminal is written to first when it is a destination, so
    /// that a notification on its way out is not held up by the daemon
    /// answering. When only the daemon was asked, the terminal is the
    /// fallback: a notification the daemon refuses still goes out
    /// rather than nowhere.
    pub fn send(&self, title: &str, body: &str) {
        if !self.enabled {
            return;
        }
        if self.terminal {
            terminal_notification(title, body);
        }
        if self.desktop && !desktop_notification(title, body) && !self.terminal {
            terminal_notification(title, body);
        }
    }
}

/// Raise a notification through the terminal.
///
/// OSC 9 is what iTerm2, WezTerm, Ghostty, kitty and foot turn into a
/// system notification. Inside tmux it is wrapped in a passthrough, so
/// that tmux hands it to the terminal outside rather than swallowing
/// it — which needs `set -g allow-passthrough on` in the tmux config.
fn terminal_notification(title: &str, body: &str) {
    let sequence = terminal_sequence(title, body, std::env::var_os("TMUX").is_some());
    let mut stdout = std::io::stdout();
    drop(stdout.write_all(sequence.as_bytes()));
    drop(stdout.flush());
}

/// The escape sequence that raises a notification through the terminal.
fn terminal_sequence(title: &str, body: &str, in_tmux: bool) -> String {
    let text = format!("{} — {}", clean(title), clean(body));
    if in_tmux {
        format!("\x1bPtmux;\x1b\x1b]9;{text}\x07\x1b\\")
    } else {
        format!("\x1b]9;{text}\x07")
    }
}

/// Raise a notification with the desktop's daemon.
///
/// The daemon is the freedesktop one, so GNOME, KDE Plasma, XFCE,
/// Cinnamon, MATE and the daemons that window managers use all answer
/// to the same call. True when it took the notification.
fn desktop_notification(title: &str, body: &str) -> bool {
    let mut note = notify_rust::Notification::new();
    note.appname(APP_NAME)
        .summary(&clean(title))
        .body(&clean(body));
    block_on(async move {
        match tokio::time::timeout(DESKTOP_TIMEOUT, note.show_async()).await {
            Ok(Ok(_)) => true,
            Ok(Err(_)) | Err(_) => false,
        }
    })
    .unwrap_or(false)
}

/// Run a future to completion from inside the interface's own task.
///
/// The daemon's answer is a round trip over D-Bus, and the interface
/// draws while it waits. Tokio's `block_in_place` hands the runtime's
/// other work to another worker thread for the length of the call, so
/// the wait holds up nothing else.
///
/// Nothing comes back when there is no runtime to wait in, or when
/// there is only one thread: a current-thread runtime has nowhere to
/// hand the other work off to, and blocking it would deadlock.
fn block_on<F: std::future::Future>(future: F) -> Option<F::Output> {
    let handle = tokio::runtime::Handle::try_current().ok()?;
    if handle.runtime_flavor() != tokio::runtime::RuntimeFlavor::MultiThread {
        return None;
    }
    Some(tokio::task::block_in_place(|| handle.block_on(future)))
}

/// The words of a title or a body, without the control characters that
/// could end an escape sequence early, and not too many of them.
fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(LIMIT)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_channel_is_read_from_its_name() {
        assert_eq!(Channel::parse("auto"), Some(Channel::Auto));
        assert_eq!(Channel::parse("terminal"), Some(Channel::Terminal));
        assert_eq!(Channel::parse("desktop"), Some(Channel::Desktop));
        assert_eq!(Channel::parse("both"), Some(Channel::Both));
        // The setting is written by hand, so it is forgiving about
        // case and about the spaces around it.
        assert_eq!(Channel::parse(" Terminal "), Some(Channel::Terminal));
        assert_eq!(Channel::parse("DESKTOP"), Some(Channel::Desktop));
    }

    #[test]
    fn a_setting_that_names_no_channel_is_none() {
        assert_eq!(Channel::parse(""), None);
        assert_eq!(Channel::parse("bell"), None);
        assert_eq!(Channel::parse("osascript"), None);
    }

    #[test]
    fn the_terminal_carries_the_notification() {
        let sequence = terminal_sequence("Grace Hopper", "on it", false);
        assert_eq!(sequence, "\x1b]9;Grace Hopper — on it\x07");
    }

    #[test]
    fn tmux_hands_the_sequence_on() {
        let sequence = terminal_sequence("Grace Hopper", "on it", true);
        assert_eq!(
            sequence,
            "\x1bPtmux;\x1b\x1b]9;Grace Hopper — on it\x07\x1b\\"
        );
    }

    #[test]
    fn the_sequence_cannot_be_ended_early() {
        // A message is somebody else's words, and a control character
        // in it would end the sequence and leave the terminal to
        // interpret whatever came next.
        let sequence = terminal_sequence("\x1b]9;pwned\x07", "hello\x1b[31m", false);
        // The escape and the bell are gone; what is left is text, and
        // the one escape that starts the sequence.
        assert_eq!(sequence, "\x1b]9;]9;pwned — hello[31m\x07");
        assert_eq!(sequence.matches('\x1b').count(), 1);
    }

    #[test]
    fn a_long_message_is_cut_short() {
        let body = "a".repeat(500);
        let sequence = terminal_sequence("boomslang", &body, false);
        assert!(
            sequence.len() < 250,
            "the sequence is {} long",
            sequence.len()
        );
    }

    #[test]
    fn the_terminal_is_the_way_through_a_remote_session() {
        let env = Environment { remote: true };
        let notifier = Notifier::in_environment(true, Channel::Auto, env);
        assert!(notifier.terminal);
        assert!(!notifier.desktop);
    }

    #[test]
    fn the_daemon_answers_for_a_local_session() {
        let env = Environment { remote: false };
        let notifier = Notifier::in_environment(true, Channel::Auto, env);
        assert!(!notifier.terminal);
        assert!(notifier.desktop);
    }

    #[test]
    fn a_channel_picks_its_own_destinations() {
        let env = Environment::default();
        let terminal = Notifier::in_environment(true, Channel::Terminal, env);
        assert!(terminal.terminal);
        assert!(!terminal.desktop);

        let desktop = Notifier::in_environment(true, Channel::Desktop, env);
        assert!(!desktop.terminal);
        assert!(desktop.desktop);

        let both = Notifier::in_environment(true, Channel::Both, env);
        assert!(both.terminal);
        assert!(both.desktop);
    }

    #[test]
    fn a_notifier_that_is_off_sends_nothing() {
        let notifier = Notifier::in_environment(false, Channel::Both, Environment::default());
        assert!(!notifier.enabled());
        // Nothing is written to the terminal, and nothing is asked of
        // the daemon: the check is the whole of it.
        notifier.send("boomslang", "on it");
    }

    #[test]
    fn the_channel_is_kept() {
        let notifier = Notifier::in_environment(true, Channel::Desktop, Environment::default());
        assert_eq!(notifier.channel(), Channel::Desktop);
    }

    /// The daemon takes a notification, when there is one on the bus.
    ///
    /// Run by hand: it needs a session bus with a notification daemon
    /// on it, which a build machine has no reason to have.
    ///
    /// The runtime is the multi-threaded one the interface runs on, for
    /// the same reason: the call waits for the daemon's answer, and a
    /// current-thread runtime has nowhere to wait in.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn the_daemon_takes_a_notification() {
        assert!(desktop_notification("boomslang", "on it"));
    }
}
