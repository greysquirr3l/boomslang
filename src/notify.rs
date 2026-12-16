//! Notifications that leave the terminal.
//!
//! There are two ways out, and which one is used is a matter of
//! setting.
//!
//! The desktop's own notification daemon can be asked, over D-Bus.
//! That is the freedesktop notification specification, so GNOME, KDE
//! Plasma, XFCE, Cinnamon and MATE all answer to the same call, and
//! so do the daemons that window managers use — dunst, mako, swaync,
//! waybar. One call covers every desktop and every window manager, so
//! there is no per-desktop work to do here.
//!
//! The terminal can raise one itself, with an escape sequence that it
//! turns into a system notification. There are three such sequences,
//! and no terminal that answers all of them, so the one to use is
//! worked out from the environment:
//!
//! - **OSC 9**, `ESC ] 9 ; text BEL`, which iTerm2, Ghostty, `WezTerm`
//!   and Contour answer to, and which kitty and foot answer to in
//!   their older form.
//! - **OSC 777**, `ESC ] 777 ; notify ; title ; body BEL`, which the
//!   terminals that ignore OSC 9 answer to: the ones built on VTE
//!   (gnome-terminal, Tilix, Terminator, xfce4-terminal), Windows
//!   Terminal, Konsole and rxvt.
//! - **OSC 99**, kitty's own, `ESC ] 99 ; metadata ; payload BEL`,
//!   which kitty and foot answer to. The title and the body travel as
//!   two chunks of one notification, and the payload is base64, so
//!   that nothing in it can be mistaken for the end of the sequence.
//!
//! The daemon is asked first when it is one of the destinations, and
//! the terminal is the fallback: a notification that the daemon refuses
//! still goes out through the terminal rather than nowhere.

use std::io::Write;
use std::sync::atomic::{AtomicU32, Ordering};
// The daemon path is the only one that waits, and it is a Linux thing.
#[cfg(target_os = "linux")]
use std::time::Duration;

use base64::Engine as _;

/// The name the daemon shows the notification under.
#[cfg(target_os = "linux")]
const APP_NAME: &str = "boomslang";

/// How long the daemon has to answer before the notification is given
/// up on. A daemon that hangs must not hang the interface with it.
#[cfg(target_os = "linux")]
const DESKTOP_TIMEOUT: Duration = Duration::from_secs(2);

/// How many words of a title or a body are kept. Enough to say who
/// wrote and what they wrote, short enough to read at a glance.
const LIMIT: usize = 180;

/// The id of the next notification, so that kitty can tell one
/// notification from the next.
static NEXT_ID: AtomicU32 = AtomicU32::new(1);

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
    /// Both.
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

/// The escape sequence a terminal is asked with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Protocol {
    /// The one the terminal is known to answer to.
    #[default]
    Auto,
    /// OSC 9: `ESC ] 9 ; text BEL`.
    Osc9,
    /// OSC 777: `ESC ] 777 ; notify ; title ; body BEL`.
    Osc777,
    /// OSC 99, kitty's own: `ESC ] 99 ; metadata ; payload BEL`.
    Osc99,
}

impl Protocol {
    /// The protocol a setting names, or nothing when it names none.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "osc9" | "9" => Some(Self::Osc9),
            "osc777" | "777" => Some(Self::Osc777),
            "osc99" | "99" => Some(Self::Osc99),
            _ => None,
        }
    }

    /// The sequence to use: the one asked for, or the one the terminal
    /// is known to answer to.
    #[must_use]
    pub fn resolve(self, env: &Environment) -> Self {
        match self {
            Self::Auto => env.protocol(),
            other => other,
        }
    }
}

/// What the environment says about the terminal and the session.
///
/// The inputs are separated out from the environment, so that the
/// rules can be tested without touching the machine's real variables.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Environment {
    /// The session is remote. The bus on this machine belongs to the
    /// machine, not to the screen the person is looking at, so a
    /// notification sent to it would be seen by nobody.
    pub remote: bool,
    /// `TERM`: what the terminal calls itself.
    pub term: String,
    /// `TERM_PROGRAM`: what the terminal calls itself, again.
    pub term_program: String,
    /// `WT_SESSION`, set by Windows Terminal.
    pub windows_terminal: bool,
    /// `VTE_VERSION`, set by the terminals built on VTE.
    pub vte: bool,
}

