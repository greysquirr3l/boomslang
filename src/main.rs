//! boomslang — a terminal UI Microsoft Teams client.

use std::collections::{HashMap, HashSet};
use std::io::Stdout;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use clap::{Parser, Subcommand};
use crossterm::event::{
    self, DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
    EnableFocusChange, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers,
    KeyboardEnhancementFlags, MouseButton, MouseEvent, MouseEventKind, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, SetTitle, disable_raw_mode, enable_raw_mode,
};
use jiff::Timestamp;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::Position;
use tokio::sync::mpsc;

use boomslang::api::calls::Call;
use boomslang::api::channels::ChannelRef;
use boomslang::api::chats::{
    Chat, ChatMessage, DeltaRound, MessagePage, OutgoingMessage, Profile, UserIdentity, Viewpoint,
};
use boomslang::api::files::Upload;
use boomslang::api::presence::{self, UserPresence};
use boomslang::auth::SessionStore;
use boomslang::auth::authorization_code::open_in_browser;
use boomslang::auth::source::AccessToken;
use boomslang::cache::{MessageCache, Older};
use boomslang::config::Config;
use boomslang::cornichon_menu::{chat_picker, command_menu};
use boomslang::images::{PictureStyle, Pictures, Thumb};
use boomslang::mentions::DraftMention;
use boomslang::notify::{Channel, Notifier, Protocol};
use boomslang::teams::TeamsClient;
use boomslang::tui::app::{App, Confirm, Confirmed, Cue, Focus, Overlay};
use boomslang::tui::files::{Attachment, BrowserAction, FileBrowser};
use boomslang::tui::mentions::{Candidate, MentionAction, MentionPicker};
use boomslang::tui::reactions::{ReactionAction, ReactionPicker};
use boomslang::tui::sidebar::SidebarHit;
use boomslang::tui::status::{StatusAction, StatusPicker};
use boomslang::tui::theme;
use cornichon::domain::text::truncate;
use cornichon::{ColorDepth, Density, EditorAction, MONO, Motion, ToastKind};

#[derive(Parser, Debug)]
#[command(
    name = "boomslang",
    version,
    about = "A terminal UI Microsoft Teams client"
)]
struct Cli {
    /// Path to the config file (default: the platform config directory).
    #[arg(long, global = true)]
    config: Option<PathBuf>,

    /// Azure AD application (client) id to sign in with.
    #[arg(long, global = true)]
    client_id: Option<String>,

    /// Tenant id, or common / organizations / consumers.
    #[arg(long, global = true)]
    tenant: Option<String>,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand, Debug, Default)]
enum Command {
    /// Sign in.
    Login {
        /// Use the device-code flow instead of the browser.
        ///
        /// The browser flow is the default because a tenant can refuse the
        /// device-code flow outright, and it is the flow a native client
        /// is expected to use.
        #[arg(long)]
        device_code: bool,
    },
    /// Forget the cached token.
    Logout,
    /// List the signed-in user's chats.
    Chats,
    /// Show the messages in a chat.
    Messages { chat_id: String },
    /// Send a message to a chat.
    Send { chat_id: String, text: String },
    /// Show presence, or set your own.
    Presence {
        /// The user ids to ask about; your own when none are named.
        user_ids: Vec<String>,
        /// Set your own availability: available, busy, away, donotdisturb, ...
        #[arg(long, value_name = "STATE")]
        set: Option<String>,
        /// Set your own status message, the line under your name.
        #[arg(long, value_name = "TEXT")]
        status: Option<String>,
        /// Take your own status message back.
        #[arg(long)]
        clear_status: bool,
        /// How long it lasts: 30m, 8h, 1d.
        #[arg(long = "for", value_name = "SPAN")]
        for_: Option<String>,
    },
    /// Find the people who match a search.
    People {
        /// What to look for.
        query: String,
    },
    /// Find the messages that match a search, in every chat.
    Search {
        /// What to look for.
        query: String,
    },
    /// List the files a message carries.
    Files {
        /// The chat the message is in.
        chat_id: String,
        /// The message that carries the files.
        message_id: String,
    },
    /// Fetch the files a message carries, and save them.
    Download {
        /// The chat the message is in.
        chat_id: String,
        /// The message that carries the files.
        message_id: String,
        /// Where to put them. The current directory, when it is not named.
        #[arg(default_value = ".")]
        into: PathBuf,
    },
    /// Show the meetings of the next few days.
    Calendar {
        /// How many days to look ahead.
        #[arg(long, default_value_t = 1)]
        days: u64,
    },
    /// Put a file in a chat.
    Upload {
        /// The chat to put it in.
        chat_id: String,
        /// The files to send.
        files: Vec<PathBuf>,
    },
    /// React to a message, with the reaction as the character itself.
    React {
        chat_id: String,
        message_id: String,
        reaction: String,
    },
    /// Take a reaction back.
    Unreact {
        chat_id: String,
        message_id: String,
        reaction: String,
    },
    /// Delete a message of your own.
    Delete { chat_id: String, message_id: String },
    /// Bring a deleted message back.
    Undelete { chat_id: String, message_id: String },
    /// Reply, quoting a message.
    Quote {
        chat_id: String,
        message_id: String,
        text: String,
    },
    /// Start a chat with several people.
    Group { user_ids: Vec<String> },
    /// Show the effective configuration.
    Config {
        /// Write a starter config file to the config path.
        #[arg(long)]
        init: bool,
    },
    /// Place, inspect or end a call.
    Call {
        /// The user id to call.
        user_id: Option<String>,
        /// Report the state of an existing call id.
        #[arg(long)]
        state: Option<String>,
        /// Hang up on an existing call id.
        #[arg(long)]
        terminate: Option<String>,
        /// Answer an incoming call id.
        #[arg(long)]
        answer: Option<String>,
        /// Mute yourself on a call id.
        #[arg(long)]
        mute: Option<String>,
        /// Unmute yourself on a call id.
        #[arg(long)]
        unmute: Option<String>,
    },
    /// Start the terminal UI (default).
    #[default]
    Tui,
    /// Try the interface offline with a made-up workspace. No sign-in,
    /// no network; people in it reply on their own.
    Demo,
}

/// Events the background tasks push into the UI loop.
enum AppEvent {
    Me(Profile),
    Chats(Vec<Chat>),
    /// The newest page of a chat.
    Messages(String, MessagePage),
    MessagesFailed(String, String),
    /// A page of a chat's older history.
    Older(String, MessagePage),
    OlderFailed(String, String),
    /// An outbox entry made it; the message as Graph stored it.
    Sent(u64, String, Box<ChatMessage>),
    /// An outbox entry did not make it.
    SendFailed(u64, String),
    Presence(Vec<UserPresence>),
    /// The signed-in person's status was set, or could not be.
    Status {
        /// What was being set, for the toast.
        label: String,
        /// The status message, when one was set.
        message: Option<String>,
        /// The presence Graph reports, when it was asked for.
        presence: Option<UserPresence>,
        /// What went wrong, when something did.
        error: Option<String>,
    },
    Call(Call),
    /// Every channel of the signed-in person's teams, as list entries.
    Channels(Vec<Chat>),
    /// Hiding (`true`) or showing a chat did not take; undo it here.
    HideFailed(String, bool, String),
    /// The signed-in person is no longer in this chat.
    Left(String),
    /// A reaction was left on a message, or taken back.
    Reacted(String, String, String, bool),
    /// A message was deleted.
    Deleted(String, String),
    /// A chat was made, and the first message is in it.
    ChatCreated(Box<Chat>, Box<ChatMessage>),
    /// The chat could not be made, or its first message could not be
    /// sent. The words go back into the compose box.
    NewChatFailed(String, String, Vec<Attachment>),
    /// A picture finished downloading.
    Image(String, Thumb, Option<String>),
    /// A picture could not be fetched.
    ImageFailed(String),
    /// The messages that changed in every chat.
    Delta(DeltaRound),
    /// The delta query was refused; the chat's own page is fetched now.
    ///
    /// The string is what the service said, so the reason is not lost
    /// behind a summary of it.
    DeltaRefused(String),
    /// The service asked us to slow down.
    ///
    /// `after` is how long to wait before talking to it again, and
    /// `chat_id` is the chat whose fetch was cut short, when there was
    /// one.
    Throttled {
        /// How long the service asked us to wait.
        after: Duration,
        /// What the service said.
        message: String,
        /// The chat that was being fetched.
        chat_id: Option<String>,
    },
    Failed(String),
}

/// What a keystroke asked the application to do.
#[derive(Debug)]
enum Action {
    Send(String),
    Refresh,
    /// The chat selection moved; fetch it once it settles.
    SelectionMoved,
    /// Fetch the selected chat's older history.
    LoadOlder,
    OpenChat(String),
    Logout,
    Call(String),
    Help,
    Search,
    NextUnread,
    /// The named theme, or the next one.
    Theme(Option<String>),
    /// The named motion level, or the next one.
    Motion(Option<String>),
    Density,
    OpenLink,
    /// Hand the mouse back to the terminal, or take it again.
    ToggleMouse,
    /// Pin the selected chat to the top of the list, or unpin it.
    TogglePin,
    /// Hide the selected chat from the list, or show it again.
    ToggleHidden,
    /// Show or set the signed-in person's status.
    Status(String),
    /// Set your own presence and status message.
    ///
    /// Either one is missing when it was not changed, and then it is
    /// left as it is.
    SetStatus {
        /// The presence to set.
        state: Option<String>,
        /// The message under the name.
        message: Option<String>,
    },
    /// Ask before leaving the selected chat.
    AskLeave,
    /// Leave this chat; already confirmed.
    Leave(String),
    /// Start a chat that does not exist yet.
    NewChat,
    /// React to the message under the cursor, with this reaction.
    React(String),
    /// Open the browser of the files on this machine.
    Attach,
    /// Delete the message under the cursor; already confirmed.
    Delete(String, String),
    Quit,
}

fn load_config(cli: &Cli) -> Result<Config> {
    let mut config = match &cli.config {
        Some(path) => Config::load_from(path)?,
        None => Config::load()?,
    };
    if let Some(client_id) = &cli.client_id {
        config.auth.client_id.clone_from(client_id);
    }
    if let Some(tenant) = &cli.tenant {
        config.auth.tenant.clone_from(tenant);
    }
    Ok(config)
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let config = load_config(&cli)?;
    // The log starts before the first call, so a sign-in that goes
    // wrong is written down. A log that cannot be opened is reported
    // and then left out of the way: it is not a reason to stop.
    if let Err(err) = boomslang::logging::init(&config) {
        eprintln!("boomslang: the log is not open: {err}");
    }

    match cli.command.unwrap_or_default() {
        Command::Login { device_code } => command_login(config, device_code).await,
        Command::Logout => command_logout(&config),
        Command::Chats => command_chats(config).await,
        Command::Messages { chat_id } => command_messages(config, &chat_id).await,
        Command::Send { chat_id, text } => command_send(config, &chat_id, &text).await,
        Command::Presence {
            user_ids,
            set,
            status,
            clear_status,
            for_,
        } => {
            command_presence(
                config,
                &user_ids,
                set.as_deref(),
                status.as_deref(),
                clear_status,
                for_.as_deref(),
            )
            .await
        }
        Command::People { query } => command_people(config, &query).await,
        Command::Search { query } => command_search(config, &query).await,
        Command::Files {
            chat_id,
            message_id,
        } => command_files(config, &chat_id, &message_id).await,
        Command::Download {
            chat_id,
            message_id,
            into,
        } => command_download(config, &chat_id, &message_id, &into).await,
        Command::Calendar { days } => command_calendar(config, days).await,
        Command::Upload { chat_id, files } => command_upload(config, &chat_id, &files).await,
        Command::React {
            chat_id,
            message_id,
            reaction,
        } => command_react(config, &chat_id, &message_id, &reaction).await,
        Command::Unreact {
            chat_id,
            message_id,
            reaction,
        } => command_unreact(config, &chat_id, &message_id, &reaction).await,
        Command::Delete {
            chat_id,
            message_id,
        } => command_delete(config, &chat_id, &message_id).await,
        Command::Undelete {
            chat_id,
            message_id,
        } => command_undelete(config, &chat_id, &message_id).await,
        Command::Quote {
            chat_id,
            message_id,
            text,
        } => command_quote(config, &chat_id, &message_id, &text).await,
        Command::Group { user_ids } => command_group(config, &user_ids).await,
        Command::Config { init } => command_config(&config, init),
        Command::Call {
            user_id,
            state,
            terminate,
            answer,
            mute,
            unmute,
        } => {
            command_call(
                config,
                user_id.as_deref(),
                state.as_deref(),
                terminate.as_deref(),
                answer.as_deref(),
                mute.as_deref(),
                unmute.as_deref(),
            )
            .await
        }
        Command::Tui => run_tui(config).await,
        Command::Demo => run_demo(&config).await,
    }
}

/// Sign in, or use the session that is already on file.
async fn signed_in_client(config: Config) -> Result<TeamsClient> {
    let client = TeamsClient::new(config)?;
    if !client.is_signed_in() {
        sign_in(&client, false).await?;
    }
    Ok(client)
}

/// Signs a person in and returns the token that came back.
///
/// The browser flow is the default: a tenant can refuse the device-code
/// flow outright, and the browser flow is the one every native client
/// uses.
async fn sign_in(client: &TeamsClient, device_code: bool) -> Result<AccessToken> {
    if device_code {
        let info = client.begin_device_sign_in().await?;
        eprintln!("{}", info.instructions());
        return Ok(client.complete_device_sign_in(&info).await?);
    }

    let sign_in = client.begin_browser_sign_in().await?;
    eprintln!("Open this URL to sign in:\n  {}", sign_in.url());
    if open_in_browser(sign_in.url()) {
        eprintln!("A browser was opened.");
    }
    eprintln!("Waiting for the sign-in…");
    Ok(client.complete_browser_sign_in(&sign_in).await?)
}

async fn command_login(config: Config, device_code: bool) -> Result<()> {
    let client = TeamsClient::new(config)?;
    let token = sign_in(&client, device_code).await?;
    println!("Signed in. Token valid until {}.", token.expires_at());
    Ok(())
}

fn command_logout(config: &Config) -> Result<()> {
    // Signing out only needs the session file, so it works even when the
    // configuration has been tidied up in the meantime.
    let store = SessionStore::open(config.session_path()?)?;
    store.clear()?;
    println!("Signed out; cached token removed.");
    Ok(())
}

async fn command_chats(config: Config) -> Result<()> {
    let client = signed_in_client(config).await?;
    for chat in client.chats().await? {
        println!("{}\t{}", chat.id, chat.label());
    }
    Ok(())
}

async fn command_messages(config: Config, chat_id: &str) -> Result<()> {
    let client = signed_in_client(config).await?;
    for message in client.messages(chat_id).await?.messages {
        println!(
            "[{}] {}: {}",
            message
                .created_at
                .map_or_else(String::new, |t| t.to_string()),
            message.author(),
            message.text()
        );
    }
    Ok(())
}

async fn command_send(config: Config, chat_id: &str, text: &str) -> Result<()> {
    let client = signed_in_client(config).await?;
    let message = client
        .send_message(chat_id, &boomslang::mentions::compose(text, &[]))
        .await?;
    println!("Sent: {}", message.id);
    Ok(())
}

/// Show presence, or set your own.
///
/// The user ids are whose presence to show; without any, it is the
/// signed-in person's own.
async fn command_presence(
    config: Config,
    user_ids: &[String],
    set: Option<&str>,
    status: Option<&str>,
    clear_status: bool,
    duration: Option<&str>,
) -> Result<()> {
    let client = signed_in_client(config).await?;
    let changing = set.is_some() || status.is_some() || clear_status;
    let me = if changing || user_ids.is_empty() {
        Some(client.me().await?)
    } else {
        None
    };
    let me_id = me.as_ref().map_or_default(|p| p.id.as_str());
    if let Some(state) = set {
        let duration = duration
            .map(|text| {
                presence::duration(text).ok_or_else(|| {
                    boomslang::error::Error::Config(format!(
                        "“{text}” is not a length of time — try 30m, 8h or 1d"
                    ))
                })
            })
            .transpose()?;
        if let Err(err) = client.set_presence(me_id, state, duration.as_deref()).await {
            anyhow::bail!("{}", needs_scope(&err, "Presence.ReadWrite", false));
        }
        println!("presence set to {state}");
    }
    if let Some(text) = status {
        if let Err(err) = client.set_status_message(me_id, text).await {
            anyhow::bail!("{}", needs_scope(&err, "Presence.ReadWrite", false));
        }
        println!("status message set to “{text}”");
    }
    if clear_status {
        if let Err(err) = client.set_status_message(me_id, "").await {
            anyhow::bail!("{}", needs_scope(&err, "Presence.ReadWrite", false));
        }
        println!("status message cleared");
    }
    let ids: Vec<String> = if user_ids.is_empty() {
        me.map_or_default(|p| vec![p.id])
    } else {
        user_ids.to_vec()
    };
    for presence in client.presences(&ids).await? {
        println!(
            "{}\t{}",
            presence.id.as_deref().unwrap_or_default(),
            presence.label()
        );
    }
    Ok(())
}

async fn command_people(config: Config, query: &str) -> Result<()> {
    let client = signed_in_client(config).await?;
    for person in client.search_people(query).await? {
        println!("{}\t{}", person.label(), person.address());
    }
    Ok(())
}

async fn command_search(config: Config, query: &str) -> Result<()> {
    let client = signed_in_client(config).await?;
    for hit in client.search_messages(query).await? {
        // The summary is the line around the match, and is what is
        // left when the body itself is not given back.
        let text = match (hit.text(), hit.summary.clone()) {
            (text, _) if !text.is_empty() => text,
            (_, Some(summary)) => summary,
            _ => String::new(),
        };
        println!(
            "{}\t[{}] {}: {}",
            hit.chat_id.as_deref().unwrap_or_default(),
            hit.created_at.map_or_else(String::new, |t| t.to_string()),
            hit.author(),
            text
        );
    }
    Ok(())
}

async fn command_calendar(config: Config, days: u64) -> Result<()> {
    let client = signed_in_client(config).await?;
    let from = jiff::Timestamp::now();
    let span = i64::try_from(days.saturating_mul(86_400)).unwrap_or(86_400);
    let to = from + jiff::SignedDuration::from_secs(span);
    let events = client
        .events(from, to)
        .await
        .map_err(|err| anyhow::anyhow!(needs_scope(&err, "Calendars.Read", false)))?;
    for event in events {
        let when = event.begins().map_or_else(String::new, |at| at.to_string());
        // A meeting that can be joined is joined from where it is
        // rather than where it is written down.
        let where_ = event.join_url().map_or_else(
            || {
                event
                    .location
                    .as_ref()
                    .and_then(|place| place.display_name.clone())
                    .unwrap_or_default()
            },
            ToString::to_string,
        );
        println!("{when}\t{}\t{where_}", event.label());
    }
    Ok(())
}

async fn command_files(config: Config, chat_id: &str, message_id: &str) -> Result<()> {
    let client = signed_in_client(config).await?;
    for file in client.message_files(chat_id, message_id).await? {
        println!(
            "{}\t{}",
            file.name.as_deref().unwrap_or("(unnamed)"),
            file.content_type.as_deref().unwrap_or_default()
        );
    }
    Ok(())
}

async fn command_download(
    config: Config,
    chat_id: &str,
    message_id: &str,
    into: &Path,
) -> Result<()> {
    let client = signed_in_client(config).await?;
    std::fs::create_dir_all(into)?;
    for file in client.message_files(chat_id, message_id).await? {
        let Some(url) = file.download_url else {
            eprintln!(
                "{} carries no file to fetch",
                file.name.as_deref().unwrap_or("(unnamed)")
            );
            continue;
        };
        let bytes = client.download_file(&url).await?;
        // Only the name of the file is used, so a name with a path in
        // it cannot write outside the directory.
        let name = file
            .name
            .as_deref()
            .map_or_else(|| "file".to_string(), file_name);
        let path = into.join(name);
        std::fs::write(&path, bytes)?;
        println!("{}", path.display());
    }
    Ok(())
}

async fn command_upload(config: Config, chat_id: &str, files: &[PathBuf]) -> Result<()> {
    let client = signed_in_client(config).await?;
    for path in files {
        let bytes = std::fs::read(path)?;
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        let message = client.upload_file(chat_id, &name, &bytes).await?;
        println!("Sent {} as {name}", message.id);
    }
    Ok(())
}

/// The name of a file, without the directories it is in.
fn file_name(name: &str) -> String {
    std::path::Path::new(name).file_name().map_or_else(
        || name.to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

async fn command_react(
    config: Config,
    chat_id: &str,
    message_id: &str,
    reaction: &str,
) -> Result<()> {
    let client = signed_in_client(config).await?;
    client.set_reaction(chat_id, message_id, reaction).await?;
    println!("Reacted {reaction} to {message_id}");
    Ok(())
}

async fn command_unreact(
    config: Config,
    chat_id: &str,
    message_id: &str,
    reaction: &str,
) -> Result<()> {
    let client = signed_in_client(config).await?;
    client.unset_reaction(chat_id, message_id, reaction).await?;
    println!("Took {reaction} back from {message_id}");
    Ok(())
}

async fn command_delete(config: Config, chat_id: &str, message_id: &str) -> Result<()> {
    let client = signed_in_client(config).await?;
    let me = client.me().await?;
    client.delete_message(&me.id, chat_id, message_id).await?;
    println!("Deleted {message_id}");
    Ok(())
}

async fn command_undelete(config: Config, chat_id: &str, message_id: &str) -> Result<()> {
    let client = signed_in_client(config).await?;
    let me = client.me().await?;
    client.undo_delete(&me.id, chat_id, message_id).await?;
    println!("Brought {message_id} back");
    Ok(())
}

async fn command_quote(config: Config, chat_id: &str, message_id: &str, text: &str) -> Result<()> {
    let client = signed_in_client(config).await?;
    let message = boomslang::mentions::compose(text, &[]);
    let sent = client
        .reply_with_quote(chat_id, &[message_id.to_string()], &message.body)
        .await?;
    println!("Sent: {}", sent.id);
    Ok(())
}

async fn command_group(config: Config, user_ids: &[String]) -> Result<()> {
    let client = signed_in_client(config).await?;
    let me = client.me().await?;
    let chat = client.create_group(&me.id, user_ids).await?;
    println!("{}", chat.id);
    Ok(())
}

fn command_config(config: &Config, init: bool) -> Result<()> {
    let path = config.config_path()?;
    if init {
        config.save()?;
        println!("Wrote {}", path.display());
        if config.auth.client_id.is_empty() {
            println!("Set [auth].client_id to your own Azure AD application id before signing in.");
        }
        return Ok(());
    }
    println!("config path: {}", path.display());
    println!(
        "client id:   {}",
        if config.auth.client_id.is_empty() {
            "<unset>"
        } else {
            config.auth.client_id.as_str()
        }
    );
    println!("tenant:      {}", config.auth.tenant);
    println!("scopes:      {}", config.auth.scopes.join(" "));
    println!(
        "client secret: {}",
        if config.auth.client_secret.is_some() {
            "set"
        } else {
            "<unset>"
        }
    );
    println!("session:     {}", config.session_path()?.display());
    println!("signed in:   {}", session_signed_in(config)?);
    Ok(())
}

/// Whether the session file holds a refresh token.
fn session_signed_in(config: &Config) -> Result<bool> {
    let store = SessionStore::open(config.session_path()?)?;
    Ok(store.is_signed_in())
}

async fn command_call(
    config: Config,
    user_id: Option<&str>,
    state: Option<&str>,
    terminate: Option<&str>,
    answer: Option<&str>,
    mute: Option<&str>,
    unmute: Option<&str>,
) -> Result<()> {
    // The call APIs are application-only, so this path needs the
    // app-only token and not a signed-in person.
    let client = TeamsClient::new(config)?;

    if let Some(call_id) = state {
        let call = client.call_state(call_id).await?;
        println!("Call {} is {}", call.id, call.state());
        return Ok(());
    }
    if let Some(call_id) = terminate {
        client.call_terminate(call_id).await?;
        println!("Call {call_id} terminated.");
        return Ok(());
    }
    if let Some(call_id) = answer {
        let call = client.call_answer(call_id).await?;
        println!("Call {} is {}", call.id, call.state());
        return Ok(());
    }
    if let Some(call_id) = mute {
        let call = client.call_mute(call_id).await?;
        println!("Call {} is {}", call.id, call.state());
        return Ok(());
    }
    if let Some(call_id) = unmute {
        let call = client.call_unmute(call_id).await?;
        println!("Call {} is {}", call.id, call.state());
        return Ok(());
    }
    let Some(user_id) = user_id else {
        anyhow::bail!("give a user id to call, or --state / --terminate with a call id");
    };
    let call = client.call_user(user_id).await?;
    println!("Call {} is {}", call.id, call.state());
    Ok(())
}

/// How long the chat selection has to sit still before it is fetched,
/// so holding an arrow key does not fire a request per chat passed.
const SELECT_SETTLE: Duration = Duration::from_millis(150);

/// Frame interval while a transition, the splash or a toast is moving.
const FAST_FRAME: Duration = Duration::from_millis(33);

/// Frame interval for the idle ambient animation.
const AMBIENT_FRAME: Duration = Duration::from_millis(66);

/// How often the demo's people say something.
const DEMO_CHATTER: Duration = Duration::from_secs(8);

/// How often the application's presence session is put again.
///
/// A session lasts four hours at the most; this keeps it alive while
/// the app runs, without asking Graph more often than it needs.
const KEEP_PRESENCE: Duration = Duration::from_secs(120);

/// What the event loop hands every action.
struct Ctx {
    /// The connection to Teams; `None` in the demo.
    client: Option<Arc<TeamsClient>>,
    tx: mpsc::UnboundedSender<AppEvent>,
    cache_path: Option<PathBuf>,
    /// Where pins are kept; `None` in the demo, where they last the
    /// session only.
    pins_path: Option<PathBuf>,
    /// Where the folded sidebar sections are kept; `None` in the demo,
    /// where they last the session only.
    sections_path: Option<PathBuf>,
    /// Whether to tell Graph when a chat has been read, so the other
    /// devices show it read too.
    sync_read_state: bool,
    /// Whether to ask Graph, in one call, what changed in every chat.
    delta_messages: bool,
}

impl Ctx {
    /// Reload the chat list, when there is somewhere to reload it from.
    fn refresh(&self) {
        self.refresh_with_presence(true);
    }

    /// Reload the chat list, and the presence of the people in it when
    /// `presence` is true.
    ///
    /// Presence is the largest of the calls and the least important: it
    /// paints the dots beside the names, and nobody reads them in a
    /// window they are not looking at.
    fn refresh_with_presence(&self, presence: bool) {
        if let Some(client) = &self.client {
            spawn_refresh(client.clone(), self.tx.clone(), presence);
        }
    }

    /// Refresh only the presence of the people in `ids`.
    ///
    /// This is the call worth making when the terminal comes back to
    /// the front: the dots went stale while the window was in the
    /// background, and the chat list did not.
    fn refresh_presence(&self, ids: Vec<String>) {
        let Some(client) = &self.client else {
            return;
        };
        // Nothing is asked of the service while it is asking us to
        // wait; the status bar is already counting down.
        if client.throttled_until().is_some() {
            return;
        }
        spawn_presence(client.clone(), self.tx.clone(), ids);
    }
}

/// The presentation settings, with the environment's say applied.
fn configure(app: &mut App, config: &Config) {
    let ui = &config.ui;
    app.motion = Motion::parse(&ui.motion);
    app.density = Density::parse(&ui.density);
    app.depth = ColorDepth::detect(&ui.color);
    let channel = Channel::parse(&ui.notify_channel).unwrap_or_else(|| {
        app.toast(
            ToastKind::Error,
            format!("Unknown notify_channel setting “{}”", ui.notify_channel),
            "using auto — the desktop's own daemon, or the terminal",
        );
        Channel::Auto
    });
    let protocol = Protocol::parse(&ui.notify_protocol).unwrap_or_else(|| {
        app.toast(
            ToastKind::Error,
            format!("Unknown notify_protocol setting “{}”", ui.notify_protocol),
            "using auto — the sequence the terminal answers to",
        );
        Protocol::Auto
    });
    app.notifier = Notifier::new(ui.notify, channel, protocol);
    let mode = Pictures::parse(&ui.pictures).unwrap_or_else(|| {
        app.toast(
            ToastKind::Error,
            format!("Unknown pictures setting “{}”", ui.pictures),
            "using blocks with a link to the picture",
        );
        Pictures::Both
    });
    app.picture_mode = mode;
    app.picture_style = PictureStyle::parse(&ui.picture_style).unwrap_or_else(|| {
        app.toast(
            ToastKind::Error,
            format!("Unknown picture_style setting “{}”", ui.picture_style),
            "using quadrant blocks",
        );
        PictureStyle::Quadrant
    });
    // https://no-color.org: an explicit request for no colour wins.
    if std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()) {
        app.theme = MONO;
    } else {
        app.theme = theme::named(&ui.theme).unwrap_or_else(|| {
            app.toast(
                ToastKind::Error,
                format!("Unknown theme “{}”", ui.theme),
                "using boomslang — see ? for the list",
            );
            theme::BOOMSLANG
        });
        // A theme chosen in the app last time is kept in the cache,
        // and wins over the config file.
        let chosen = app.cache.theme().map(ToString::to_string);
        if let Some(name) = chosen
            && let Some(chosen) = theme::named(&name)
        {
            app.theme = chosen;
        }
    }
}

// The interface state holds tachyonfx effects, which share `Rc` state, so
// it is not `Send`. It never needs to be: it lives on the main task that
// `#[tokio::main]` blocks on and is never spawned; only network work is.
#[allow(clippy::future_not_send)]
async fn run_tui(config: Config) -> Result<()> {
    let poll = Duration::from_secs(config.ui.poll_seconds.max(1));
    let cache_path = config.cache_path();
    let mut app = App::new(
        cache_path
            .as_deref()
            .map_or_else(MessageCache::new, MessageCache::load),
    );
    configure(&mut app, &config);
    let pins_path = boomslang::pins::path(&config);
    if let Some(path) = &pins_path {
        app.pinned = boomslang::pins::load(path);
    }
    let sections_path = boomslang::sections::path(&config);
    if let Some(path) = &sections_path {
        app.collapsed = boomslang::sections::load(path);
    }
    let client = Arc::new(signed_in_client(config.clone()).await?);

    let (tx, rx) = mpsc::unbounded_channel::<AppEvent>();
    app.status = if app.chats().is_empty() {
        "loading chats".to_string()
    } else {
        format!("{} chats from cache", app.chats().len())
    };
    app.pending_load = Some(Instant::now());

    let ctx = Ctx {
        client: Some(client.clone()),
        tx,
        cache_path,
        pins_path,
        sections_path,
        sync_read_state: config.ui.sync_read_state,
        delta_messages: config.ui.delta_messages,
    };
    spawn_me(client.clone(), ctx.tx.clone());
    ctx.refresh();
    // Channels change rarely: fetched at the start and on `r`, not on
    // every poll.
    spawn_channels(client, ctx.tx.clone());
    event_loop(app, &ctx, rx, poll, &config).await
}

/// The interface over the made-up workspace, with no network at all.
// The interface state holds tachyonfx effects, which share `Rc` state, so
// it is not `Send`. It never needs to be: it lives on the main task that
// `#[tokio::main]` blocks on and is never spawned; only network work is.
#[allow(clippy::future_not_send)]
async fn run_demo(config: &Config) -> Result<()> {
    let mut app = boomslang::tui::demo::workspace();
    configure(&mut app, config);
    app.live = false;
    app.status = "demo — nothing here is real".to_string();
    let (tx, rx) = mpsc::unbounded_channel::<AppEvent>();
    let ctx = Ctx {
        client: None,
        tx,
        cache_path: None,
        pins_path: None,
        sections_path: None,
        // There is no Graph behind the demo, so there is nothing to tell.
        sync_read_state: false,
        delta_messages: false,
    };
    event_loop(app, &ctx, rx, DEMO_CHATTER, config).await
}

/// Open with the splash, or straight into the reveal.
fn open(app: &mut App, config: &Config) {
    if config.ui.splash {
        app.open_splash();
    } else {
        app.cue(Cue::Reveal);
    }
}

/// Draw, wait for something to happen, apply it, repeat.
// The interface state holds tachyonfx effects, which share `Rc` state, so
// it is not `Send`. It never needs to be: it lives on the main task that
// `#[tokio::main]` blocks on and is never spawned; only network work is.
#[allow(clippy::future_not_send)]
async fn event_loop(
    mut app: App,
    ctx: &Ctx,
    mut rx: mpsc::UnboundedReceiver<AppEvent>,
    poll: Duration,
    config: &Config,
) -> Result<()> {
    // The terminal is set up before anything reads from it. The keyboard
    // enhancement probe asks the terminal a question and waits for the
    // answer, and a reader thread would swallow the answer on its way
    // past, leaving the app to wait out the whole timeout before it can
    // draw anything at all.
    let mut terminal = setup_terminal()?;

    let (key_tx, mut key_rx) = mpsc::unbounded_channel::<Event>();
    // crossterm's reader is blocking, so it gets its own thread.
    std::thread::spawn(move || {
        while let Ok(event) = event::read() {
            if key_tx.send(event).is_err() {
                break;
            }
        }
    });

    // The splash opens now the screen can show it, so the time it takes
    // is time the wordmark, the rain and the snake are on screen for.
    open(&mut app, config);
    let mut tick = tokio::time::interval(poll);
    tick.tick().await;
    let mut chatter = 0_usize;
    if ctx.client.is_none() {
        // The demo has everything already; let the splash go when ready.
        app.live = true;
    }
    let mut title_unread = usize::MAX;
    // Whether the terminal is reporting the mouse to the app.
    let mut mouse_on = true;

    let result = loop {
        if app.splash.is_some() && app.splash_done() {
            app.close_splash();
        }
        if terminal
            .draw(|frame| boomslang::tui::ui::draw(frame, &mut app))
            .is_err()
        {
            break Ok(());
        }
        // A conversation too short to fill the pane fetches what is above
        // it, rather than leaving an empty pane and a hint to scroll.
        if app.max_scroll == 0
            && app.splash.is_none()
            && !app.selected_is_loading()
            && matches!(
                app.selected_history().map(|h| &h.older),
                Some(Older::More(_))
            )
        {
            request_older(&mut app, ctx);
        }

        show_unread_in_title(&app, &mut title_unread);

        let settle = app.pending_load;
        let frame = next_frame(&app);
        tokio::select! {
            Some(event) = key_rx.recv() => {
                let focused_before = app.term_focused;
                if let Some(action) = terminal_event(&mut app, event)
                    && let Err(err) = dispatch(action, ctx, &mut app)
                {
                    app.fail(err.to_string());
                }
                // Coming back to the window, the presence dots went
                // stale while it was in the background: fetch them
                // now that someone might read them.
                if !focused_before && app.term_focused {
                    ctx.refresh_presence(presence_ids(app.chats()));
                }
                save_pins(&mut app, ctx.pins_path.as_deref());
                save_sections(&mut app, ctx.sections_path.as_deref());
            }
            Some(event) = rx.recv() => {
                apply_event(&mut app, event);
                save_pins(&mut app, ctx.pins_path.as_deref());
                save_sections(&mut app, ctx.sections_path.as_deref());
            }
            () = wait_until(settle) => {
                app.pending_load = None;
                if let Some(chat_id) = app.selected_chat_id() {
                    request_latest(&mut app, ctx, chat_id);
                }
            }
            () = wait_until(frame) => {}
            _ = tick.tick() => {
                if ctx.client.is_some() {
                    poll_graph(&mut app, ctx);
                    save_cache(&mut app, ctx.cache_path.as_deref());
                } else if let Some((chats, chat_id, page)) =
                    boomslang::tui::demo::incoming(&app, chatter)
                {
                    chatter += 1;
                    apply_event(&mut app, AppEvent::Chats(chats));
                    apply_event(&mut app, AppEvent::Messages(chat_id, page));
                }
            }
        }
        // The app holds the mouse until it is handed back, so that
        // text can be selected and copied in the terminal.
        if app.mouse != mouse_on {
            if app.mouse {
                execute!(terminal.backend_mut(), EnableMouseCapture)?;
            } else {
                execute!(terminal.backend_mut(), DisableMouseCapture)?;
            }
            mouse_on = app.mouse;
        }
        request_images(&mut app, ctx);
        sync_read_state(&mut app, ctx);
        if app.should_quit {
            break Ok(());
        }
    };

    save_cache(&mut app, ctx.cache_path.as_deref());
    restore_terminal(&mut terminal)?;
    result
}

/// Put the unread count in the terminal's title, when it changed.
fn show_unread_in_title(app: &App, shown: &mut usize) {
    let unread = app.unread_chats();
    if unread == *shown {
        return;
    }
    *shown = unread;
    let title = if unread > 0 {
        format!("boomslang ({unread})")
    } else {
        "boomslang".to_string()
    };
    drop(execute!(std::io::stdout(), SetTitle(title)));
}

/// When to draw again while something is moving: soon during a
/// transition, slowly for ambient motion, never when all is still.
fn next_frame(app: &App) -> Option<Instant> {
    app.animating().then(|| {
        let fast = app.splash.is_some()
            || app.fx.is_running()
            || !app.cues.is_empty()
            || !app.toasts.is_empty()
            || !app.fresh.is_empty();
        Instant::now() + if fast { FAST_FRAME } else { AMBIENT_FRAME }
    })
}

/// Turn what the terminal reported into an action, or handle it here.
fn terminal_event(app: &mut App, event: Event) -> Option<Action> {
    match event {
        Event::Key(key) if key.kind != KeyEventKind::Release => handle_key(app, key),
        Event::Mouse(mouse) => handle_mouse(app, mouse),
        Event::FocusGained => {
            app.term_focused = true;
            app.mark_selected_seen();
            None
        }
        Event::FocusLost => {
            app.term_focused = false;
            None
        }
        Event::Paste(text) if app.focus == Focus::Compose => {
            app.compose.insert_str(&text);
            None
        }
        _ => None,
    }
}

/// Sleep until `deadline`, or forever when there is none.
async fn wait_until(deadline: Option<Instant>) {
    match deadline {
        Some(at) => tokio::time::sleep_until(tokio::time::Instant::from_std(at)).await,
        None => std::future::pending().await,
    }
}

/// Write the pins when they changed since the last write.
fn save_pins(app: &mut App, path: Option<&Path>) {
    if !std::mem::take(&mut app.pins_changed) {
        return;
    }
    if let Some(path) = path
        && let Err(err) = boomslang::pins::save(path, &app.pinned)
    {
        app.fail(format!("could not save pins: {err}"));
    }
}

/// Write the folded sections when they changed since the last write.
fn save_sections(app: &mut App, path: Option<&Path>) {
    if !std::mem::take(&mut app.sections_changed) {
        return;
    }
    if let Some(path) = path
        && let Err(err) = boomslang::sections::save(path, &app.collapsed)
    {
        app.fail(format!("could not save the folded sections: {err}"));
    }
}

/// Write the cache to disk when it changed since the last write.
fn save_cache(app: &mut App, path: Option<&Path>) {
    let Some(path) = path else {
        return;
    };
    if !app.cache.take_dirty() {
        return;
    }
    let written = app
        .cache
        .to_json()
        .and_then(|json| boomslang::cache::save(path, &json));
    if let Err(err) = written {
        app.fail(format!("could not write the message cache: {err}"));
    }
}

fn setup_terminal() -> Result<Terminal<CrosstermBackend<Stdout>>> {
    enable_raw_mode()?;
    let mut stdout = std::io::stdout();
    execute!(
        stdout,
        EnterAlternateScreen,
        EnableMouseCapture,
        EnableFocusChange,
        EnableBracketedPaste,
        // The kitty keyboard protocol is asked for rather than queried. A
        // query has to be answered before the app can draw anything, and a
        // terminal that does not answer leaves the app staring at a blank
        // screen for a second or more; the flags are pushed instead, which
        // a terminal that does not know them ignores.
        PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
    )?;
    Ok(Terminal::new(CrosstermBackend::new(stdout))?)
}

fn restore_terminal(terminal: &mut Terminal<CrosstermBackend<Stdout>>) -> Result<()> {
    drop(execute!(
        terminal.backend_mut(),
        PopKeyboardEnhancementFlags
    ));
    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableMouseCapture,
        DisableFocusChange,
        DisableBracketedPaste,
        SetTitle("")
    )?;
    terminal.show_cursor()?;
    Ok(())
}