impl Environment {
    /// The environment this process is running in.
    pub fn current() -> Self {
        let var = |name: &str| {
            std::env::var(name)
                .ok()
                .filter(|value| !value.is_empty())
                .unwrap_or_default()
        };
        Self {
            remote: ["SSH_CONNECTION", "SSH_TTY", "SSH_CLIENT"]
                .iter()
                .any(|name| std::env::var_os(name).is_some()),
            term: var("TERM"),
            term_program: var("TERM_PROGRAM"),
            windows_terminal: std::env::var_os("WT_SESSION").is_some(),
            vte: std::env::var_os("VTE_VERSION").is_some(),
        }
    }

    /// The sequence this terminal answers to.
    ///
    /// The terminals with a protocol of their own get it, and the ones
    /// that ignore OSC 9 get OSC 777. Everything else gets OSC 9, the
    /// most widely answered of the three.
    pub fn protocol(&self) -> Protocol {
        if self.mentions("kitty") || self.mentions("foot") {
            return Protocol::Osc99;
        }
        if self.vte
            || self.windows_terminal
            || self.mentions("rxvt")
            || self.mentions("konsole")
            || self.mentions("warp")
        {
            return Protocol::Osc777;
        }
        Protocol::Osc9
    }

    /// Whether the terminal names itself with this word.
    fn mentions(&self, word: &str) -> bool {
        let word = word.to_ascii_lowercase();
        self.term.to_ascii_lowercase().contains(&word)
            || self.term_program.to_ascii_lowercase().contains(&word)
    }
}

/// The multiplexer the terminal sits inside, when it sits inside one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Multiplexer {
    /// None: the terminal is the one that is drawing.
    #[default]
    None,
    /// tmux.
    Tmux,
    /// GNU screen.
    Screen,
}