/// Scroll toward older messages, asking for more history at the top.
fn scroll_up(app: &mut App, rows: usize) -> Option<Action> {
    app.scroll_up(rows).then_some(Action::LoadOlder)
}

/// Open the chat search with the cursor in it.
fn start_search(app: &mut App) {
    app.focus = Focus::Chats;
    app.filter.get_or_insert_with(String::new);
    app.filter_editing = true;
}

fn open_overlay(app: &mut App, overlay: Overlay) {
    app.overlay = overlay;
    app.cue(Cue::Overlay);
}

/// Turn a keystroke into an action, or handle it in place.
fn handle_key(app: &mut App, key: KeyEvent) -> Option<Action> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    if ctrl && key.code == KeyCode::Char('c') {
        return Some(Action::Quit);
    }

    // Any key lets you past the splash.
    if app.splash.is_some() {
        app.close_splash();
        return None;
    }

    if app.overlay_is_open() {
        return handle_modal_key(app, key);
    }
    if app.filter_editing {
        return handle_filter_key(app, key);
    }
    if let ControlFlow::Break(handled) = handle_global_key(app, key) {
        return handled;
    }
    if app.focus == Focus::Compose {
        return handle_compose_key(app, key);
    }
    handle_pane_key(app, key)
}

/// Whether an `@` here begins a word, and so a mention.
///
/// A mention follows a space or starts the message; an address does not.
fn starts_a_word(text: &str, cursor: usize) -> bool {
    text.get(..cursor)
        .and_then(|before| before.chars().next_back())
        .is_none_or(char::is_whitespace)
}

/// Open the mention picker for the chat that is open.
///
/// Only the people in the chat can be mentioned, and a channel's people
/// are not loaded, so a channel has nobody to offer.
fn open_mentions(app: &mut App) {
    if app.is_new_chat() {
        // A new chat has nobody in it yet, so the people on offer are
        // the ones a chat can be started with.
        open_contacts(app);
        return;
    }
    let Some(chat) = app.selected_chat().cloned() else {
        return;
    };
    let people: Vec<Candidate> = chat
        .members
        .iter()
        .filter_map(|member| {
            let user_id = member.user_id.clone()?;
            let name = member.display_name.clone()?;
            Some(Candidate {
                draft: DraftMention { user_id, name },
                email: member.email.clone(),
            })
        })
        .collect();
    if people.is_empty() {
        app.toast(
            ToastKind::Info,
            "Nobody to mention",
            "this chat has no people to name",
        );
        return;
    }
    app.overlay = Overlay::Mentions(MentionPicker::new(people));
    app.cue(Cue::Overlay);
}

/// Open the picker of the people a new chat can be started with.
///
/// These are the people the signed-in person already talks to: the
/// chats already name them, and the directory would need a permission
/// an administrator has to grant.
fn open_contacts(app: &mut App) {
    let people = app.contacts();
    if people.is_empty() {
        app.toast(
            ToastKind::Info,
            "Nobody to write to",
            if app.live {
                "there are no chats to take people from"
            } else {
                "the chats are still loading"
            },
        );
        return;
    }
    app.overlay = Overlay::Mentions(MentionPicker::new(people));
    app.cue(Cue::Overlay);
}

/// Start writing a chat that does not exist yet.
fn start_new_chat(app: &mut App) {
    if app.contacts().is_empty() {
        app.toast(
            ToastKind::Info,
            "Nobody to write to",
            if app.live {
                "there are no chats to take people from"
            } else {
                "the chats are still loading"
            },
        );
        return;
    }
    app.start_new_chat();
    app.focus = Focus::Compose;
    open_contacts(app);
}

/// Keys while the mention picker is open: type to narrow, Enter to
/// pick, Esc to give up.
fn handle_mention_key(app: &mut App, key: KeyEvent) -> Option<Action> {
    let action = match &mut app.overlay {
        Overlay::Mentions(picker) => picker.update(key),
        _ => return None,
    };
    match action {
        MentionAction::Picked(person) => {
            app.overlay = Overlay::None;
            if app.is_new_chat() {
                // The person picked is who the new chat is for.
                app.set_recipient(&person);
            } else {
                app.insert_mention(person.draft);
            }
            None
        }
        MentionAction::Cancelled => {
            app.overlay = Overlay::None;
            None
        }
        MentionAction::None => None,
    }
}

/// Keys while the reaction picker is open: pick one, or give up.
fn handle_reaction_key(app: &mut App, key: KeyEvent) -> Option<Action> {
    let action = match &mut app.overlay {
        Overlay::Reactions(picker) => picker.update(key),
        _ => ReactionAction::None,
    };
    match action {
        ReactionAction::Picked(reaction) => {
            app.overlay = Overlay::None;
            Some(Action::React(reaction))
        }
        ReactionAction::Cancelled => {
            app.overlay = Overlay::None;
            None
        }
        ReactionAction::None => None,
    }
}

/// Keys while the status picker is open: choose a state, write a
/// message, or give up.
fn handle_status_key(app: &mut App, key: KeyEvent) -> Option<Action> {
    let action = match &mut app.overlay {
        Overlay::Status(picker) => picker.update(key),
        _ => StatusAction::None,
    };
    match action {
        StatusAction::Apply { state, message } => {
            app.overlay = Overlay::None;
            Some(Action::SetStatus {
                state: state.map(str::to_string),
                message,
            })
        }
        StatusAction::Cancelled => {
            app.overlay = Overlay::None;
            None
        }
        StatusAction::None => None,
    }
}

/// Open the browser of the files on this machine.
///
/// The files that are chosen go with the next message, and are shown
/// under the compose box until it is sent.
fn open_files(app: &mut App) {
    open_overlay(app, Overlay::Files(FileBrowser::new(&FileBrowser::start())));
}

/// Keys while the browser is open: move, mark, pick, or give up.
fn handle_files_key(app: &mut App, key: KeyEvent) -> Option<Action> {
    let action = match &mut app.overlay {
        Overlay::Files(browser) => browser.update(key),
        _ => BrowserAction::None,
    };
    match action {
        BrowserAction::Chosen(paths) => {
            app.overlay = Overlay::None;
            app.stage(&paths);
            let count = app.attachments.len();
            let (title, body) = if count == 1 {
                ("File attached", "it goes with the next message")
            } else {
                ("Files attached", "they go with the next message")
            };
            app.toast(ToastKind::Info, title, body);
            app.focus = Focus::Compose;
            None
        }
        BrowserAction::Cancelled => {
            app.overlay = Overlay::None;
            None
        }
        BrowserAction::None => None,
    }
}

/// Open the picker that sets your own presence and status message.
fn open_status(app: &mut App) {
    let presence = app.my_presence().cloned();
    let message = app.my_status.clone();
    open_overlay(
        app,
        Overlay::Status(StatusPicker::new(presence.as_deref(), message.as_deref())),
    );
}

/// Keys while a modal is open: the confirmation, or a menu.
fn handle_modal_key(app: &mut App, key: KeyEvent) -> Option<Action> {
    if let Overlay::Confirm(confirm) = &app.overlay {
        let then = confirm.then.clone();
        return match key.code {
            KeyCode::Char('y' | 'Y') => {
                app.overlay = Overlay::None;
                match then {
                    Confirmed::Leave(chat_id) => Some(Action::Leave(chat_id)),
                    Confirmed::Delete {
                        chat_id,
                        message_id,
                    } => Some(Action::Delete(chat_id, message_id)),
                }
            }
            KeyCode::Char('n' | 'N' | 'q') | KeyCode::Esc => {
                app.overlay = Overlay::None;
                None
            }
            _ => None,
        };
    }
    if matches!(app.overlay, Overlay::Mentions(_)) {
        return handle_mention_key(app, key);
    }
    if matches!(app.overlay, Overlay::Reactions(_)) {
        return handle_reaction_key(app, key);
    }
    if matches!(app.overlay, Overlay::Status(_)) {
        return handle_status_key(app, key);
    }
    if matches!(app.overlay, Overlay::Files(_)) {
        return handle_files_key(app, key);
    }
    let palette = matches!(app.overlay, Overlay::Commands(_));
    let Some(cornichon::domain::MenuAction::Selected(item)) = app.handle_overlay_key(key) else {
        return None;
    };
    app.overlay = Overlay::None;
    // The slash palette puts the command in the name; the chat picker puts
    // the chat id in the description.
    Some(if palette {
        command_action(item.name())
    } else {
        Action::OpenChat(item.description().to_string())
    })
}

/// Keys that mean the same thing in every pane: `Break` with what the
/// key asks for, if anything, or `Continue` when it is not one of them.
fn handle_global_key(app: &mut App, key: KeyEvent) -> ControlFlow<Option<Action>> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    match key.code {
        KeyCode::Char('p') if ctrl => {
            let shown: Vec<Chat> = app
                .chats()
                .iter()
                .filter(|c| !c.is_hidden())
                .cloned()
                .collect();
            match chat_picker(&shown, app.me.as_deref(), &app.theme) {
                Ok(menu) => open_overlay(app, Overlay::ChatPicker(menu)),
                Err(err) => app.fail(format!("{err:?}")),
            }
            ControlFlow::Break(None)
        }
        KeyCode::Char('f') if ctrl => {
            start_search(app);
            ControlFlow::Break(None)
        }
        KeyCode::Char('o') if ctrl => {
            open_files(app);
            ControlFlow::Break(None)
        }
        KeyCode::PageUp => ControlFlow::Break(scroll_up(app, app.page())),
        KeyCode::PageDown => {
            app.scroll_down(app.page());
            ControlFlow::Break(None)
        }
        KeyCode::Tab => {
            app.focus = match app.focus {
                Focus::Chats => Focus::Messages,
                Focus::Messages => Focus::Compose,
                Focus::Compose => Focus::Chats,
            };
            ControlFlow::Break(None)
        }
        KeyCode::BackTab => {
            app.focus = match app.focus {
                Focus::Chats => Focus::Compose,
                Focus::Messages => Focus::Chats,
                Focus::Compose => Focus::Messages,
            };
            ControlFlow::Break(None)
        }
        _ => ControlFlow::Continue(()),
    }
}

/// Keys in the chat list and the message pane.
fn handle_pane_key(app: &mut App, key: KeyEvent) -> Option<Action> {
    let in_chats = app.focus == Focus::Chats;
    let in_messages = app.focus == Focus::Messages;
    let in_channel = app.selected_chat().is_some_and(Chat::is_channel);
    match key.code {
        KeyCode::Char('q') => Some(Action::Quit),
        KeyCode::Char('?') => {
            open_overlay(app, Overlay::Help);
            None
        }
        KeyCode::Char('/') => {
            match command_menu(&app.theme) {
                Ok(menu) => open_overlay(app, Overlay::Commands(menu)),
                Err(err) => app.fail(format!("{err:?}")),
            }
            None
        }
        KeyCode::Char('r') => Some(Action::Refresh),
        KeyCode::Char('f') => {
            start_search(app);
            None
        }
        KeyCode::Char('n') => Some(Action::NextUnread),
        KeyCode::Char('c') => Some(Action::NewChat),
        KeyCode::Char('p') => Some(Action::TogglePin),
        KeyCode::Char('x') => Some(Action::ToggleHidden),
        KeyCode::Char('X') => Some(Action::AskLeave),
        KeyCode::Char('T') => Some(Action::Theme(None)),
        KeyCode::Char('E') => Some(Action::Motion(None)),
        KeyCode::Char('z') => Some(Action::Density),
        KeyCode::Char('o') => Some(Action::OpenLink),
        KeyCode::Char('m') => Some(Action::ToggleMouse),
        KeyCode::Char('e') if in_messages => {
            open_reactions(app);
            None
        }
        KeyCode::Char('d') if in_messages => {
            ask_delete(app);
            None
        }
        KeyCode::Char('y') if in_messages => {
            quote_focused(app);
            None
        }
        KeyCode::Char('i') | KeyCode::Enter => {
            app.focus = Focus::Compose;
            None
        }
        KeyCode::Char('[') if in_channel => {
            app.select_thread(-1);
            None
        }
        KeyCode::Char(']') if in_channel => {
            app.select_thread(1);
            None
        }
        KeyCode::Esc if in_channel && !in_chats && app.selected_thread.is_some() => {
            // Stop replying: what is written next starts a new thread.
            app.selected_thread = None;
            None
        }
        KeyCode::Esc => {
            if app.filter.is_some() {
                app.clear_filter();
            }
            app.focus = Focus::Chats;
            None
        }
        KeyCode::Up | KeyCode::Char('k') if in_chats => {
            app.select_previous().then_some(Action::SelectionMoved)
        }
        KeyCode::Down | KeyCode::Char('j') if in_chats => {
            app.select_next().then_some(Action::SelectionMoved)
        }
        KeyCode::Home | KeyCode::Char('g') if in_chats => {
            app.select_first().then_some(Action::SelectionMoved)
        }
        KeyCode::End | KeyCode::Char('G') if in_chats => {
            app.select_last().then_some(Action::SelectionMoved)
        }
        KeyCode::Up | KeyCode::Char('k') => move_focus(app, -1),
        KeyCode::Down | KeyCode::Char('j') => move_focus(app, 1),
        KeyCode::Home | KeyCode::Char('g') => focus_edge(app, false),
        KeyCode::End | KeyCode::Char('G') => focus_edge(app, true),
        _ => None,
    }
}

/// Keys while typing in the chat search.
fn handle_filter_key(app: &mut App, key: KeyEvent) -> Option<Action> {
    let before = app.selected;
    let query = app.filter.clone();
    match key.code {
        KeyCode::Esc => {
            app.clear_filter();
            return (app.selected != before).then_some(Action::SelectionMoved);
        }
        KeyCode::Enter => {
            app.filter_editing = false;
            if app.filter.as_deref().is_some_and(|f| f.trim().is_empty()) {
                app.filter = None;
            }
            return None;
        }
        KeyCode::Up => {
            app.select_previous();
        }
        KeyCode::Down => {
            app.select_next();
        }
        KeyCode::Backspace => {
            if let Some(filter) = &mut app.filter {
                filter.pop();
            }
        }
        KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            app.filter.get_or_insert_with(String::new).push(c);
        }
        _ => {}
    }
    // A new query puts the best match under the cursor; otherwise keep the
    // selection inside what is shown.
    if app.filter != query || !app.visible_chats().contains(&app.selected) {
        app.select_first();
    }
    (app.selected != before).then_some(Action::SelectionMoved)
}

/// Keys while writing a message: the editor has them all; Esc leaves.
fn handle_compose_key(app: &mut App, key: KeyEvent) -> Option<Action> {
    // An `@` at the start of a word opens the mention picker, which then
    // takes the keys until a name is picked or the picker is dismissed.
    // An `@` inside a word belongs to an address and stays there.
    if key.code == KeyCode::Char('@') && starts_a_word(app.compose.text(), app.compose.cursor()) {
        open_mentions(app);
        return None;
    }
    // On an empty message, backspace takes the last file off the list.
    if key.code == KeyCode::Backspace && app.compose.text().is_empty() && app.unstage_last() {
        return None;
    }
    // In a new chat, the backspace on an empty message changes who the
    // chat is for.
    if app.is_new_chat() && key.code == KeyCode::Backspace && app.compose.text().is_empty() {
        app.clear_recipient();
        open_contacts(app);
        return None;
    }
    match app.compose.update(key) {
        EditorAction::Submit(text) => Some(Action::Send(text)),
        EditorAction::Cancel => {
            if app.is_new_chat() {
                app.cancel_new_chat();
            }
            // The reply is not quoting anything any more.
            app.quote = None;
            app.focus = Focus::Chats;
            None
        }
        EditorAction::Changed | EditorAction::None => None,
    }
}

/// The wheel scrolls whichever pane it is over; a click focuses a pane
/// or picks a chat.
fn handle_mouse(app: &mut App, mouse: MouseEvent) -> Option<Action> {
    if app.splash.is_some() {
        return None;
    }
    if app.overlay_is_open() {
        return handle_overlay_mouse(app, mouse);
    }
    let at = Position::new(mouse.column, mouse.row);
    let over_chats = app.chats_area.contains(at);
    match mouse.kind {
        MouseEventKind::ScrollUp if over_chats => {
            app.select_previous().then_some(Action::SelectionMoved)
        }
        MouseEventKind::ScrollDown if over_chats => {
            app.select_next().then_some(Action::SelectionMoved)
        }
        MouseEventKind::ScrollUp => scroll_up(app, 3),
        MouseEventKind::ScrollDown => {
            app.scroll_down(3);
            None
        }
        MouseEventKind::Down(MouseButton::Left) if app.presence_area.contains(at) => {
            open_status(app);
            None
        }
        MouseEventKind::Down(MouseButton::Left) if over_chats => {
            app.focus = Focus::Chats;
            match boomslang::tui::sidebar::hit(app, mouse.row) {
                Some(SidebarHit::Chat(index)) => {
                    app.select(index).then_some(Action::SelectionMoved)
                }
                Some(SidebarHit::Section(name)) => {
                    toggle_section(app, &name);
                    None
                }
                None => None,
            }
        }
        MouseEventKind::Down(MouseButton::Left) if app.messages_area.contains(at) => {
            // A click on a link opens it; a click on anything else only
            // takes the focus.
            match app.link_at(mouse.row).map(str::to_string) {
                Some(href) => open_href(app, &href),
                None => app.focus = Focus::Messages,
            }
            None
        }
        MouseEventKind::Down(MouseButton::Left) if app.compose_area.contains(at) => {
            app.focus = Focus::Compose;
            None
        }
        _ => None,
    }
}

/// A click inside the status picker: a state under the cursor is
/// chosen, and the status is set.
fn handle_overlay_mouse(app: &mut App, mouse: MouseEvent) -> Option<Action> {
    if matches!(app.overlay, Overlay::Files(_)) {
        return handle_files_mouse(app, mouse);
    }
    if !matches!(app.overlay, Overlay::Status(_)) {
        return None;
    }
    if !matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left)) {
        return None;
    }
    let at = Position::new(mouse.column, mouse.row);
    let (_, name) = app.status_rows.iter().find(|(row, _)| row.contains(at))?;
    let action = match &mut app.overlay {
        Overlay::Status(picker) => picker.choose(name),
        _ => StatusAction::None,
    };
    match action {
        StatusAction::Apply { state, message } => {
            app.overlay = Overlay::None;
            Some(Action::SetStatus {
                state: state.map(str::to_string),
                message,
            })
        }
        StatusAction::Cancelled | StatusAction::None => None,
    }
}

/// A click in the browser: the entry that was clicked is taken.
fn handle_files_mouse(app: &mut App, mouse: MouseEvent) -> Option<Action> {
    if !matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left)) {
        return None;
    }
    let at = Position::new(mouse.column, mouse.row);
    let (_, row) = app.file_rows.iter().find(|(area, _)| area.contains(at))?;
    let row = *row;
    let Overlay::Files(browser) = &mut app.overlay else {
        return None;
    };
    browser.click_at(row);
    None
}

/// Fold a sidebar section away, or open it again.
///
/// The chat that was open may have just been folded away with it, so
/// the selection moves to one that is still shown.
fn toggle_section(app: &mut App, name: &str) {
    let folded = app.toggle_collapse(name);
    if folded && !app.visible_chats().contains(&app.selected) {
        app.select_first();
    }
}

/// Map a slash-menu command name onto an action.
fn command_action(name: &str) -> Action {
    let arg = |prefix: &str| name.trim_start_matches(prefix).trim().to_string();
    match name {
        "/quit" => Action::Quit,
        "/refresh" => Action::Refresh,
        "/logout" => Action::Logout,
        "/help" => Action::Help,
        "/search" => Action::Search,
        "/unread" => Action::NextUnread,
        "/density" => Action::Density,
        "/mouse" => Action::ToggleMouse,
        "/pin" => Action::TogglePin,
        "/hide" => Action::ToggleHidden,
        "/leave" => Action::AskLeave,
        "/attach" => Action::Attach,
        other if other.starts_with("/theme") => Some(arg("/theme"))
            .filter(|s| !s.is_empty())
            .map_or(Action::Theme(None), |t| Action::Theme(Some(t))),
        other if other.starts_with("/motion") => Some(arg("/motion"))
            .filter(|s| !s.is_empty())
            .map_or(Action::Motion(None), |m| Action::Motion(Some(m))),
        other if other.starts_with("/status") => Action::Status(arg("/status")),
        other if other.starts_with("/call ") => Action::Call(arg("/call ")),
        other if other.starts_with("/open ") => Action::OpenChat(arg("/open ")),
        "/new" => Action::NewChat,
        _ => Action::Refresh,
    }
}

fn dispatch(action: Action, ctx: &Ctx, app: &mut App) -> Result<()> {
    match action {
        Action::Quit => app.should_quit = true,
        Action::Refresh => refresh(app, ctx),
        Action::SelectionMoved => {
            // The cached history is already on screen; the fetch waits
            // for the selection to settle.
            app.pending_load = Some(Instant::now() + SELECT_SETTLE);
        }
        Action::LoadOlder => request_older(app, ctx),
        Action::Send(text) => send(app, ctx, text),
        Action::NewChat => start_new_chat(app),
        Action::OpenChat(chat_id) => {
            if let Some(index) = app.chats().iter().position(|c| c.id == chat_id) {
                app.filter = None;
                app.select(index);
                app.focus = Focus::Messages;
                request_latest(app, ctx, chat_id);
            } else {
                app.fail(boomslang::error::Error::NotFound(chat_id).to_string());
            }
        }
        Action::Logout => logout(app, ctx)?,
        Action::Call(user_id) => {
            let Some(client) = &ctx.client else {
                app.toast(ToastKind::Info, "Demo", "calls need a real account");
                return Ok(());
            };
            app.busy = true;
            app.status = "calling".to_string();
            spawn_call(client.clone(), ctx.tx.clone(), user_id);
        }
        Action::Help => open_overlay(app, Overlay::Help),
        Action::Search => start_search(app),
        Action::NextUnread => {
            if app.select_next_unread() {
                app.pending_load = Some(Instant::now());
            } else {
                app.toast(ToastKind::Success, "All caught up", "nothing unread");
            }
        }
        Action::Theme(name) => change_theme(app, name),
        Action::Status(text) => set_status(app, ctx, status_command(&text)),
        Action::SetStatus { state, message } => set_own_status(app, ctx, state, message),
        Action::Motion(level) => change_motion(app, level.as_deref()),
        Action::TogglePin => toggle_pin(app),
        Action::ToggleHidden => toggle_hidden(app, ctx),
        Action::AskLeave => ask_leave(app),
        Action::Leave(chat_id) => leave(app, ctx, chat_id),
        Action::Density => {
            app.density = app.density.toggle();
            app.toast(
                ToastKind::Info,
                format!("Density · {}", app.density.name()),
                "z toggles it back",
            );
        }
        Action::OpenLink => open_link(app),
        Action::ToggleMouse => toggle_mouse(app),
        Action::React(reaction) => react(app, ctx, &reaction),
        Action::Attach => open_files(app),
        Action::Delete(chat_id, message_id) => delete_message(app, ctx, chat_id, message_id),
    }
    Ok(())
}

/// Hand the mouse back to the terminal, so that text can be selected
/// and copied, or take it back again.
fn toggle_mouse(app: &mut App) {
    app.mouse = !app.mouse;
    let (title, detail) = if app.mouse {
        ("Mouse taken back", "click and scroll as usual")
    } else {
        (
            "Mouse handed to the terminal",
            "select and copy text · press m to take it back",
        )
    };
    app.toast(ToastKind::Info, title, detail);
}

fn refresh(app: &mut App, ctx: &Ctx) {
    if ctx.client.is_none() {
        app.toast(ToastKind::Info, "Demo", "there is nothing to refresh from");
        return;
    }
    app.busy = true;
    app.status = "refreshing".to_string();
    ctx.refresh();
    if let Some(client) = &ctx.client {
        spawn_channels(client.clone(), ctx.tx.clone());
    }
    if let Some(chat_id) = app.selected_chat_id() {
        request_latest(app, ctx, chat_id);
    }
}

/// The steady beat: fetch what is worth fetching, unless the service
/// has asked us to wait.
///
/// Presence is left out while the terminal is in the background: it is
/// the largest of the calls and the least worth the quota, and nobody
/// reads green dots in a window they are not looking at.
fn poll_graph(app: &mut App, ctx: &Ctx) {
    let Some(client) = &ctx.client else {
        return;
    };
    if let Some(until) = client.throttled_until() {
        let left = until.saturating_duration_since(Instant::now());
        tracing::debug!(seconds = left.as_secs(), "waiting for the service");
        app.status = format!("rate limited — trying again in {}", wait_text(left));
        return;
    }
    ctx.refresh_with_presence(app.term_focused);
    keep_presence(app, ctx);
    // The delta query brings the new messages of every chat in one
    // call. It is an application-only query, so it needs a client
    // secret and a registration with Chat.Read.All; without them the
    // chat's own page is fetched instead.
    if ctx.delta_messages
        && app.delta_works
        && client.has_app_secret()
        && let Some(me) = app.me.clone()
    {
        let cursor = app.cache.delta_cursor().map(ToString::to_string);
        spawn_delta(client.clone(), ctx.tx.clone(), me, cursor);
        return;
    }
    if let Some(chat_id) = app.selected_chat_id() {
        request_latest(app, ctx, chat_id);
    }
}

/// Put the application's presence session again.
///
/// A presence session lasts four hours at the most, so it is put
/// again while the app runs: the state the person chose stays the
/// state Teams shows.
fn keep_presence(app: &mut App, ctx: &Ctx) {
    let Some(client) = &ctx.client else {
        return;
    };
    let Some(state) = app.my_presence_state.clone() else {
        return;
    };
    let Some(me) = app.me.clone() else {
        return;
    };
    let now = Instant::now();
    if app
        .presence_asserted
        .is_some_and(|at| now.saturating_duration_since(at) < KEEP_PRESENCE)
    {
        return;
    }
    app.presence_asserted = Some(now);
    let client = client.clone();
    tokio::spawn(async move {
        if let Err(err) = client.keep_presence(&me, &state).await {
            tracing::debug!(error = %err, "could not put the presence session again");
        }
    });
}

/// Tell Graph that the open chat has been read, when it has not been
/// told already.
///
/// The read marker Graph keeps is the one every other device shows, so
/// without this the chat stays unread in the browser, in Outlook and on
/// the phone, however long it is read here.
fn sync_read_state(app: &mut App, ctx: &Ctx) {
    if !ctx.sync_read_state {
        return;
    }
    let Some(client) = &ctx.client else {
        return;
    };
    let Some(chat_id) = app.selected_chat_id() else {
        return;
    };
    // A channel has its own read state, and no endpoint for it here.
    if channel_of(app, &chat_id).is_some() {
        return;
    }
    let Some(me) = app.me.clone() else {
        return;
    };
    let Some(chat) = app.selected_chat().cloned() else {
        return;
    };
    if !read_is_behind(app, &chat) {
        return;
    }
    // Graph wants the home tenant of the person the chat is read for,
    // and refuses the request without one.
    let Some(tenant) = person_tenant(app, &chat, &me) else {
        return;
    };
    let user = UserIdentity {
        id: me,
        tenant_id: tenant.to_string(),
    };
    spawn_mark_read(client.clone(), ctx.tx.clone(), chat_id.clone(), user);

    // The receipt is on its way; say so here too, so it is not sent
    // again before Graph answers with a chat list that carries its own
    // marker.
    if let Some(chat) = app.cache.chat_mut(&chat_id) {
        let activity = chat.last_activity();
        let viewpoint = chat.viewpoint.get_or_insert_with(Viewpoint::default);
        if let Some(activity) = activity {
            viewpoint.last_read = Some(activity);
        }
    }
}

/// Whether Graph has not been told that the chat has been read.
///
/// It has not when the newest message in the chat is one the signed-in
/// person has looked at, and the read marker Graph keeps is older than
/// that message.
fn read_is_behind(app: &App, chat: &Chat) -> bool {
    let Some(activity) = chat.last_activity() else {
        return false;
    };
    // The message has to be one the person has looked at.
    let Some(seen) = app.cache.seen(&chat.id) else {
        return false;
    };
    if activity > seen {
        return false;
    }
    // And Graph has to be behind it.
    chat.viewpoint
        .as_ref()
        .and_then(|v| v.last_read)
        .is_none_or(|read| activity > read)
}

/// Tell Graph that a chat has been read.
fn spawn_mark_read(
    client: Arc<TeamsClient>,
    tx: mpsc::UnboundedSender<AppEvent>,
    chat_id: String,
    user: UserIdentity,
) {
    tokio::spawn(async move {
        // A refusal to record the read is not worth a toast: the chat is
        // read here either way, and the next poll tries again. A rate
        // limit is worth the status bar.
        if let Err(err) = client.mark_read(&chat_id, &user).await {
            if let Some(event) = throttled(&err) {
                drop(tx.send(event));
            } else {
                tracing::warn!(error = %err, "the read state did not reach Graph");
            }
        }
    });
}

fn send(app: &mut App, ctx: &Ctx, text: String) {
    if app.is_new_chat() {
        send_new_chat(app, ctx, text);
        return;
    }
    let Some(chat_id) = app.selected_chat_id() else {
        app.fail("select a chat first");
        return;
    };
    if !app.attachments.is_empty() {
        send_with_files(app, ctx, chat_id, text);
        return;
    }
    // A reply that quotes a message goes out as a quote, so that Teams
    // shows what it answers.
    let quote = app.quote.take();
    let id = app.enqueue_quoting(chat_id.clone(), text.clone(), quote.clone());
    let channel = channel_of(app, &chat_id);
    // In a channel, a picked thread gets the reply; otherwise a new post.
    let reply_to = channel.as_ref().and_then(|_| app.selected_thread.clone());
    // The people the compose box names become real mentions on the way
    // out; a message that names nobody goes as plain text.
    let message = boomslang::mentions::compose(&text, &app.compose_mentions);
    app.compose_mentions.clear();
    match (&ctx.client, channel) {
        (Some(client), Some(channel)) => {
            spawn_post(
                client.clone(),
                ctx.tx.clone(),
                id,
                channel,
                reply_to,
                message,
            );
        }
        (Some(client), None) => match quote {
            // The quote endpoint takes the body on its own, so a quoted
            // reply goes out as plain text.
            Some(quoted) => {
                let plain = boomslang::mentions::compose(&text, &[]);
                spawn_reply_with_quote(client.clone(), ctx.tx.clone(), id, chat_id, quoted, plain);
            }
            None => spawn_send(client.clone(), ctx.tx.clone(), id, chat_id, message),
        },
        (None, _) => {
            // The demo "sends" after a believable pause.
            let tx = ctx.tx.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(650)).await;
                let mut message = boomslang::tui::demo::sent(&text, id);
                message.reply_to_id = reply_to;
                drop(tx.send(AppEvent::Sent(id, chat_id, Box::new(message))));
            });
        }
    }
}

/// Send a message with files on it.
///
/// The files go up to the drive first, and the message that points at
/// them goes out with them: one message carries the words and the
/// files together.
fn send_with_files(app: &mut App, ctx: &Ctx, chat_id: String, text: String) {
    if app.quote.take().is_some() {
        // A reply that quotes a message goes out through another
        // endpoint, and that one carries no files.
        app.toast(
            ToastKind::Info,
            "Quote dropped",
            "a message with files cannot answer another one",
        );
    }
    let attachments = std::mem::take(&mut app.attachments);
    app.staged_for = None;
    let paths: Vec<PathBuf> = attachments.iter().map(|file| file.path.clone()).collect();
    let names: Vec<String> = attachments.iter().map(|file| file.name.clone()).collect();
    let message = boomslang::mentions::compose(&text, &app.compose_mentions);
    app.compose_mentions.clear();
    let id = app.enqueue_files(chat_id.clone(), text.clone(), attachments);

    // A channel keeps its files in the team's SharePoint library; a
    // chat keeps them in the person's own drive.
    let channel = channel_of(app, &chat_id);
    // In a channel, a picked thread gets the message; otherwise it is
    // a new post.
    let reply_to = channel.as_ref().and_then(|_| app.selected_thread.clone());
    let target = channel.map(|channel| ChannelTarget {
        channel,
        reply_to: reply_to.clone(),
    });

    let Some(client) = ctx.client.clone() else {
        send_files_in_demo(ctx, chat_id, text, id, names, reply_to);
        return;
    };
    app.status = "uploading…".to_string();
    spawn_upload(client, ctx.tx.clone(), id, chat_id, target, paths, message);
}

/// Send a message with files on it, in the demo.
///
/// There is no drive to put the files in, so the message is made here
/// with the files named on it.
fn send_files_in_demo(
    ctx: &Ctx,
    chat_id: String,
    text: String,
    id: u64,
    names: Vec<String>,
    reply_to: Option<String>,
) {
    let tx = ctx.tx.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(650)).await;
        let mut message = boomslang::tui::demo::sent_with_files(&text, id, &names);
        message.reply_to_id = reply_to;
        drop(tx.send(AppEvent::Sent(id, chat_id, Box::new(message))));
    });
}

/// A channel, and the thread the message is in.
///
/// A channel keeps its files in the team's `SharePoint` library, in the
/// folder that backs it, and not in the drive of the signed-in person,
/// which is where the files of a chat live.
struct ChannelTarget {
    /// The channel itself.
    channel: ChannelRef,
    /// The thread the message replies in, when a thread is picked.
    reply_to: Option<String>,
}

/// Put the files up, and send the message that points at them.
fn spawn_upload(
    client: Arc<TeamsClient>,
    tx: mpsc::UnboundedSender<AppEvent>,
    outgoing: u64,
    chat_id: String,
    target: Option<ChannelTarget>,
    paths: Vec<PathBuf>,
    message: OutgoingMessage,
) {
    let channel = target.is_some();
    tokio::spawn(async move {
        let event = match upload_to(&client, &chat_id, target.as_ref(), &paths, &message).await {
            Ok(message) => AppEvent::Sent(outgoing, chat_id, Box::new(message)),
            Err(err) => {
                // The files of a channel live in the team's SharePoint
                // library, and that is a permission of its own.
                let reason = if channel {
                    needs_scope(&err, "Sites.ReadWrite.All", true)
                } else {
                    describe(&err)
                };
                AppEvent::SendFailed(outgoing, reason)
            }
        };
        drop(tx.send(event));
    });
}

/// Read the files and put them in the conversation, under the message
/// that points at them.
async fn upload_to(
    client: &TeamsClient,
    chat_id: &str,
    target: Option<&ChannelTarget>,
    paths: &[PathBuf],
    message: &OutgoingMessage,
) -> boomslang::error::Result<ChatMessage> {
    let files = read_files(paths).await?;
    match target {
        Some(target) => {
            client
                .upload_to_channel(&target.channel, target.reply_to.as_deref(), &files, message)
                .await
        }
        None => client.upload_files(chat_id, &files, message).await,
    }
}

/// The bytes of the files, read from this machine.
async fn read_files(paths: &[PathBuf]) -> boomslang::error::Result<Vec<Upload>> {
    let mut files = Vec::with_capacity(paths.len());
    for path in paths {
        let bytes = tokio::fs::read(path)
            .await
            .map_err(boomslang::error::Error::Io)?;
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        files.push(Upload::new(name, bytes));
    }
    Ok(files)
}

/// Send the first message of a chat that does not exist yet.
///
/// The chat is made first, then the message goes into it. When the chat
/// cannot be made, the words are given back.
fn send_new_chat(app: &mut App, ctx: &Ctx, text: String) {
    let Some(recipient) = app.recipient().cloned() else {
        app.fail("choose who you are writing to");
        return;
    };
    let Some(my_id) = app.me.clone() else {
        app.fail("nobody is signed in");
        return;
    };
    let Some(client) = ctx.client.clone() else {
        app.fail("the demo cannot start a chat");
        return;
    };
    app.status = "starting the chat…".to_string();
    let message = boomslang::mentions::compose(&text, &app.compose_mentions);
    app.compose_mentions.clear();
    let attachments = std::mem::take(&mut app.attachments);
    app.staged_for = None;
    let paths: Vec<PathBuf> = attachments.iter().map(|file| file.path.clone()).collect();
    let tx = ctx.tx.clone();
    tokio::spawn(async move {
        let chat = match client.create_chat(&my_id, &recipient.user_id).await {
            Ok(chat) => chat,
            Err(err) => {
                // Graph says nothing useful when a permission is
                // missing; the token says whether it is there.
                let reason = if client.has_scope("Chat.Create") {
                    describe(&err)
                } else {
                    needs_scope(&err, "Chat.Create", false)
                };
                let _ = tx.send(AppEvent::NewChatFailed(reason, text, attachments));
                return;
            }
        };
        // The files go into the chat that was just made.
        let sent = if paths.is_empty() {
            client.send_message(&chat.id, &message).await
        } else {
            upload_to(&client, &chat.id, None, &paths, &message).await
        };
        let sent = match sent {
            Ok(sent) => sent,
            Err(err) => {
                let _ = tx.send(AppEvent::NewChatFailed(describe(&err), text, attachments));
                return;
            }
        };
        let _ = tx.send(AppEvent::ChatCreated(Box::new(chat), Box::new(sent)));
    });
}

fn logout(app: &mut App, ctx: &Ctx) -> Result<()> {
    let Some(client) = &ctx.client else {
        app.toast(
            ToastKind::Info,
            "Demo",
            "there is no account to sign out of",
        );
        return Ok(());
    };
    client.sign_out()?;
    app.cache.clear();
    if let Some(path) = &ctx.cache_path {
        boomslang::cache::remove(path)?;
    }
    // Nothing to save: the file was just removed on purpose.
    app.cache.take_dirty();
    app.toast(
        ToastKind::Success,
        "Signed out",
        "the cached token and messages were removed",
    );
    app.status = "signed out".to_string();
    Ok(())
}

/// The presence of some people came back.
fn presence_arrived(app: &mut App, presences: Vec<UserPresence>) {
    for presence in presences {
        let label = presence.label();
        if let Some(id) = presence.id {
            app.presence.insert(id, label);
        }
    }
}

/// The signed-in person's status was set, or could not be.
fn status_arrived(
    app: &mut App,
    label: String,
    message: Option<String>,
    presence: Option<UserPresence>,
    error: Option<String>,
) {
    app.busy = false;
    if let Some(err) = error {
        app.fail(err);
        return;
    }
    if let Some(message) = message {
        app.my_status = (!message.is_empty()).then_some(message);
    }
    if let Some(presence) = presence {
        let shown = presence.label();
        if let Some(id) = app.me.clone() {
            app.presence.insert(id, shown.clone());
        }
        // The service has the last word. When it did not take the
        // state that was asked for — another client may be holding on
        // to its own — that is said, rather than a change that did
        // not happen.
        if held(&label, &presence) {
            app.toast(
                ToastKind::Error,
                "Status",
                format!("Teams kept your presence at {shown}"),
            );
        } else {
            app.toast(ToastKind::Success, "Status", shown);
        }
    } else {
        app.toast(ToastKind::Success, "Status", label);
    }
}