impl Multiplexer {
    /// The multiplexer this process is running inside, if any.
    pub fn current() -> Self {
        let in_tmux = std::env::var_os("TMUX").is_some()
            || std::env::var("TERM").is_ok_and(|term| term.starts_with("tmux"));
        if in_tmux {
            Self::Tmux
        } else if std::env::var_os("STY").is_some() {
            Self::Screen
        } else {
            Self::None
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
    /// The sequence the terminal is asked with.
    protocol: Protocol,
    /// Whether the terminal is one of the destinations.
    terminal: bool,
    /// Whether the desktop's daemon is one of the destinations.
    desktop: bool,
}

impl Default for Notifier {
    fn default() -> Self {
        Self::new(true, Channel::Auto, Protocol::Auto)
    }
}

impl Notifier {
    /// A notifier for a channel, in the environment this process is
    /// running in.
    pub fn new(enabled: bool, channel: Channel, protocol: Protocol) -> Self {
        let env = Environment::current();
        Self::in_environment(enabled, channel, protocol, &env)
    }

    /// A notifier for a channel, in a known environment.
    pub fn in_environment(
        enabled: bool,
        channel: Channel,
        protocol: Protocol,
        env: &Environment,
    ) -> Self {
        let (terminal, desktop) = match channel {
            Channel::Terminal => (true, false),
            Channel::Desktop => (false, true),
            Channel::Both => (true, true),
            // The daemon answers for the screen in front of the person.
            // A remote session has a bus of its own, and nobody is
            // watching it, so the terminal is the way through.
            Channel::Auto => {
                if env.remote {
                    (true, false)
                } else {
                    (false, true)
                }
            }
        };
        Self {
            enabled,
            channel,
            protocol: protocol.resolve(env),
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

    /// The sequence the terminal is asked with.
    pub const fn protocol(&self) -> Protocol {
        self.protocol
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
            terminal_notification(self.protocol, title, body);
        }
        if self.desktop && !desktop_notification(title, body) && !self.terminal {
            terminal_notification(self.protocol, title, body);
        }
    }
}

/// Raise a notification through the terminal.
fn terminal_notification(protocol: Protocol, title: &str, body: &str) {
    let sequence = terminal_sequence(protocol, title, body);
    let mut stdout = std::io::stdout();
    drop(stdout.write_all(wrap(&sequence, Multiplexer::current()).as_bytes()));
    drop(stdout.flush());
}

/// The escape sequence that raises a notification through the terminal.
fn terminal_sequence(protocol: Protocol, title: &str, body: &str) -> String {
    match protocol {
        // OSC 9 carries one piece of text, so the title and the body
        // are joined into it.
        Protocol::Osc9 | Protocol::Auto => {
            format!("\x1b]9;{} — {}\x07", clean(title), clean(body))
        }
        // OSC 777 carries a title and a body as separate fields, and a
        // semicolon in either would break the fields apart.
        Protocol::Osc777 => {
            format!("\x1b]777;notify;{};{}\x07", field(title), field(body))
        }
        // OSC 99 carries a title and a body as two chunks of one
        // notification, base64 so that nothing in them can be mistaken
        // for the end of the sequence.
        Protocol::Osc99 => osc99(title, body),
    }
}

/// The kitty sequence, which carries a title and a body as two chunks
/// of one notification.
///
/// The chunks share an id, and the last one says the notification is
/// done, so the terminal puts the two together and shows them.
fn osc99(title: &str, body: &str) -> String {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let engine = base64::engine::general_purpose::STANDARD;
    let title = clean(title);
    let head = if title.is_empty() {
        String::new()
    } else {
        format!(
            "\x1b]99;i={id}:p=title:e=1:d=0;{}\x07",
            engine.encode(title)
        )
    };
    format!(
        "{head}\x1b]99;i={id}:p=body:e=1:d=1;{}\x07",
        engine.encode(clean(body))
    )
}

/// Wrap a sequence so that a multiplexer hands it to the terminal
/// outside.
///
/// tmux and screen swallow the escape sequences they do not know, so
/// the sequence goes inside a passthrough with its escapes doubled.
/// tmux only passes it on when `set -g allow-passthrough on` is in
/// its config.
fn wrap(sequence: &str, multiplexer: Multiplexer) -> String {
    let prefix = match multiplexer {
        Multiplexer::None => return sequence.to_string(),
        Multiplexer::Tmux => "\x1bPtmux;",
        Multiplexer::Screen => "\x1bP",
    };
    let mut wrapped = String::with_capacity(sequence.len() + 16);
    wrapped.push_str(prefix);
    for c in sequence.chars() {
        if c == '\x1b' {
            wrapped.push('\x1b');
        }
        wrapped.push(c);
    }
    wrapped.push_str("\x1b\\");
    wrapped
}

/// Raise a notification with the desktop's daemon.
///
/// The daemon is the freedesktop one, so GNOME, KDE Plasma, XFCE,
/// Cinnamon, MATE and the daemons that window managers use all answer
/// to the same call. True when it took the notification.
#[cfg(target_os = "linux")]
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

/// There is no freedesktop daemon outside Linux.
///
/// On macOS the crate offers a preview call, behind a feature of its
/// own, and the daemon it would ask is not the one this speaks to.
/// Windows has no session bus to ask either. So there is nothing to
/// ask, and the terminal — which the caller falls back to when the
/// daemon refuses — is the way out.
#[cfg(not(target_os = "linux"))]
fn desktop_notification(_title: &str, _body: &str) -> bool {
    false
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
#[cfg(target_os = "linux")]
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

/// The words of a field, without the semicolons that would break the
/// field apart.
fn field(text: &str) -> String {
    clean(text).replace(';', " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::testkit::OrDie;

    fn env() -> Environment {
        Environment::default()
    }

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
    fn a_protocol_is_read_from_its_name() {
        assert_eq!(Protocol::parse("auto"), Some(Protocol::Auto));
        assert_eq!(Protocol::parse("osc9"), Some(Protocol::Osc9));
        assert_eq!(Protocol::parse("OSC777"), Some(Protocol::Osc777));
        assert_eq!(Protocol::parse("osc99"), Some(Protocol::Osc99));
        assert_eq!(Protocol::parse("777"), Some(Protocol::Osc777));
        assert_eq!(Protocol::parse("bell"), None);
    }

    #[test]
    fn the_terminals_with_a_protocol_of_their_own_get_it() {
        let kitty = Environment {
            term: "xterm-kitty".into(),
            term_program: "kitty".into(),
            ..env()
        };
        assert_eq!(kitty.protocol(), Protocol::Osc99);

        let foot = Environment {
            term: "foot".into(),
            ..env()
        };
        assert_eq!(foot.protocol(), Protocol::Osc99);
    }

    #[test]
    fn the_terminals_that_ignore_osc9_get_osc777() {
        let vte = Environment { vte: true, ..env() };
        assert_eq!(vte.protocol(), Protocol::Osc777);

        let windows = Environment {
            windows_terminal: true,
            term_program: "Windows_Terminal".into(),
            ..env()
        };
        assert_eq!(windows.protocol(), Protocol::Osc777);

        let rxvt = Environment {
            term: "rxvt-unicode-256color".into(),
            ..env()
        };
        assert_eq!(rxvt.protocol(), Protocol::Osc777);

        let konsole = Environment {
            term: "konsole-256color".into(),
            ..env()
        };
        assert_eq!(konsole.protocol(), Protocol::Osc777);
    }

    #[test]
    fn everything_else_gets_osc9() {
        let iterm = Environment {
            term_program: "iTerm.app".into(),
            ..env()
        };
        assert_eq!(iterm.protocol(), Protocol::Osc9);

        let ghostty = Environment {
            term_program: "ghostty".into(),
            ..env()
        };
        assert_eq!(ghostty.protocol(), Protocol::Osc9);

        let unknown = Environment {
            term: "xterm-256color".into(),
            ..env()
        };
        assert_eq!(unknown.protocol(), Protocol::Osc9);
    }

    #[test]
    fn a_protocol_asked_for_is_not_second_guessed() {
        let windows = Environment {
            windows_terminal: true,
            ..env()
        };
        assert_eq!(
            Protocol::Osc9.resolve(&windows),
            Protocol::Osc9,
            "the setting wins over the guess"
        );
        assert_eq!(Protocol::Auto.resolve(&windows), Protocol::Osc777);
    }

    #[test]
    fn the_terminal_carries_the_notification() {
        let sequence = terminal_sequence(Protocol::Osc9, "Grace Hopper", "on it");
        assert_eq!(sequence, "\x1b]9;Grace Hopper — on it\x07");
    }

    #[test]
    fn osc777_carries_a_title_and_a_body() {
        let sequence = terminal_sequence(Protocol::Osc777, "Grace Hopper", "on it");
        assert_eq!(sequence, "\x1b]777;notify;Grace Hopper;on it\x07");
    }

    #[test]
    fn osc777_does_not_let_a_semicolon_break_the_fields() {
        let sequence = terminal_sequence(Protocol::Osc777, "Grace; Hopper", "on it; will do");
        assert_eq!(sequence, "\x1b]777;notify;Grace  Hopper;on it  will do\x07");
    }

    #[test]
    fn osc99_carries_the_title_and_the_body_as_two_chunks() {
        let sequence = terminal_sequence(Protocol::Osc99, "Grace Hopper", "on it");
        let chunks: Vec<&str> = sequence.split('\x07').filter(|c| !c.is_empty()).collect();
        assert_eq!(chunks.len(), 2, "the sequence is {sequence:?}");

        let title = chunks.first().copied().or_die("a title chunk");
        let body = chunks.get(1).copied().or_die("a body chunk");
        // The two chunks share an id, and the last one says the
        // notification is done.
        let id = title
            .split("i=")
            .nth(1)
            .and_then(|rest| rest.split(':').next())
            .or_die("an id in the title chunk")
            .to_string();
        assert!(title.contains(&format!("i={id}:p=title:e=1:d=0;")));
        assert!(body.contains(&format!("i={id}:p=body:e=1:d=1;")));

        let payload = body
            .rsplit(';')
            .next()
            .or_die("a payload in the body chunk");
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(payload)
            .or_die("the payload is base64");
        assert_eq!(
            String::from_utf8(decoded).or_die("the payload is text"),
            "on it"
        );
    }

    #[test]
    fn osc99_leaves_a_semicolon_alone() {
        let sequence = terminal_sequence(Protocol::Osc99, "Grace Hopper", "on it; will do");
        let payload = sequence
            .rsplit(';')
            .next()
            .or_die("a payload in the sequence")
            .trim_end_matches('\x07');
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(payload)
            .or_die("the payload is base64");
        assert_eq!(
            String::from_utf8(decoded).or_die("the payload is text"),
            "on it; will do"
        );
    }

    #[test]
    fn the_sequence_cannot_be_ended_early() {
        // A message is somebody else's words, and a control character
        // in it would end the sequence and leave the terminal to
        // interpret whatever came next.
        let sequence = terminal_sequence(Protocol::Osc9, "\x1b]9;pwned\x07", "hello\x1b[31m");
        assert_eq!(sequence, "\x1b]9;]9;pwned — hello[31m\x07");
        assert_eq!(sequence.matches('\x1b').count(), 1);
    }

    #[test]
    fn a_long_message_is_cut_short() {
        let body = "a".repeat(500);
        let sequence = terminal_sequence(Protocol::Osc9, "boomslang", &body);
        assert!(
            sequence.len() < 250,
            "the sequence is {} long",
            sequence.len()
        );
    }

    #[test]
    fn tmux_hands_the_sequence_on() {
        let sequence = terminal_sequence(Protocol::Osc9, "Grace Hopper", "on it");
        assert_eq!(
            wrap(&sequence, Multiplexer::Tmux),
            "\x1bPtmux;\x1b\x1b]9;Grace Hopper — on it\x07\x1b\\"
        );
    }

    #[test]
    fn screen_hands_the_sequence_on() {
        let sequence = terminal_sequence(Protocol::Osc9, "Grace Hopper", "on it");
        assert_eq!(
            wrap(&sequence, Multiplexer::Screen),
            "\x1bP\x1b\x1b]9;Grace Hopper — on it\x07\x1b\\"
        );
    }

    #[test]
    fn every_escape_in_the_sequence_is_doubled_for_the_multiplexer() {
        // The kitty sequence is two escape sequences, and both have to
        // survive the passthrough.
        let sequence = terminal_sequence(Protocol::Osc99, "Grace Hopper", "on it");
        let wrapped = wrap(&sequence, Multiplexer::Tmux);
        assert_eq!(wrapped.matches("\x1b]99;").count(), 2);
        assert!(wrapped.starts_with("\x1bPtmux;"));
        assert!(wrapped.ends_with("\x1b\\"));
    }

    #[test]
    fn nothing_wrapped_is_the_sequence_itself() {
        let sequence = terminal_sequence(Protocol::Osc9, "Grace Hopper", "on it");
        assert_eq!(wrap(&sequence, Multiplexer::None), sequence);
    }

    #[test]
    fn the_terminal_is_the_way_through_a_remote_session() {
        let remote = Environment {
            remote: true,
            ..env()
        };
        let notifier = Notifier::in_environment(true, Channel::Auto, Protocol::Auto, &remote);
        assert!(notifier.terminal);
        assert!(!notifier.desktop);
    }

    #[test]
    fn the_daemon_answers_for_a_local_session() {
        let notifier =
            Notifier::in_environment(true, Channel::Auto, Protocol::Auto, &Environment::default());
        assert!(!notifier.terminal);
        assert!(notifier.desktop);
    }

    #[test]
    fn a_channel_picks_its_own_destinations() {
        let terminal = Notifier::in_environment(true, Channel::Terminal, Protocol::Auto, &env());
        assert!(terminal.terminal);
        assert!(!terminal.desktop);

        let desktop = Notifier::in_environment(true, Channel::Desktop, Protocol::Auto, &env());
        assert!(!desktop.terminal);
        assert!(desktop.desktop);

        let both = Notifier::in_environment(true, Channel::Both, Protocol::Auto, &env());
        assert!(both.terminal);
        assert!(both.desktop);
    }

    #[test]
    fn the_notifier_keeps_the_protocol_it_resolved() {
        let windows = Environment {
            windows_terminal: true,
            ..env()
        };
        let notifier = Notifier::in_environment(true, Channel::Terminal, Protocol::Auto, &windows);
        assert_eq!(notifier.protocol(), Protocol::Osc777);
    }

    #[test]
    fn a_notifier_that_is_off_sends_nothing() {
        let env = Environment::default();
        let notifier = Notifier::in_environment(false, Channel::Both, Protocol::Auto, &env);
        assert!(!notifier.enabled());
        // Nothing is written to the terminal, and nothing is asked of
        // the daemon: the check is the whole of it.
        notifier.send("boomslang", "on it");
    }

    #[test]
    fn the_channel_is_kept() {
        let notifier = Notifier::in_environment(
            true,
            Channel::Desktop,
            Protocol::Auto,
            &Environment::default(),
        );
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
    #[ignore = "it needs a session bus with a notification daemon on it"]
    async fn the_daemon_takes_a_notification() {
        assert!(desktop_notification("boomslang", "on it"));
    }
}