/// Whether the presence the service shows is not the one that was
/// asked for.
///
/// The label is the state that was asked for, when a state was asked
/// for at all.
fn held(label: &str, presence: &UserPresence) -> bool {
    let Some(state) = presence::state(label) else {
        return false;
    };
    let Some(availability) = presence.availability.as_deref() else {
        return false;
    };
    !state.availability().eq_ignore_ascii_case(availability)
}

/// What a `/status` command asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum StatusCommand {
    /// Show the signed-in person's own status.
    Show,
    /// Set the availability.
    Set(String),
    /// Set the status message.
    Message(String),
    /// Take the status message back.
    Clear,
}

/// What a `/status` command asks for.
///
/// `/status` shows the status, `/status busy` sets the availability,
/// `/status message heads down` sets the message, and `/status clear`
/// takes the message back.
fn status_command(text: &str) -> StatusCommand {
    let text = text.trim();
    if text.is_empty() {
        return StatusCommand::Show;
    }
    let (head, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    match head.to_ascii_lowercase().as_str() {
        "message" | "msg" => StatusCommand::Message(rest.trim().to_string()),
        "clear" => StatusCommand::Clear,
        _ => StatusCommand::Set(text.to_string()),
    }
}

/// Show the signed-in person's status, or set it.
fn set_status(app: &mut App, ctx: &Ctx, command: StatusCommand) {
    let Some(client) = &ctx.client else {
        app.toast(ToastKind::Info, "Demo", "status needs a real account");
        return;
    };
    let Some(me) = app.me.clone() else {
        return;
    };
    if let StatusCommand::Set(state) = &command {
        // The session is put again while the app runs, so the state
        // the person chose does not lapse.
        app.my_presence_state = Some(state.clone());
    }
    app.busy = true;
    app.status = "setting the status".to_string();
    let tx = ctx.tx.clone();
    let client = client.clone();
    tokio::spawn(async move {
        let (label, message, result) = match command {
            StatusCommand::Show => {
                let result = client
                    .presences(std::slice::from_ref(&me))
                    .await
                    .map(|found| found.into_iter().next());
                ("your status".to_string(), None, result)
            }
            StatusCommand::Set(state) => {
                // The presence is asked for again afterwards, so the
                // bar at the top of the window shows the new state
                // straight away rather than at the next poll.
                let result = match client.set_presence(&me, &state, None).await {
                    Ok(()) => client
                        .presences(std::slice::from_ref(&me))
                        .await
                        .map(|found| found.into_iter().next()),
                    Err(err) => Err(err),
                };
                (state, None, result)
            }
            StatusCommand::Message(text) => {
                let result = client.set_status_message(&me, &text).await.map(|()| None);
                (text.clone(), Some(text), result)
            }
            StatusCommand::Clear => {
                let result = client.set_status_message(&me, "").await.map(|()| None);
                (
                    "the status message is gone".to_string(),
                    Some(String::new()),
                    result,
                )
            }
        };
        let (presence, error) = match result {
            Ok(presence) => (presence, None),
            Err(err) => (None, Some(needs_scope(&err, "Presence.ReadWrite", false))),
        };
        drop(tx.send(AppEvent::Status {
            label,
            message,
            presence,
            error,
        }));
    });
}

/// Set your own presence and status message.
///
/// Only what changed is sent: the presence when the cursor moved, and
/// the message when the words were touched.
fn set_own_status(app: &mut App, ctx: &Ctx, state: Option<String>, message: Option<String>) {
    let Some(client) = &ctx.client else {
        app.toast(ToastKind::Info, "Demo", "status needs a real account");
        return;
    };
    let Some(me) = app.me.clone() else {
        return;
    };
    if state.is_none() && message.is_none() {
        return;
    }
    if let Some(state) = &state {
        // The session is put again while the app runs, so the state
        // the person chose does not lapse.
        app.my_presence_state = Some(state.clone());
    }
    app.busy = true;
    app.status = "setting the status".to_string();
    let tx = ctx.tx.clone();
    let client = client.clone();
    tokio::spawn(async move {
        let result = apply_status(&client, &me, state.as_deref(), message.as_deref()).await;
        let label = state.clone().unwrap_or_default();
        // The presence is asked for again, so the bar at the top of the
        // window shows the new state straight away.
        let (presence, error) = match result {
            Ok(()) => match client.presences(std::slice::from_ref(&me)).await {
                Ok(found) => (found.into_iter().next(), None),
                Err(err) => (None, Some(needs_scope(&err, "Presence.ReadWrite", false))),
            },
            Err(err) => (None, Some(needs_scope(&err, "Presence.ReadWrite", false))),
        };
        drop(tx.send(AppEvent::Status {
            label,
            message,
            presence,
            error,
        }));
    });
}

/// Put the presence and the message to Graph.
async fn apply_status(
    client: &TeamsClient,
    me: &str,
    state: Option<&str>,
    message: Option<&str>,
) -> boomslang::error::Result<()> {
    if let Some(state) = state {
        client.set_presence(me, state, None).await?;
    }
    if let Some(message) = message {
        client.set_status_message(me, message).await?;
    }
    Ok(())
}

/// The named theme, or the next one.
fn change_theme(app: &mut App, name: Option<String>) {
    let Some(name) = name else {
        app.set_theme(theme::next(&app.theme));
        return;
    };
    if let Some(theme) = theme::named(&name) {
        app.set_theme(theme);
    } else {
        app.fail(format!("no theme called “{name}”"));
    }
}

/// The named motion level, or the next one.
fn change_motion(app: &mut App, level: Option<&str>) {
    app.motion = level.map_or_else(|| app.motion.next(), Motion::parse);
    app.toast(
        ToastKind::Info,
        format!("Motion · {}", app.motion.name()),
        match app.motion {
            Motion::Full => "everything moves",
            Motion::Reduced => "transitions only",
            Motion::Off => "nothing moves",
        },
    );
}

fn toggle_pin(app: &mut App) {
    let Some(pinned) = app.toggle_pin() else {
        app.fail("select a chat first");
        return;
    };
    let label = app
        .selected_chat()
        .map_or_else(String::new, |c| app.label(c));
    if pinned {
        app.toast(ToastKind::Success, "Pinned", label);
    } else {
        app.toast(ToastKind::Info, "Unpinned", label);
    }
}

/// The tenant to name when the chat is acted on for the signed-in
/// person.
///
/// Graph wants the home tenant of the person the request is made for,
/// and refuses the request without one. The member list knows it
/// exactly; a meeting chat does not always list its people, so the
/// person's own tenant is learned from another chat they are in; and a
/// chat that names a tenant of its own is the last word.
fn person_tenant<'a>(app: &'a App, chat: &'a Chat, me: &str) -> Option<&'a str> {
    chat.member_tenant(me)
        .or_else(|| app.my_tenant())
        .or(chat.tenant_id.as_deref())
}

fn toggle_hidden(app: &mut App, ctx: &Ctx) {
    let Some(chat) = app.selected_chat().cloned() else {
        app.fail("select a chat first");
        return;
    };
    if chat.is_channel() {
        app.toast(
            ToastKind::Info,
            "Channels can't be hidden",
            "p pins the ones you use",
        );
        return;
    }
    let Some(me) = app.me.clone() else {
        app.fail("still finding out who you are; try again in a moment");
        return;
    };
    // Graph refuses a hiding request that does not name the tenant,
    // so the tenant is settled before the chat is hidden here: a request
    // that cannot succeed must not make the list lie. A workspace with
    // no client behind it never reaches Graph and needs no tenant.
    let tenant = if ctx.client.is_some() {
        let Some(tenant) = person_tenant(app, &chat, &me) else {
            app.fail("this chat does not say which tenant you are in, so it cannot be hidden");
            return;
        };
        Some(tenant.to_string())
    } else {
        None
    };
    let hidden = !chat.is_hidden();
    let label = app.label(&chat);
    // Show the result now; a refusal puts it back.
    app.set_hidden(&chat.id, hidden);
    if hidden {
        app.toast(
            ToastKind::Info,
            format!("Hid {label}"),
            "it comes back when someone writes; f finds it, x shows it",
        );
    } else {
        app.toast(
            ToastKind::Success,
            format!("{label} is back in the list"),
            "",
        );
    }
    if let (Some(client), Some(tenant)) = (&ctx.client, tenant) {
        let user = UserIdentity {
            id: me,
            tenant_id: tenant,
        };
        spawn_hide(client.clone(), ctx.tx.clone(), chat.id, user, hidden);
    }
}

fn ask_leave(app: &mut App) {
    let Some(chat) = app.selected_chat().cloned() else {
        app.fail("select a chat first");
        return;
    };
    if chat.is_channel() {
        app.toast(ToastKind::Info, "Leaving channels isn't supported yet", "");
        return;
    }
    if !chat.can_leave() {
        app.toast(
            ToastKind::Info,
            "A one-on-one chat can't be left",
            "x hides it instead",
        );
        return;
    }
    let label = app.label(&chat);
    open_overlay(
        app,
        Overlay::Confirm(Confirm {
            title: format!("Leave {label}?"),
            detail: "You'll stop getting its messages, and only someone in it can add you back. \
                     To tidy it away without leaving, press x to hide it instead."
                .to_string(),
            then: Confirmed::Leave(chat.id),
        }),
    );
}

/// Whether the keys that act on a message can work on the open chat.
///
/// A channel keeps its messages and its endpoints of its own, and the
/// write verbs here are for chats.
fn message_keys_work(app: &mut App) -> bool {
    let Some(chat) = app.selected_chat().cloned() else {
        app.fail("select a chat first");
        return false;
    };
    if chat.is_channel() {
        app.toast(
            ToastKind::Info,
            "Not in a chat",
            "this works in a chat, not in a channel",
        );
        return false;
    }
    true
}

/// Offer the reactions for the message under the cursor.
fn open_reactions(app: &mut App) {
    if !message_keys_work(app) {
        return;
    }
    if app.focused_message().is_none() {
        app.toast(
            ToastKind::Info,
            "No message",
            "there is nothing under the cursor",
        );
        return;
    }
    app.overlay = Overlay::Reactions(ReactionPicker::new());
    app.cue(Cue::Overlay);
}

/// Ask before deleting the message under the cursor.
fn ask_delete(app: &mut App) {
    if !message_keys_work(app) {
        return;
    }
    let Some(message) = app.focused_message().cloned() else {
        app.toast(
            ToastKind::Info,
            "No message",
            "there is nothing under the cursor",
        );
        return;
    };
    let Some(me) = app.me.as_deref() else {
        app.fail("nobody is signed in");
        return;
    };
    if message.author_id() != Some(me) {
        app.toast(
            ToastKind::Info,
            "Not your message",
            "only a message of your own can be deleted",
        );
        return;
    }
    let Some(chat_id) = app.selected_chat_id() else {
        return;
    };
    let preview = message.text().replace('\n', " ");
    open_overlay(
        app,
        Overlay::Confirm(Confirm {
            title: "Delete this message?".to_string(),
            detail: format!(
                "“{}” will go. Teams keeps it for a while, so it can be brought back.",
                truncate(&preview, 60)
            ),
            then: Confirmed::Delete {
                chat_id,
                message_id: message.id,
            },
        }),
    );
}

/// Answer the message under the cursor.
fn quote_focused(app: &mut App) {
    if !message_keys_work(app) {
        return;
    }
    let Some(message) = app.focused_message().cloned() else {
        app.toast(
            ToastKind::Info,
            "No message",
            "there is nothing under the cursor",
        );
        return;
    };
    app.quote = Some(message.id);
    app.focus = Focus::Compose;
}

/// Move the cursor over the messages, asking for more history when it
/// reaches the oldest one held.
fn move_focus(app: &mut App, step: isize) -> Option<Action> {
    app.focus_step(step);
    older_wanted(app, step < 0)
}

/// Put the cursor on the oldest or the newest message.
fn focus_edge(app: &mut App, newest: bool) -> Option<Action> {
    app.focus_edge(newest);
    older_wanted(app, !newest)
}

/// Whether more history should be fetched: the cursor is on the
/// oldest message held, and there is more behind it.
fn older_wanted(app: &App, backwards: bool) -> Option<Action> {
    if backwards && app.at_oldest_message() {
        return Some(Action::LoadOlder);
    }
    None
}

/// React to the message under the cursor.
///
/// A reaction the signed-in person has already left is taken back, so
/// the same key does both.
fn react(app: &mut App, ctx: &Ctx, reaction: &str) {
    let Some(chat_id) = app.selected_chat_id() else {
        app.fail("select a chat first");
        return;
    };
    let Some(message) = app.focused_message().cloned() else {
        app.toast(
            ToastKind::Info,
            "No message",
            "there is nothing under the cursor",
        );
        return;
    };
    let Some(me) = app.me.clone() else {
        app.fail("nobody is signed in");
        return;
    };
    let leave = !message.has_reaction(&me, reaction);
    let Some(client) = &ctx.client else {
        // The demo keeps the reaction to itself.
        app.cache
            .set_reaction(&chat_id, &message.id, reaction, &me, leave);
        return;
    };
    spawn_react(
        client.clone(),
        ctx.tx.clone(),
        chat_id,
        message.id,
        reaction.to_string(),
        leave,
    );
}

/// Delete a message of the signed-in person's own.
fn delete_message(app: &mut App, ctx: &Ctx, chat_id: String, message_id: String) {
    let Some(me) = app.me.clone() else {
        app.fail("nobody is signed in");
        return;
    };
    let Some(client) = &ctx.client else {
        // The demo deletes it here and now.
        app.cache.delete_message(&chat_id, &message_id);
        app.focus_step(1);
        return;
    };
    spawn_delete(client.clone(), ctx.tx.clone(), me, chat_id, message_id);
}
fn leave(app: &mut App, ctx: &Ctx, chat_id: String) {
    let membership = app
        .chats()
        .iter()
        .find(|c| c.id == chat_id)
        .zip(app.me.as_deref())
        .and_then(|(chat, me)| chat.member(me))
        .and_then(|m| m.id.clone());
    match (&ctx.client, membership) {
        (None, _) => apply_event(app, AppEvent::Left(chat_id)),
        (Some(client), Some(membership)) => {
            app.toast(ToastKind::Info, "Leaving the chat…", "");
            spawn_leave(client.clone(), ctx.tx.clone(), chat_id, membership);
        }
        (Some(_), None) => {
            app.fail("could not find your membership in that chat; refresh and try again");
        }
    }
}

/// Open a link in the browser.
fn open_href(app: &mut App, href: &str) {
    if open_in_browser(href) {
        app.toast(ToastKind::Success, "Opened in your browser", href);
    } else {
        app.fail(format!("could not open {href}"));
    }
}

/// Open the newest link on screen in the browser.
fn open_link(app: &mut App) {
    let Some(href) = app.links.last().map(|link| link.href.clone()) else {
        app.toast(
            ToastKind::Info,
            "No link on screen",
            "scroll to one and press o",
        );
        return;
    };
    open_href(app, &href);
}

/// Fetch a chat's newest page, unless a fetch is already on its way.
fn request_latest(app: &mut App, ctx: &Ctx, chat_id: String) {
    let Some(client) = &ctx.client else {
        return;
    };
    let channel = channel_of(app, &chat_id);
    if app.loading.insert(chat_id.clone()) {
        spawn_messages(client.clone(), ctx.tx.clone(), chat_id, channel);
    }
}

/// Where a list entry lives, when it is a channel.
fn channel_of(app: &App, chat_id: &str) -> Option<ChannelRef> {
    app.chats()
        .iter()
        .find(|c| c.id == chat_id)
        .and_then(|c| c.channel.clone())
}

/// Fetch the page above the selected chat's oldest held message.
fn request_older(app: &mut App, ctx: &Ctx) {
    let Some(chat_id) = app.selected_chat_id() else {
        return;
    };
    let Some(client) = &ctx.client else {
        // The demo's history starts where it starts.
        app.cache.merge_older(&chat_id, MessagePage::default());
        return;
    };
    match app.selected_history().map(|h| h.older.clone()) {
        Some(Older::More(link)) => {
            let channel = channel_of(app, &chat_id).is_some();
            if app.loading_older.insert(chat_id.clone()) {
                spawn_older(client.clone(), ctx.tx.clone(), chat_id, link, channel);
            }
        }
        // Where older history lives is learnt from the newest page.
        Some(Older::Unknown) | None => request_latest(app, ctx, chat_id),
        Some(Older::Done) => {}
    }
}

/// Turn an API failure into something worth reading.
fn describe(err: &boomslang::error::Error) -> String {
    if err.needs_reauth() {
        format!("{err} — sign in again with \"boomslang login\"")
    } else {
        err.to_string()
    }
}

/// The event a failed call turns into.
fn failed(err: &boomslang::error::Error) -> AppEvent {
    throttled(err).unwrap_or_else(|| AppEvent::Failed(describe(err)))
}

/// The event a rate limit turns into.
///
/// A rate limit is not a failure but an instruction, and it carries
/// how long to wait, so it is not dressed up as an error.
fn throttled(err: &boomslang::error::Error) -> Option<AppEvent> {
    match err {
        boomslang::error::Error::Throttled { after, message } => Some(AppEvent::Throttled {
            after: *after,
            message: message.clone(),
            chat_id: None,
        }),
        _ => None,
    }
}

/// What to say when a call was told to wait.
fn throttle_message(err: &boomslang::error::Error) -> Option<String> {
    match err {
        boomslang::error::Error::Throttled { after, message } => {
            Some(format!("{message} — trying again in {}", wait_text(*after)))
        }
        _ => None,
    }
}

/// How long a wait is, in the words a person would use.
fn wait_text(after: Duration) -> String {
    let secs = after.as_secs();
    if secs < 60 {
        return format!("{secs}s");
    }
    let mins = secs / 60;
    let rest = secs % 60;
    if rest == 0 {
        format!("{mins}m")
    } else {
        format!("{mins}m {rest}s")
    }
}

/// The ids held for a chat.
fn held_ids(app: &App, chat_id: &str) -> HashSet<String> {
    app.cache.history(chat_id).map_or_else(HashSet::new, |h| {
        h.messages.iter().map(|m| m.id.clone()).collect()
    })
}

/// A fresh chat list arrived.
fn chats_arrived(app: &mut App, chats: Vec<Chat>) {
    let before: HashMap<String, Option<Timestamp>> = app
        .chats()
        .iter()
        .map(|c| (c.id.clone(), c.last_activity()))
        .collect();
    let was_live = app.live;
    app.busy = false;
    app.error = None;
    app.live = true;
    app.last_sync = Some(Instant::now());
    app.set_chat_list(chats);
    let count = app.chats().iter().filter(|c| !c.is_channel()).count();
    app.status = format!("{count} chats");
    if was_live {
        announce(app, &before);
    }
    if app.selected_history().is_none() && app.pending_load.is_none() {
        app.pending_load = Some(Instant::now());
    }
}

/// A chat's newest page arrived: merge it, and make what is new to the
/// open chat glow, count below the fold and notify.
fn messages_arrived(app: &mut App, chat_id: &str, page: MessagePage) {
    app.loading.remove(chat_id);
    let before = held_ids(app, chat_id);
    app.cache.merge_latest(chat_id, page);
    let selected = app.selected_chat_id().as_deref() == Some(chat_id);
    if !before.is_empty() && selected {
        let me = app.me.clone();
        let added: Vec<String> = app.cache.history(chat_id).map_or_else(Vec::new, |h| {
            h.messages
                .iter()
                .filter(|m| !before.contains(&m.id) && m.author_id() != me.as_deref())
                .map(|m| m.id.clone())
                .collect()
        });
        if !added.is_empty() {
            if app.scroll > 0 {
                app.new_below += added.len();
            }
            if !app.term_focused {
                app.notifier.send(
                    "boomslang",
                    &format!("{} new in the open chat", added.len()),
                );
            }
            app.freshen(added);
        }
    }
    if selected && app.term_focused {
        app.mark_selected_seen();
    }
}

/// The changed messages arrived: merge them, and make what is new to
/// the open chat glow, count below the fold and notify.
/// The delta query was refused: the app registration has not been
/// given the permission, so each chat's page is fetched from now on.
///
/// What the service said is kept in the message and in the log, so the
/// reason is not lost behind a summary of it.
fn delta_refused(app: &mut App, detail: &str) {
    app.delta_works = false;
    tracing::warn!(%detail, "the delta query was refused");
    app.fail(format!(
        "the app registration has not been given Chat.Read.All — the service says: {detail}. \
         Each chat's page is fetched instead",
    ));
}

fn delta_arrived(app: &mut App, round: DeltaRound) {
    app.cache.set_delta_cursor(round.cursor);
    let selected = app.selected_chat_id();
    let before = selected
        .as_deref()
        .map_or_else(HashSet::new, |id| held_ids(app, id));
    app.cache.merge_changed(round.messages);
    let Some(chat_id) = selected else {
        return;
    };
    if !before.is_empty() {
        let me = app.me.clone();
        let added: Vec<String> = app.cache.history(&chat_id).map_or_else(Vec::new, |h| {
            h.messages
                .iter()
                .filter(|m| !before.contains(&m.id) && m.author_id() != me.as_deref())
                .map(|m| m.id.clone())
                .collect()
        });
        if !added.is_empty() {
            if app.scroll > 0 {
                app.new_below += added.len();
            }
            if !app.term_focused {
                app.notifier.send(
                    "boomslang",
                    &format!("{} new in the open chat", added.len()),
                );
            }
            app.freshen(added);
        }
    }
    if app.term_focused {
        app.mark_selected_seen();
    }
}

/// Toast (and, in the background, notify) chats that gained a message
/// from someone else since the last refresh.
fn announce(app: &mut App, before: &HashMap<String, Option<Timestamp>>) {
    let me = app.me.clone();
    let selected = app.selected_chat_id();
    let mut news: Vec<(String, String)> = Vec::new();
    for chat in app.chats() {
        let Some(previous) = before.get(&chat.id) else {
            continue;
        };
        let newer = match (chat.last_activity(), previous) {
            (Some(now), Some(then)) => now > *then,
            (Some(_), None) => true,
            _ => false,
        };
        let Some(last) = chat.last_message.as_ref() else {
            continue;
        };
        if !newer || last.is_event() || last.author_id() == me.as_deref() {
            continue;
        }
        if Some(&chat.id) == selected.as_ref() && app.term_focused {
            continue;
        }
        let label = app.label(chat);
        let author = last.author();
        let title = if chat.conversation_type.as_deref() == Some("oneOnOne") {
            author
        } else {
            format!("{author} · {label}")
        };
        news.push((title, last.text().replace('\n', " ")));
    }
    if news.len() > 3 {
        let summary = format!("{} chats have new messages", news.len());
        app.toast(
            ToastKind::Message,
            summary.clone(),
            "press n to jump to the next",
        );
        if !app.term_focused {
            app.notifier.send("boomslang", &summary);
        }
        return;
    }
    for (title, body) in news {
        if !app.term_focused {
            app.notifier.send(&title, &body);
        }
        app.toast(ToastKind::Message, title, body);
    }
}

fn apply_event(app: &mut App, event: AppEvent) {
    match event {
        AppEvent::Me(profile) => {
            app.cache.set_user(&profile.id);
            app.me = Some(profile.id);
            app.me_name = profile.display_name;
            // A cache from another account was just emptied.
            app.set_chats(app.cache.chats.clone());
        }
        AppEvent::Chats(chats) => chats_arrived(app, chats),
        AppEvent::Messages(chat_id, page) => messages_arrived(app, &chat_id, page),
        AppEvent::MessagesFailed(chat_id, message) => {
            app.loading.remove(&chat_id);
            app.fail(message);
        }
        AppEvent::Older(chat_id, page) => {
            app.loading_older.remove(&chat_id);
            app.cache.merge_older(&chat_id, page);
        }
        AppEvent::OlderFailed(chat_id, message) => {
            app.loading_older.remove(&chat_id);
            app.cache.forget_older(&chat_id);
            app.fail(message);
        }
        AppEvent::Sent(outgoing, chat_id, message) => {
            sent_arrived(app, outgoing, &chat_id, message);
        }
        AppEvent::SendFailed(outgoing, message) => {
            if let Some(lost) = app.dequeue(outgoing)
                && app.compose.text().is_empty()
            {
                // Give the words back rather than lose them.
                app.compose.set(&lost.text);
                app.quote = lost.quote;
                // And the files that went with them.
                if !lost.attachments.is_empty() {
                    app.attachments = lost.attachments;
                    app.staged_for = app.selected_chat_id();
                }
            }
            app.fail(format!("not sent: {message}"));
        }
        AppEvent::Status {
            label,
            message,
            presence,
            error,
        } => status_arrived(app, label, message, presence, error),
        AppEvent::Presence(presences) => presence_arrived(app, presences),
        AppEvent::Call(call) => {
            app.busy = false;
            app.status = format!("call {} is {}", call.id, call.state());
            app.toast(ToastKind::Info, "Call", app.status.clone());
        }
        AppEvent::Channels(channels) => {
            app.set_channel_list(channels);
            if app.selected_history().is_none() && app.pending_load.is_none() {
                app.pending_load = Some(Instant::now());
            }
        }
        AppEvent::HideFailed(chat_id, hidden, message) => {
            app.set_hidden(&chat_id, !hidden);
            app.fail(message);
        }
        AppEvent::Reacted(chat_id, message_id, reaction, leave) => {
            reaction_left(app, &chat_id, &message_id, &reaction, leave);
        }
        AppEvent::Deleted(chat_id, message_id) => {
            message_deleted(app, &chat_id, &message_id);
        }
        AppEvent::Left(chat_id) => {
            let label = app
                .chats()
                .iter()
                .find(|c| c.id == chat_id)
                .map_or_else(|| "the chat".to_string(), |c| app.label(c));
            app.remove_chat(&chat_id);
            app.toast(ToastKind::Success, format!("Left {label}"), "");
        }
        AppEvent::Image(url, thumb, link) => picture_arrived(app, url, Some((thumb, link))),
        AppEvent::ImageFailed(url) => picture_arrived(app, url, None),
        AppEvent::Delta(round) => delta_arrived(app, round),
        AppEvent::DeltaRefused(detail) => delta_refused(app, &detail),
        AppEvent::ChatCreated(chat, message) => chat_created(app, &chat, *message),
        AppEvent::NewChatFailed(reason, text, attachments) => {
            app.compose.set(&text);
            if !attachments.is_empty() {
                app.attachments = attachments;
                app.staged_for = app.selected_chat_id();
            }
            app.fail(reason);
        }
        AppEvent::Throttled {
            after,
            message,
            chat_id,
        } => {
            throttled_arrived(app, after, &message, chat_id);
        }
        AppEvent::Failed(message) => {
            app.busy = false;
            app.fail(message);
        }
    }
}

/// A reaction was left on a message, or taken back.
fn reaction_left(app: &mut App, chat_id: &str, message_id: &str, reaction: &str, leave: bool) {
    let Some(me) = app.me.clone() else {
        return;
    };
    app.cache
        .set_reaction(chat_id, message_id, reaction, &me, leave);
}

/// A message was deleted.
fn message_deleted(app: &mut App, chat_id: &str, message_id: &str) {
    app.cache.delete_message(chat_id, message_id);
    // The cursor moves on to the next message.
    app.focus_step(1);
}

/// A picture in a message arrived, or did not.
fn picture_arrived(app: &mut App, url: String, thumb: Option<(Thumb, Option<String>)>) {
    app.image_loading.remove(&url);
    if let Some((thumb, link)) = thumb {
        app.image_failed.remove(&url);
        app.images.put(&url, thumb, link);
    } else {
        app.image_failed.insert(url);
    }
}

/// A message that was sent has arrived.
fn sent_arrived(app: &mut App, outgoing: u64, chat_id: &str, message: Box<ChatMessage>) {
    app.dequeue(outgoing);
    app.status = "sent".to_string();
    let id = message.id.clone();
    match message.reply_to_id.clone() {
        Some(root) => {
            if !app.cache.push_reply(chat_id, &root, *message) {
                // The thread is not held; fetch it with the reply.
                app.pending_load = Some(Instant::now());
            }
        }
        None => app.cache.push_sent(chat_id, *message),
    }
    app.freshen([id]);
}

/// The service asked us to slow down.
fn throttled_arrived(app: &mut App, after: Duration, message: &str, chat_id: Option<String>) {
    // The chat that was being fetched is free to be fetched
    // again once the wait is over.
    if let Some(chat_id) = chat_id {
        app.loading.remove(&chat_id);
    }
    app.busy = false;
    app.status = format!("rate limited — trying again in {}", wait_text(after));
    app.toast(
        ToastKind::Error,
        "Rate limited",
        format!("{message} — trying again in {}", wait_text(after)),
    );
}

/// Fetch the pictures the open chat shows.
///
/// Teams keeps a pasted picture as hosted content and links to it from
/// the message body; the bytes come down in the background, so the
/// conversation stays responsive while they do.
fn request_images(app: &mut App, ctx: &Ctx) {
    let Some(client) = ctx.client.clone() else {
        return;
    };
    let Some(chat_id) = app.selected_chat_id() else {
        return;
    };
    let Some(history) = app.selected_history() else {
        return;
    };
    let count = history.messages.len();
    if app.image_scan.as_ref() == Some(&(chat_id.clone(), count)) {
        // Nothing new to look at since the last time round.
        return;
    }
    let urls: Vec<String> = history
        .messages
        .iter()
        .flat_map(boomslang::api::chats::ChatMessage::images)
        .collect();
    app.image_scan = Some((chat_id, count));
    let mode = app.picture_mode;
    let dir = boomslang::images::picture_dir();
    for url in urls {
        if app.images.get(&url).is_some()
            || app.image_loading.contains(&url)
            || app.image_failed.contains(&url)
        {
            continue;
        }
        app.image_loading.insert(url.clone());
        let tx = ctx.tx.clone();
        let client = client.clone();
        let dir = dir.clone();
        tokio::spawn(async move {
            let event = match client.image_bytes(&url).await {
                Ok(bytes) => match boomslang::images::decode(&bytes) {
                    Ok(thumb) => {
                        // The picture is kept on disk, so that a link
                        // to it can be offered.
                        let link = match (mode, dir.as_ref()) {
                            (Pictures::Both | Pictures::Link, Some(dir)) => {
                                boomslang::images::save_picture(
                                    dir,
                                    &boomslang::images::file_name(&url, &bytes),
                                    &bytes,
                                )
                            }
                            _ => None,
                        };
                        AppEvent::Image(url, thumb, link)
                    }
                    Err(_) => AppEvent::ImageFailed(url),
                },
                Err(_) => AppEvent::ImageFailed(url),
            };
            let _ = tx.send(event);
        });
    }
}

/// A chat was made, and the first message is in it.
fn chat_created(app: &mut App, chat: &Chat, message: ChatMessage) {
    app.cancel_new_chat();
    app.add_chat(chat);
    let id = message.id.clone();
    app.cache.push_sent(&chat.id, message);
    app.freshen([id]);
    app.focus = Focus::Messages;
    app.status = "sent".to_string();
}

/// An error from a call that needs a permission the default sign-in does
/// not ask for, with what to do about a refusal.
fn needs_scope(err: &boomslang::error::Error, scope: &str, admin: bool) -> String {
    let refused = matches!(
        err,
        boomslang::error::Error::Api {
            status: 403,
            code: _,
            message: _
        }
    );
    if !refused {
        return describe(err);
    }
    let consent = if admin {
        " (it needs an administrator's consent)"
    } else {
        ""
    };
    format!(
        "{} — this needs the {scope} permission{consent}: add it to scopes under [auth] in config.toml, then run \"boomslang login\"",
        describe(err)
    )
}

fn spawn_me(client: Arc<TeamsClient>, tx: mpsc::UnboundedSender<AppEvent>) {
    tokio::spawn(async move {
        // Without it, chats still work; they just name you too.
        if let Ok(profile) = client.me().await {
            drop(tx.send(AppEvent::Me(profile)));
        }
    });
}

/// The ids of the people in `chats`, for the presence call.
///
/// getPresencesByUserId takes at most 650 ids per call.
fn presence_ids(chats: &[Chat]) -> Vec<String> {
    let mut ids: Vec<String> = chats
        .iter()
        .flat_map(|chat| chat.members.iter().filter_map(|m| m.user_id.clone()))
        .collect();
    ids.sort();
    ids.dedup();
    ids.truncate(650);
    ids
}

/// Fetch the messages that changed in every chat.
fn spawn_delta(
    client: Arc<TeamsClient>,
    tx: mpsc::UnboundedSender<AppEvent>,
    user_id: String,
    cursor: Option<String>,
) {
    tokio::spawn(async move {
        match client.delta_messages(&user_id, cursor.as_deref()).await {
            Ok(round) => {
                tracing::info!(
                    messages = round.messages.len(),
                    more = round.cursor.is_some(),
                    "the delta round"
                );
                drop(tx.send(AppEvent::Delta(round)));
            }
            Err(err) => {
                // A refusal that is not a rate limit means the app
                // registration has not been given the permission, and
                // asking again will not help.
                if let boomslang::error::Error::Api {
                    status: 403,
                    code,
                    message,
                } = &err
                {
                    drop(tx.send(AppEvent::DeltaRefused(format!("{code}: {message}"))));
                    return;
                }
                if let Some(event) = throttled(&err) {
                    drop(tx.send(event));
                }
            }
        }
    });
}

/// Fetch the chat list, and the presence of the people in it when
/// `presence` is true.
fn spawn_refresh(client: Arc<TeamsClient>, tx: mpsc::UnboundedSender<AppEvent>, presence: bool) {
    tokio::spawn(async move {
        match client.chats().await {
            Ok(chats) => {
                let ids = if presence {
                    presence_ids(&chats)
                } else {
                    Vec::new()
                };
                drop(tx.send(AppEvent::Chats(chats)));
                if !ids.is_empty() {
                    match client.presences(&ids).await {
                        Ok(presences) => drop(tx.send(AppEvent::Presence(presences))),
                        // A refusal to say who is online is not worth
                        // a toast; a rate limit is, because it is
                        // about every other call as well.
                        Err(err) => {
                            if let Some(event) = throttled(&err) {
                                drop(tx.send(event));
                            }
                        }
                    }
                }
            }
            Err(err) => {
                drop(tx.send(failed(&err)));
            }
        }
    });
}

/// Fetch the presence of the people in `ids`, and nothing else.
fn spawn_presence(client: Arc<TeamsClient>, tx: mpsc::UnboundedSender<AppEvent>, ids: Vec<String>) {
    tokio::spawn(async move {
        if ids.is_empty() {
            return;
        }
        match client.presences(&ids).await {
            Ok(presences) => drop(tx.send(AppEvent::Presence(presences))),
            Err(err) => {
                if let Some(event) = throttled(&err) {
                    drop(tx.send(event));
                }
            }
        }
    });
}

fn spawn_messages(
    client: Arc<TeamsClient>,
    tx: mpsc::UnboundedSender<AppEvent>,
    chat_id: String,
    channel: Option<ChannelRef>,
) {
    tokio::spawn(async move {
        let fetched = match &channel {
            Some(channel) => client.channel_threads(channel).await,
            None => client.messages(&chat_id).await,
        };
        let event = match fetched {
            Ok(page) => AppEvent::Messages(chat_id, page),
            Err(err) => match &err {
                // The chat is free to be fetched again once the wait
                // is over, so it is let go of here.
                boomslang::error::Error::Throttled { after, message } => AppEvent::Throttled {
                    after: *after,
                    message: message.clone(),
                    chat_id: Some(chat_id),
                },
                _ if channel.is_some() => AppEvent::MessagesFailed(
                    chat_id,
                    needs_scope(&err, "ChannelMessage.Read.All", true),
                ),
                _ => AppEvent::MessagesFailed(chat_id, describe(&err)),
            },
        };
        drop(tx.send(event));
    });
}

fn spawn_older(
    client: Arc<TeamsClient>,
    tx: mpsc::UnboundedSender<AppEvent>,
    chat_id: String,
    link: String,
    channel: bool,
) {
    tokio::spawn(async move {
        let fetched = if channel {
            client.older_threads(&link).await
        } else {
            client.older_messages(&link).await
        };
        let event = match fetched {
            Ok(page) => AppEvent::Older(chat_id, page),
            Err(err) => AppEvent::OlderFailed(
                chat_id,
                throttle_message(&err).unwrap_or_else(|| describe(&err)),
            ),
        };
        drop(tx.send(event));
    });
}

fn spawn_channels(client: Arc<TeamsClient>, tx: mpsc::UnboundedSender<AppEvent>) {
    tokio::spawn(async move {
        let event = match client.channels().await {
            Ok(channels) => AppEvent::Channels(channels),
            Err(err) => throttled(&err).unwrap_or_else(|| {
                AppEvent::Failed(needs_scope(
                    &err,
                    "Team.ReadBasic.All and Channel.ReadBasic.All",
                    false,
                ))
            }),
        };
        drop(tx.send(event));
    });
}

fn spawn_post(
    client: Arc<TeamsClient>,
    tx: mpsc::UnboundedSender<AppEvent>,
    outgoing: u64,
    channel: ChannelRef,
    reply_to: Option<String>,
    message: OutgoingMessage,
) {
    tokio::spawn(async move {
        let event = match client
            .post_to_channel(&channel, reply_to.as_deref(), &message)
            .await
        {
            Ok(message) => AppEvent::Sent(outgoing, channel.channel_id, Box::new(message)),
            Err(err) => AppEvent::SendFailed(
                outgoing,
                throttle_message(&err)
                    .unwrap_or_else(|| needs_scope(&err, "ChannelMessage.Send", false)),
            ),
        };
        drop(tx.send(event));
    });
}

fn spawn_send(
    client: Arc<TeamsClient>,
    tx: mpsc::UnboundedSender<AppEvent>,
    outgoing: u64,
    chat_id: String,
    message: OutgoingMessage,
) {
    tokio::spawn(async move {
        let event = match client.send_message(&chat_id, &message).await {
            Ok(message) => AppEvent::Sent(outgoing, chat_id, Box::new(message)),
            Err(err) => AppEvent::SendFailed(
                outgoing,
                throttle_message(&err).unwrap_or_else(|| describe(&err)),
            ),
        };
        drop(tx.send(event));
    });
}

/// Send a reply that quotes another message.
fn spawn_reply_with_quote(
    client: Arc<TeamsClient>,
    tx: mpsc::UnboundedSender<AppEvent>,
    outgoing: u64,
    chat_id: String,
    quoted: String,
    message: OutgoingMessage,
) {
    tokio::spawn(async move {
        let event = match client
            .reply_with_quote(&chat_id, &[quoted], &message.body)
            .await
        {
            Ok(message) => AppEvent::Sent(outgoing, chat_id, Box::new(message)),
            Err(err) => AppEvent::SendFailed(
                outgoing,
                throttle_message(&err).unwrap_or_else(|| describe(&err)),
            ),
        };
        drop(tx.send(event));
    });
}

/// React to a message, or take the reaction back.
fn spawn_react(
    client: Arc<TeamsClient>,
    tx: mpsc::UnboundedSender<AppEvent>,
    chat_id: String,
    message_id: String,
    reaction: String,
    leave: bool,
) {
    tokio::spawn(async move {
        let result = if leave {
            client.set_reaction(&chat_id, &message_id, &reaction).await
        } else {
            client
                .unset_reaction(&chat_id, &message_id, &reaction)
                .await
        };
        let event = match result {
            Ok(()) => AppEvent::Reacted(chat_id, message_id, reaction, leave),
            Err(err) => AppEvent::Failed(needs_scope(&err, "ChatMessage.Send", false)),
        };
        drop(tx.send(event));
    });
}

/// Delete a message of the signed-in person's own.
fn spawn_delete(
    client: Arc<TeamsClient>,
    tx: mpsc::UnboundedSender<AppEvent>,
    user_id: String,
    chat_id: String,
    message_id: String,
) {
    tokio::spawn(async move {
        let event = match client.delete_message(&user_id, &chat_id, &message_id).await {
            Ok(()) => AppEvent::Deleted(chat_id, message_id),
            Err(err) => AppEvent::Failed(needs_scope(&err, "Chat.ReadWrite", false)),
        };
        drop(tx.send(event));
    });
}
fn spawn_hide(
    client: Arc<TeamsClient>,
    tx: mpsc::UnboundedSender<AppEvent>,
    chat_id: String,
    user: UserIdentity,
    hidden: bool,
) {
    tokio::spawn(async move {
        if let Err(err) = client.set_chat_hidden(&chat_id, &user, hidden).await {
            let message = hide_failure(&err);
            drop(tx.send(AppEvent::HideFailed(chat_id, hidden, message)));
        }
    });
}

/// What to say when hiding or showing a chat failed.
///
/// Graph refuses to hide a chat that is pinned in Teams, and there is no
/// API that can unpin one, so that refusal has to point at the Teams
/// client rather than at a permission the app could ask for.
fn hide_failure(err: &boomslang::error::Error) -> String {
    if let boomslang::error::Error::Api {
        code: _,
        message,
        status,
    } = err
    {
        if message.contains("is pinned for the user") {
            return "it is pinned in Teams: unpin it there first, then hide it again".to_string();
        }
        if *status == 404 {
            return "Teams no longer has this chat".to_string();
        }
    }
    needs_scope(err, "Chat.ReadWrite", false)
}

fn spawn_leave(
    client: Arc<TeamsClient>,
    tx: mpsc::UnboundedSender<AppEvent>,
    chat_id: String,
    membership_id: String,
) {
    tokio::spawn(async move {
        let event = match client.leave_chat(&chat_id, &membership_id).await {
            Ok(()) => AppEvent::Left(chat_id),
            Err(err) => AppEvent::Failed(needs_scope(&err, "ChatMember.ReadWrite", true)),
        };
        drop(tx.send(event));
    });
}

fn spawn_call(client: Arc<TeamsClient>, tx: mpsc::UnboundedSender<AppEvent>, user_id: String) {
    tokio::spawn(async move {
        match client.call_user(&user_id).await {
            Ok(call) => {
                drop(tx.send(AppEvent::Call(call)));
            }
            Err(err) => {
                drop(tx.send(AppEvent::Failed(describe(&err))));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use boomslang::api::chats::{ChatMember, Viewpoint};
    use ratatui::layout::Rect;

    #[test]
    fn slash_commands_map_to_actions() {
        assert!(matches!(command_action("/quit"), Action::Quit));
        assert!(matches!(command_action("/refresh"), Action::Refresh));
        assert!(matches!(command_action("/logout"), Action::Logout));
    }

    #[test]
    fn a_status_command_says_which_thing_it_wants() {
        assert_eq!(status_command(""), StatusCommand::Show);
        assert_eq!(status_command("busy"), StatusCommand::Set("busy".into()));
        assert_eq!(
            status_command("message heads down"),
            StatusCommand::Message("heads down".into())
        );
        assert_eq!(status_command("clear"), StatusCommand::Clear);
    }

    #[test]
    fn the_status_command_carries_what_it_was_asked_for() {
        assert!(matches!(command_action("/status"), Action::Status(t) if t.is_empty()));
        assert!(matches!(command_action("/status busy"), Action::Status(t) if t == "busy"));
    }

    #[test]
    fn a_click_on_the_presence_opens_the_status_picker() {
        let mut app = App::new(MessageCache::new());
        app.presence_area = Rect::new(4, 0, 20, 1);
        let click = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 5,
            row: 0,
            modifiers: KeyModifiers::NONE,
        };
        let _ = handle_mouse(&mut app, click);
        assert!(matches!(app.overlay, Overlay::Status(_)));
    }

    #[test]
    fn a_click_away_from_the_presence_opens_nothing() {
        let mut app = App::new(MessageCache::new());
        app.presence_area = Rect::new(4, 0, 20, 1);
        let click = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 40,
            row: 2,
            modifiers: KeyModifiers::NONE,
        };
        let _ = handle_mouse(&mut app, click);
        assert!(matches!(app.overlay, Overlay::None));
    }

    #[test]
    fn the_status_picker_sends_only_what_changed() {
        let mut app = App::new(MessageCache::new());
        app.overlay = Overlay::Status(StatusPicker::new(Some("Away"), None));
        // The cursor is moved, so the presence goes and the message does
        // not.
        let _ = handle_status_key(&mut app, KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        let action = handle_status_key(&mut app, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(matches!(
            action,
            Some(Action::SetStatus {
                state: Some(state),
                message: None
            }) if state == "offline"
        ));
    }

    #[test]
    fn a_click_on_a_state_chooses_it() {
        let mut app = App::new(MessageCache::new());
        app.overlay = Overlay::Status(StatusPicker::new(Some("Away"), None));
        app.status_rows = vec![(Rect::new(0, 5, 58, 1), "available")];
        let click = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 10,
            row: 5,
            modifiers: KeyModifiers::NONE,
        };
        let action = handle_mouse(&mut app, click);
        assert!(matches!(
            action,
            Some(Action::SetStatus {
                state: Some(state),
                message: None
            }) if state == "available"
        ));
        assert!(matches!(app.overlay, Overlay::None));
    }

    #[test]
    fn a_click_away_from_the_states_does_nothing() {
        let mut app = App::new(MessageCache::new());
        app.overlay = Overlay::Status(StatusPicker::new(Some("Away"), None));
        app.status_rows = vec![(Rect::new(0, 5, 58, 1), "available")];
        let click = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 10,
            row: 9,
            modifiers: KeyModifiers::NONE,
        };
        let action = handle_mouse(&mut app, click);
        assert!(action.is_none());
        assert!(matches!(app.overlay, Overlay::Status(_)));
    }

    #[test]
    fn a_presence_that_is_not_the_one_asked_for_is_noted() {
        let asked = UserPresence {
            id: None,
            availability: Some("Available".into()),
            activity: Some("Available".into()),
            out_of_office_settings: None,
        };
        assert!(!held("available", &asked));
        assert!(held("busy", &asked));
        // A label that is not a state is not a state that was asked for.
        assert!(!held("your status", &asked));
    }

    #[test]
    fn a_theme_chosen_last_time_wins_over_the_config() {
        let mut app = App::new(MessageCache::new());
        app.cache.set_theme("synthwave");
        let mut config = Config::default();
        config.ui.theme = "ember".to_string();
        configure(&mut app, &config);
        assert_eq!(app.theme.name, "synthwave");
    }

    #[test]
    fn the_config_theme_is_used_when_none_was_chosen() {
        let mut app = App::new(MessageCache::new());
        let mut config = Config::default();
        config.ui.theme = "ember".to_string();
        configure(&mut app, &config);
        assert_eq!(app.theme.name, "ember");
    }

    #[test]
    fn choosing_a_theme_keeps_it_for_next_time() {
        let mut app = App::new(MessageCache::new());
        let synthwave = theme::named("synthwave").unwrap_or(theme::BOOMSLANG);
        app.set_theme(synthwave);
        assert_eq!(app.cache.theme(), Some("synthwave"));
    }

    #[test]
    fn theme_and_motion_commands_carry_their_choice() {
        assert!(
            matches!(command_action("/theme synthwave"), Action::Theme(Some(t)) if t == "synthwave")
        );
        assert!(matches!(command_action("/motion off"), Action::Motion(Some(m)) if m == "off"));
        assert!(matches!(command_action("/density"), Action::Density));
        assert!(matches!(command_action("/help"), Action::Help));
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    /// The demo workspace with its General channel open in the message
    /// pane.
    fn in_general() -> App {
        let mut app = boomslang::tui::demo::workspace();
        let general = app
            .chats()
            .iter()
            .position(|c| c.id == "ch-general")
            .unwrap_or(0);
        app.select(general);
        app.focus = Focus::Messages;
        app
    }

    #[test]
    fn brackets_pick_threads_and_escape_lets_go() {
        let mut app = in_general();
        assert_eq!(app.selected_chat_id().as_deref(), Some("ch-general"));
        handle_key(&mut app, key(KeyCode::Char('[')));
        assert_eq!(app.selected_thread.as_deref(), Some("g3"));
        handle_key(&mut app, key(KeyCode::Char('[')));
        assert_eq!(app.selected_thread.as_deref(), Some("g2"));
        handle_key(&mut app, key(KeyCode::Char(']')));
        assert_eq!(app.selected_thread.as_deref(), Some("g3"));
        // Past the newest, the pick stays put.
        handle_key(&mut app, key(KeyCode::Char(']')));
        assert_eq!(app.selected_thread.as_deref(), Some("g3"));
        handle_key(&mut app, key(KeyCode::Esc));
        assert_eq!(app.selected_thread, None);
        // The first Esc let go of the thread; focus stayed.
        assert_eq!(app.focus, Focus::Messages);
    }

    #[test]
    fn a_reply_lands_in_its_thread() {
        let mut app = in_general();
        let mut reply = boomslang::tui::demo::sent("me too", 7);
        reply.reply_to_id = Some("g2".into());
        let id = app.enqueue("ch-general".into(), "me too".into());
        apply_event(
            &mut app,
            AppEvent::Sent(id, "ch-general".into(), Box::new(reply)),
        );
        let replies = app
            .cache
            .history("ch-general")
            .and_then(|h| h.messages.iter().find(|m| m.id == "g2"))
            .map_or(0, |m| m.replies.len());
        assert_eq!(replies, 3);
        // Not a new thread.
        assert_eq!(
            app.cache
                .history("ch-general")
                .map_or(0, |h| h.messages.len()),
            3
        );
    }

    #[test]
    fn channels_cannot_be_hidden_or_left() {
        let mut app = in_general();
        app.me = Some(boomslang::tui::demo::ME.into());
        let (tx, _rx) = mpsc::unbounded_channel();
        let ctx = Ctx {
            client: None,
            tx,
            cache_path: None,
            pins_path: None,
            sections_path: None,
            sync_read_state: false,
            delta_messages: false,
        };
        assert!(dispatch(Action::ToggleHidden, &ctx, &mut app).is_ok());
        assert!(
            app.chats()
                .iter()
                .any(|c| c.id == "ch-general" && !c.is_hidden())
        );
        assert!(dispatch(Action::AskLeave, &ctx, &mut app).is_ok());
        assert!(!app.overlay_is_open());
    }

    fn app_with_a_person() -> App {
        let mut app = App::default();
        app.set_chats(vec![Chat {
            id: "c1".into(),
            topic: Some("Design".into()),
            members: vec![ChatMember {
                id: None,
                user_id: Some("u1".into()),
                display_name: Some("Steven Baker".into()),
                email: Some("sbaker@smartofficesinc.com".into()),
                tenant_id: None,
            }],
            ..Chat::default()
        }]);
        app
    }

    fn app_with_chats() -> App {
        let mut app = App::default();
        app.set_chats(
            ["alpha", "beta", "gamma"]
                .iter()
                .map(|id| Chat {
                    id: (*id).into(),
                    topic: Some((*id).into()),
                    ..Chat::default()
                })
                .collect(),
        );
        app
    }

    #[test]
    fn a_wait_is_spelled_out_in_seconds_and_minutes() {
        assert_eq!(wait_text(Duration::from_secs(5)), "5s");
        assert_eq!(wait_text(Duration::from_secs(59)), "59s");
        assert_eq!(wait_text(Duration::from_secs(60)), "1m");
        assert_eq!(wait_text(Duration::from_secs(90)), "1m 30s");
    }

    #[test]
    fn a_rate_limit_is_not_dressed_up_as_an_error() {
        let err = boomslang::error::Error::Throttled {
            after: Duration::from_secs(30),
            message: "too many requests".into(),
        };
        assert!(matches!(
            throttled(&err),
            Some(AppEvent::Throttled {
                after: _,
                message: _,
                chat_id: _
            })
        ));
        assert!(matches!(
            failed(&err),
            AppEvent::Throttled {
                after: _,
                message: _,
                chat_id: _
            }
        ));
        let other = boomslang::error::Error::NotFound("x".into());
        assert!(matches!(failed(&other), AppEvent::Failed(_)));
    }

    #[test]
    fn a_rate_limit_counts_down_in_the_status_bar() {
        let mut app = app_with_chats();
        app.loading.insert("alpha".into());
        apply_event(
            &mut app,
            AppEvent::Throttled {
                after: Duration::from_secs(30),
                message: "too many requests".into(),
                chat_id: Some("alpha".into()),
            },
        );
        assert!(app.status.contains("rate limited"), "{}", app.status);
        assert!(app.status.contains("30s"), "{}", app.status);
        // The chat is free to be fetched again once the wait is over.
        assert!(!app.loading.contains("alpha"));
    }

    #[test]
    fn the_presence_call_asks_for_each_person_once() {
        let member = |id: &str| ChatMember {
            id: None,
            user_id: Some(id.into()),
            display_name: None,
            email: None,
            tenant_id: None,
        };
        let chats = vec![Chat {
            id: "alpha".into(),
            members: vec![member("u2"), member("u1"), member("u2")],
            ..Chat::default()
        }];
        assert_eq!(
            presence_ids(&chats),
            vec!["u1".to_string(), "u2".to_string()]
        );
    }

    #[test]
    fn the_presence_call_never_asks_for_more_than_the_service_takes() {
        let chats: Vec<Chat> = (0..700)
            .map(|n| Chat {
                id: format!("chat-{n}"),
                members: vec![ChatMember {
                    id: None,
                    user_id: Some(format!("u{n}")),
                    display_name: None,
                    email: None,
                    tenant_id: None,
                }],
                ..Chat::default()
            })
            .collect();
        assert_eq!(presence_ids(&chats).len(), 650);
    }
    #[test]
    fn the_new_command_starts_a_chat() {
        assert!(matches!(command_action("/new"), Action::NewChat));
    }

    #[test]
    fn the_c_key_starts_a_chat() {
        let mut app = app_with_chats();
        let action = handle_key(&mut app, key(KeyCode::Char('c')));
        assert!(matches!(&action, Some(Action::NewChat)), "{action:?}");
    }

    #[test]
    fn picking_a_person_says_who_the_new_chat_is_for() {
        let mut app = app_with_chats();
        app.start_new_chat();
        app.overlay = Overlay::Mentions(MentionPicker::new(vec![Candidate {
            draft: DraftMention {
                user_id: "u1".to_string(),
                name: "Steven Baker".to_string(),
            },
            email: Some("sbaker@smartofficesinc.com".to_string()),
        }]));

        assert!(handle_key(&mut app, key(KeyCode::Enter)).is_none());
        assert!(!app.overlay_is_open());
        assert_eq!(
            app.recipient().map(|r| r.name.clone()),
            Some("Steven Baker".to_string())
        );
    }

    #[test]
    fn a_new_chat_lands_in_the_list_with_its_first_message() {
        let mut app = app_with_chats();
        app.start_new_chat();
        let chat = Chat {
            id: "new".into(),
            topic: Some("Steven Baker".into()),
            ..Chat::default()
        };
        let message = ChatMessage {
            id: "m1".into(),
            ..ChatMessage::default()
        };
        apply_event(
            &mut app,
            AppEvent::ChatCreated(Box::new(chat), Box::new(message)),
        );

        // The new chat is open, with what was written in it.
        assert!(!app.is_new_chat());
        assert_eq!(app.selected_chat_id(), Some("new".to_string()));
        let history = app.selected_history();
        assert!(
            history.is_some_and(|h| h.messages.iter().any(|m| m.id == "m1")),
            "the new chat had no history"
        );
    }

    #[test]
    fn a_chat_that_cannot_be_made_gives_the_words_back() {
        let mut app = app_with_chats();
        app.start_new_chat();
        apply_event(
            &mut app,
            AppEvent::NewChatFailed("not allowed".into(), "hello there".into(), Vec::new()),
        );

        assert_eq!(app.compose.text(), "hello there");
        assert!(app.is_new_chat());
    }

    #[test]
    fn a_chat_that_cannot_be_made_gives_the_files_back() {
        let mut app = app_with_chats();
        app.start_new_chat();
        let file = Attachment {
            name: "notes.txt".into(),
            path: PathBuf::from("/tmp/notes.txt"),
            size: 12,
        };
        apply_event(
            &mut app,
            AppEvent::NewChatFailed("not allowed".into(), String::new(), vec![file]),
        );

        assert_eq!(app.attachments.len(), 1);
        assert_eq!(
            app.attachments.first().map(|f| f.name.clone()),
            Some("notes.txt".to_string())
        );
    }

    #[test]
    fn leaving_waits_for_a_yes() {
        let mut app = app_with_chats();
        app.overlay = Overlay::Confirm(Confirm {
            title: "Leave alpha?".into(),
            detail: String::new(),
            then: Confirmed::Leave("alpha".into()),
        });
        // Enter and stray letters do nothing.
        assert!(handle_key(&mut app, key(KeyCode::Enter)).is_none());
        assert!(handle_key(&mut app, key(KeyCode::Char('x'))).is_none());
        assert!(app.overlay_is_open());
        let answer = handle_key(&mut app, key(KeyCode::Char('y')));
        assert!(
            matches!(&answer, Some(Action::Leave(id)) if id == "alpha"),
            "{answer:?}"
        );
        assert!(!app.overlay_is_open());
    }

    #[test]
    fn no_or_escape_leaves_nothing() {
        for answer in [KeyCode::Char('n'), KeyCode::Esc] {
            let mut app = app_with_chats();
            app.overlay = Overlay::Confirm(Confirm {
                title: String::new(),
                detail: String::new(),
                then: Confirmed::Leave("alpha".into()),
            });
            assert!(handle_key(&mut app, key(answer)).is_none());
            assert!(!app.overlay_is_open());
        }
    }

    #[test]
    fn a_leave_in_the_demo_happens_locally() {
        let mut app = app_with_chats();
        apply_event(&mut app, AppEvent::Left("beta".into()));
        assert!(app.chats().iter().all(|c| c.id != "beta"));
    }

    #[test]
    fn a_refused_hide_comes_back_with_the_scope_to_add() {
        let mut app = app_with_chats();
        app.set_hidden("beta", true);
        let err = boomslang::error::Error::Api {
            code: "Forbidden".into(),
            message: "Missing scope permissions on the request.".into(),
            status: 403,
        };
        let message = needs_scope(&err, "Chat.ReadWrite", false);
        assert!(message.contains("Chat.ReadWrite"), "{message}");
        apply_event(&mut app, AppEvent::HideFailed("beta".into(), true, message));
        assert_eq!(app.visible_chats().len(), 3);
        assert!(app.error.is_some());
    }

    #[test]
    fn a_pinned_chat_says_where_to_unpin_it() {
        let err = boomslang::error::Error::Api {
            code: "BadRequest".into(),
            message: "Chat '19:abc' is pinned for the user. Unpin the chat and try again".into(),
            status: 400,
        };
        let message = hide_failure(&err);
        assert!(message.contains("pinned in Teams"), "{message}");
    }

    #[test]
    fn a_vanished_chat_says_so() {
        let err = boomslang::error::Error::Api {
            code: "NotFound".into(),
            message: "Chat with Id '19:abc' could not be found".into(),
            status: 404,
        };
        let message = hide_failure(&err);
        assert!(message.contains("no longer has this chat"), "{message}");
    }

    #[test]
    fn a_refused_hide_still_says_which_scope_to_add() {
        let err = boomslang::error::Error::Api {
            code: "Forbidden".into(),
            message: "Missing scope permissions on the request.".into(),
            status: 403,
        };
        let message = hide_failure(&err);
        assert!(message.contains("Chat.ReadWrite"), "{message}");
    }

    #[test]
    fn an_at_opens_the_mention_picker_and_a_name_is_inserted() {
        let mut app = app_with_a_person();
        app.focus = Focus::Compose;

        // The `@` opens the picker instead of going into the text.
        assert!(handle_key(&mut app, key(KeyCode::Char('@'))).is_none());
        assert!(matches!(app.overlay, Overlay::Mentions(_)));
        assert_eq!(app.compose.text(), "");

        // Typing narrows the list, and Enter picks the person.
        handle_key(&mut app, key(KeyCode::Char('s')));
        handle_key(&mut app, key(KeyCode::Char('b')));
        handle_key(&mut app, key(KeyCode::Enter));

        assert!(matches!(app.overlay, Overlay::None));
        assert_eq!(app.compose.text(), "@Steven Baker ");
        assert_eq!(app.compose_mentions.len(), 1);
        assert_eq!(
            app.compose_mentions.first().map(|m| m.name.as_str()),
            Some("Steven Baker")
        );
    }

    #[test]
    fn an_at_inside_a_word_is_left_alone() {
        let mut app = app_with_a_person();
        app.focus = Focus::Compose;
        handle_key(&mut app, key(KeyCode::Char('a')));
        handle_key(&mut app, key(KeyCode::Char('@')));
        assert!(matches!(app.overlay, Overlay::None));
        assert_eq!(app.compose.text(), "a@");
    }

    #[test]
    fn escape_leaves_the_mention_picker_empty_handed() {
        let mut app = app_with_a_person();
        app.focus = Focus::Compose;
        handle_key(&mut app, key(KeyCode::Char('@')));
        handle_key(&mut app, key(KeyCode::Char('s')));
        handle_key(&mut app, key(KeyCode::Esc));
        assert!(matches!(app.overlay, Overlay::None));
        assert_eq!(app.compose.text(), "");
        assert_eq!(app.compose_mentions, Vec::new());
    }

    #[test]
    fn the_mention_picker_offers_the_people_in_the_chat() {
        let mut app = app_with_a_person();
        app.focus = Focus::Compose;
        open_mentions(&mut app);
        assert!(
            matches!(app.overlay, Overlay::Mentions(_)),
            "the picker did not open"
        );
        if let Overlay::Mentions(picker) = &app.overlay {
            assert_eq!(picker.visible().len(), 1);
            assert_eq!(
                picker.selected().map(|c| c.draft.name.as_str()),
                Some("Steven Baker")
            );
        }
    }

    #[test]
    fn the_mention_picker_finds_someone_by_email_handle() {
        let mut app = app_with_a_person();
        app.focus = Focus::Compose;
        open_mentions(&mut app);
        handle_mention_key(&mut app, key(KeyCode::Char('s')));
        handle_mention_key(&mut app, key(KeyCode::Char('b')));
        handle_mention_key(&mut app, key(KeyCode::Char('a')));
        handle_mention_key(&mut app, key(KeyCode::Char('k')));
        assert!(
            matches!(app.overlay, Overlay::Mentions(_)),
            "the picker did not open"
        );
        if let Overlay::Mentions(picker) = &app.overlay {
            assert_eq!(picker.query(), "sbak");
            assert_eq!(picker.visible().len(), 1);
        }
    }

    /// A meeting chat that does not list its people, beside a chat
    /// that does.
    #[test]
    fn a_chat_graph_has_not_been_told_about_is_behind() {
        let at = Timestamp::now();
        let mut chat = Chat {
            id: "c1".into(),
            last_message: Some(ChatMessage {
                id: "m1".into(),
                created_at: Some(at),
                ..ChatMessage::default()
            }),
            ..Chat::default()
        };
        let mut app = App::default();
        app.set_chats(vec![chat.clone()]);
        // The person has looked at the chat, so the message is read
        // here, but Graph has not been told.
        app.cache.mark_seen("c1", at);
        assert!(read_is_behind(&app, &chat));

        // Once Graph knows, the chat is not behind any more.
        chat.viewpoint = Some(Viewpoint {
            last_read: Some(at),
            is_hidden: false,
        });
        assert!(!read_is_behind(&app, &chat));
    }

    #[test]
    fn a_message_that_came_after_the_look_is_not_read_yet() {
        let at = Timestamp::now();
        let chat = Chat {
            id: "c1".into(),
            last_message: Some(ChatMessage {
                id: "m1".into(),
                created_at: Some(at + jiff::SignedDuration::from_secs(30)),
                ..ChatMessage::default()
            }),
            ..Chat::default()
        };
        let mut app = App::default();
        app.set_chats(vec![chat.clone()]);
        app.cache.mark_seen("c1", at);
        // The person has not looked at this message, so it is not read,
        // and marking it read would be a lie.
        assert!(!read_is_behind(&app, &chat));
    }

    #[test]
    fn a_chat_nobody_has_looked_at_is_not_read() {
        let at = Timestamp::now();
        let chat = Chat {
            id: "c1".into(),
            last_message: Some(ChatMessage {
                id: "m1".into(),
                created_at: Some(at),
                ..ChatMessage::default()
            }),
            ..Chat::default()
        };
        let mut app = App::default();
        app.set_chats(vec![chat.clone()]);
        // Nothing was read here, so there is nothing to tell Graph.
        assert!(!read_is_behind(&app, &chat));
    }

    #[test]
    fn the_changed_messages_make_the_open_chat_glow() {
        let mut app = app_with_a_person();
        app.me = Some("u1".into());
        // The chat is open, and holds a message already.
        app.cache.merge_latest(
            "c1",
            MessagePage {
                messages: vec![ChatMessage {
                    id: "m0".into(),
                    chat_id: Some("c1".into()),
                    created_at: Some(Timestamp::now()),
                    ..ChatMessage::default()
                }],
                older: None,
            },
        );
        let round = DeltaRound {
            messages: vec![ChatMessage {
                id: "m1".into(),
                chat_id: Some("c1".into()),
                created_at: Some(Timestamp::now()),
                ..ChatMessage::default()
            }],
            cursor: Some("http://example.test/delta".to_string()),
        };
        delta_arrived(&mut app, round);

        // The message joins the chat it is in...
        assert_eq!(app.cache.history("c1").map(|h| h.messages.len()), Some(2));
        // ...it glows, because it is new...
        assert!(app.fresh.contains_key("m1"), "{:?}", app.fresh);
        // ...and the cursor is kept for the next round.
        assert_eq!(app.cache.delta_cursor(), Some("http://example.test/delta"));
    }

    fn app_with_a_meeting_chat() -> App {
        let mut app = App::default();
        app.me = Some("me".into());
        app.set_chats(vec![
            Chat {
                id: "m1".into(),
                topic: Some("Marketing Mtg.".into()),
                members: Vec::new(),
                ..Chat::default()
            },
            Chat {
                id: "c2".into(),
                topic: Some("Ordinary".into()),
                members: vec![ChatMember {
                    id: None,
                    user_id: Some("me".into()),
                    display_name: Some("Nick Campbell".into()),
                    email: None,
                    tenant_id: Some("t1".into()),
                }],
                ..Chat::default()
            },
        ]);
        app
    }

    #[test]
    fn a_meeting_chat_takes_the_tenant_from_another_chat() {
        let app = app_with_a_meeting_chat();
        assert_eq!(app.chats().len(), 2);
        assert_eq!(
            app.chats()
                .first()
                .map(|chat| person_tenant(&app, chat, "me")),
            Some(Some("t1"))
        );
    }

    #[test]
    fn a_chat_that_names_no_tenant_anywhere_names_none() {
        let mut app = app_with_a_meeting_chat();
        app.me = Some("someone-else".into());
        assert_eq!(
            app.chats()
                .first()
                .map(|chat| person_tenant(&app, chat, "someone-else")),
            Some(None)
        );
    }

    #[test]
    fn the_tenant_of_the_chat_is_the_last_word() {
        let mut app = app_with_a_meeting_chat();
        app.me = Some("someone-else".into());
        let meeting = Chat {
            id: "m1".into(),
            topic: Some("Marketing Mtg.".into()),
            tenant_id: Some("t2".into()),
            ..Chat::default()
        };
        assert_eq!(person_tenant(&app, &meeting, "someone-else"), Some("t2"));
    }

    #[test]
    fn folding_a_section_moves_the_selection_off_it() {
        let mut app = app_with_chats();
        app.pinned = vec!["beta".to_string()];
        app.select(1);
        assert_eq!(
            app.chats().get(1).map(|c| app.section(c)),
            Some("Pinned".to_string())
        );

        // Folding "Pinned" takes the open chat with it, so the
        // selection moves to one that is still shown.
        toggle_section(&mut app, "Pinned");
        assert!(app.is_collapsed("Pinned"));
        assert_ne!(app.selected, 1);
        assert!(app.visible_chats().contains(&app.selected));
    }

    #[test]
    fn hide_and_leave_commands_map_to_actions() {
        assert!(matches!(command_action("/hide"), Action::ToggleHidden));
        assert!(matches!(command_action("/leave"), Action::AskLeave));
    }

    #[test]
    fn typing_q_in_compose_writes_a_q() {
        let mut app = app_with_chats();
        app.focus = Focus::Compose;
        for c in "quit?/r".chars() {
            assert!(handle_key(&mut app, key(KeyCode::Char(c))).is_none());
        }
        assert_eq!(app.compose.text(), "quit?/r");
        assert!(!app.should_quit);
    }

    #[test]
    fn enter_sends_and_alt_enter_breaks_the_line() {
        let mut app = app_with_chats();
        app.focus = Focus::Compose;
        handle_key(&mut app, key(KeyCode::Char('a')));
        handle_key(&mut app, KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT));
        handle_key(&mut app, key(KeyCode::Char('b')));
        let sent = handle_key(&mut app, key(KeyCode::Enter));
        assert!(
            matches!(&sent, Some(Action::Send(text)) if text == "a\nb"),
            "{sent:?}"
        );
    }

    #[test]
    fn the_search_filters_as_you_type() {
        let mut app = app_with_chats();
        handle_key(&mut app, key(KeyCode::Char('f')));
        assert!(app.filter_editing);
        for c in "gam".chars() {
            handle_key(&mut app, key(KeyCode::Char(c)));
        }
        assert_eq!(app.visible_chats().len(), 1);
        assert_eq!(app.selected_chat_id().as_deref(), Some("gamma"));
        handle_key(&mut app, key(KeyCode::Esc));
        assert!(app.filter.is_none());
        assert_eq!(app.visible_chats().len(), 3);
    }

    #[test]
    fn any_key_skips_the_splash() {
        let mut app = app_with_chats();
        app.motion = Motion::Reduced;
        app.open_splash();
        assert!(handle_key(&mut app, key(KeyCode::Char('q'))).is_none());
        assert!(app.splash.is_none());
        assert!(!app.should_quit);
    }

    #[test]
    fn a_failed_send_gives_the_words_back() {
        let mut app = app_with_chats();
        let id = app.enqueue("alpha".into(), "hello there".into());
        apply_event(&mut app, AppEvent::SendFailed(id, "offline".into()));
        assert_eq!(app.compose.text(), "hello there");
        assert!(app.outbox.is_empty());
        assert!(app.error.is_some());
    }

    #[test]
    fn a_call_command_carries_its_target() -> std::result::Result<(), Box<dyn std::error::Error>> {
        match command_action("/call abc-123") {
            Action::Call(user_id) => {
                assert_eq!(user_id, "abc-123");
                Ok(())
            }
            other => Err(format!("expected a call, got {other:?}").into()),
        }
    }

    #[test]
    fn an_open_command_carries_its_chat() -> std::result::Result<(), Box<dyn std::error::Error>> {
        match command_action("/open chat-1") {
            Action::OpenChat(id) => {
                assert_eq!(id, "chat-1");
                Ok(())
            }
            other => Err(format!("expected an open, got {other:?}").into()),
        }
    }

    #[test]
    fn the_mouse_can_be_handed_back_to_the_terminal() {
        let mut app = app_with_chats();
        assert!(app.mouse);
        toggle_mouse(&mut app);
        assert!(!app.mouse);
        toggle_mouse(&mut app);
        assert!(app.mouse);
    }

    /// The value inside, or the end of the test.
    fn or_die<T, E: std::fmt::Debug>(result: Result<T, E>, message: &str) -> T {
        match result {
            Ok(value) => value,
            Err(err) => unreachable!("{message}: {err:?}"),
        }
    }

    /// Draw the app, so that the pane knows where its messages are.
    fn draw(app: &mut App) {
        let backend = ratatui::backend::TestBackend::new(90, 30);
        let mut terminal = or_die(ratatui::Terminal::new(backend), "a terminal");
        let _frame = or_die(
            terminal.draw(|f| boomslang::tui::ui::draw(f, app)),
            "a frame",
        );
    }

    /// The demo workspace with the message pane drawn.
    fn drawn() -> App {
        let mut app = boomslang::tui::demo::workspace();
        draw(&mut app);
        app
    }

    /// A context with no account behind it, as the demo has.
    fn demo_ctx() -> Ctx {
        let (tx, _rx) = mpsc::unbounded_channel();
        Ctx {
            client: None,
            tx,
            cache_path: None,
            pins_path: None,
            sections_path: None,
            sync_read_state: false,
            delta_messages: false,
        }
    }

    #[test]
    fn the_cursor_walks_over_the_conversation() {
        let mut app = drawn();
        let newest = app.focused.clone();
        assert!(newest.is_some(), "nothing under the cursor");
        handle_key(&mut app, key(KeyCode::Up));
        assert_ne!(app.focused, newest);
        handle_key(&mut app, key(KeyCode::Down));
        assert_eq!(app.focused, newest);
    }

    #[test]
    fn the_e_key_offers_the_reactions() {
        let mut app = drawn();
        handle_key(&mut app, key(KeyCode::Char('e')));
        assert!(matches!(app.overlay, Overlay::Reactions(_)));
        let action = handle_key(&mut app, key(KeyCode::Char('1')));
        let Some(Action::React(reaction)) = action else {
            unreachable!("a reaction");
        };
        assert_eq!(reaction, "👍");
    }

    #[test]
    fn a_reaction_in_the_demo_stays_in_the_cache() {
        let mut app = drawn();
        let ctx = demo_ctx();
        handle_key(&mut app, key(KeyCode::Char('e')));
        let Some(action) = handle_key(&mut app, key(KeyCode::Char('1'))) else {
            unreachable!("an action");
        };
        let _ = dispatch(action, &ctx, &mut app);
        let me = app.me.clone().unwrap_or_default();
        let Some(message) = app.focused_message().cloned() else {
            unreachable!("a message");
        };
        assert!(message.has_reaction(&me, "👍"));
    }

    #[test]
    fn the_d_key_asks_before_deleting() {
        let mut app = drawn();
        // Somebody else's message cannot be deleted.
        handle_key(&mut app, key(KeyCode::Char('d')));
        assert!(matches!(app.overlay, Overlay::None));
        // One of mine can.
        let mut steps = 0;
        while steps < 10
            && app
                .focused_message()
                .is_some_and(|message| message.author_id() != app.me.as_deref())
        {
            handle_key(&mut app, key(KeyCode::Up));
            steps += 1;
        }
        handle_key(&mut app, key(KeyCode::Char('d')));
        assert!(matches!(app.overlay, Overlay::Confirm(_)));
        let action = handle_key(&mut app, key(KeyCode::Char('y')));
        assert!(matches!(action, Some(Action::Delete(_, _))), "{action:?}");
    }

    #[test]
    fn the_y_key_quotes_the_message_under_the_cursor() {
        let mut app = drawn();
        handle_key(&mut app, key(KeyCode::Char('y')));
        assert_eq!(app.focus, Focus::Compose);
        assert!(app.quote.is_some());
        // Esc lets go of the quote.
        handle_key(&mut app, key(KeyCode::Esc));
        assert!(app.quote.is_none());
        assert_eq!(app.focus, Focus::Chats);
    }

    #[test]
    fn the_control_o_key_opens_the_browser() {
        let mut app = app_with_chats();
        let key = KeyEvent::new(KeyCode::Char('o'), KeyModifiers::CONTROL);
        let _ = handle_key(&mut app, key);
        assert!(matches!(app.overlay, Overlay::Files(_)));
    }

    #[test]
    fn the_control_o_key_opens_the_browser_from_the_compose_box() {
        let mut app = app_with_chats();
        app.focus = Focus::Compose;
        let key = KeyEvent::new(KeyCode::Char('o'), KeyModifiers::CONTROL);
        let _ = handle_key(&mut app, key);
        assert!(matches!(app.overlay, Overlay::Files(_)));
    }

    #[test]
    fn the_attach_command_opens_the_browser() {
        assert!(matches!(command_action("/attach"), Action::Attach));
    }

    #[test]
    fn a_file_that_is_picked_goes_with_the_message() {
        let mut app = app_with_chats();
        let dir = std::env::temp_dir().join(format!("boomslang-main-{}", std::process::id()));
        assert!(std::fs::create_dir_all(&dir).is_ok(), "a folder");
        assert!(
            std::fs::write(dir.join("notes.txt"), b"notes").is_ok(),
            "a file"
        );
        app.overlay = Overlay::Files(FileBrowser::new(&dir));
        // Past the folder above, onto the file.
        let _ = handle_key(&mut app, key(KeyCode::Down));
        let _ = handle_key(&mut app, key(KeyCode::Enter));
        assert!(matches!(app.overlay, Overlay::None));
        assert_eq!(app.attachments.len(), 1);
        assert_eq!(
            app.attachments.first().map(|file| file.name.clone()),
            Some("notes.txt".to_string())
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_message_with_files_goes_out_with_them() {
        let mut app = app_with_chats();
        app.stage(&[PathBuf::from("/tmp/notes.txt")]);
        let runtime = match tokio::runtime::Runtime::new() {
            Ok(runtime) => runtime,
            Err(err) => unreachable!("a runtime: {err}"),
        };
        runtime.block_on(async {
            let ctx = demo_ctx();
            if dispatch(Action::Send("here it is".into()), &ctx, &mut app).is_err() {
                unreachable!("it is sent");
            }
        });
        let Some(outgoing) = app.outbox.first() else {
            unreachable!("a message on its way");
        };
        assert_eq!(outgoing.text, "here it is");
        assert_eq!(outgoing.attachments.len(), 1);
        // The files are on their way, so they are off the compose box.
        assert_eq!(app.attachments.len(), 0);
    }

    #[test]
    fn a_channel_takes_the_files_too() {
        let mut app = in_general();
        app.stage(&[PathBuf::from("/tmp/notes.txt")]);
        let runtime = match tokio::runtime::Runtime::new() {
            Ok(runtime) => runtime,
            Err(err) => unreachable!("a runtime: {err}"),
        };
        runtime.block_on(async {
            let ctx = demo_ctx();
            if dispatch(Action::Send("here it is".into()), &ctx, &mut app).is_err() {
                unreachable!("it is sent");
            }
        });
        // The message is on its way, with the file on it.
        let Some(outgoing) = app.outbox.first() else {
            unreachable!("a message on its way");
        };
        assert_eq!(outgoing.text, "here it is");
        assert_eq!(outgoing.attachments.len(), 1);
        // The files are on their way, so they are off the compose box.
        assert_eq!(app.attachments.len(), 0);
    }

    #[test]
    fn a_message_that_could_not_be_sent_gives_the_files_back() {
        let mut app = app_with_chats();
        let file = Attachment {
            name: "notes.txt".into(),
            path: PathBuf::from("/tmp/notes.txt"),
            size: 12,
        };
        let id = app.enqueue_files("alpha".into(), "here it is".into(), vec![file]);
        apply_event(
            &mut app,
            AppEvent::SendFailed(id, "the service said no".into()),
        );

        assert_eq!(app.compose.text(), "here it is");
        assert_eq!(app.attachments.len(), 1);
    }

    #[test]
    fn the_m_key_hands_the_mouse_back() {
        let mut app = app_with_chats();
        assert!(matches!(
            handle_key(&mut app, key(KeyCode::Char('m'))),
            Some(Action::ToggleMouse)
        ));
    }

    #[test]
    fn the_mouse_command_hands_the_mouse_back() {
        assert!(matches!(command_action("/mouse"), Action::ToggleMouse));
    }
}
