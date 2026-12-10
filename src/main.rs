//! boomslang — a terminal UI Microsoft Teams client.

use std::io::Stdout;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use clap::{Parser, Subcommand};
use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use tokio::sync::mpsc;

use boomslang::api::calls::Call;
use boomslang::api::chats::{Chat, ChatMessage};
use boomslang::api::presence::UserPresence;
use boomslang::auth::authorization_code::open_in_browser;
use boomslang::auth::source::AccessToken;
use boomslang::auth::SessionStore;
use boomslang::config::Config;
use boomslang::cornichon_menu::{chat_picker, command_menu, shortcut_sheet};
use boomslang::teams::TeamsClient;
use boomslang::tui::app::{App, Focus, Overlay};

#[derive(Parser, Debug)]
#[command(name = "boomslang", version, about = "A terminal UI Microsoft Teams client")]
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
    /// Show presence for one or more user ids.
    Presence { user_ids: Vec<String> },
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
}

/// Events the background tasks push into the UI loop.
enum AppEvent {
    Chats(Vec<Chat>),
    Messages(String, Vec<ChatMessage>),
    Sent(ChatMessage),
    Presence(Vec<UserPresence>),
    Call(Call),
    Failed(String),
    Notice(String),
}

/// What a keystroke asked the application to do.
#[derive(Debug)]
enum Action {
    Send(String),
    Refresh,
    OpenChat(String),
    Logout,
    Call(String),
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

    match cli.command.unwrap_or_default() {
        Command::Login { device_code } => command_login(config, device_code).await,
        Command::Logout => command_logout(&config),
        Command::Chats => command_chats(config).await,
        Command::Messages { chat_id } => command_messages(config, &chat_id).await,
        Command::Send { chat_id, text } => command_send(config, &chat_id, &text).await,
        Command::Presence { user_ids } => command_presence(config, &user_ids).await,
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
    for message in client.messages(chat_id).await? {
        println!(
            "[{}] {}: {}",
            message
                .created_at
                .map_or_else(String::new, |t| t.to_rfc3339()),
            message.author(),
            message.text()
        );
    }
    Ok(())
}

async fn command_send(config: Config, chat_id: &str, text: &str) -> Result<()> {
    let client = signed_in_client(config).await?;
    let message = client.send_message(chat_id, text).await?;
    println!("Sent: {}", message.id);
    Ok(())
}

async fn command_presence(config: Config, user_ids: &[String]) -> Result<()> {
    let client = signed_in_client(config).await?;
    for presence in client.presences(user_ids).await? {
        println!(
            "{}\t{}",
            presence.id.as_deref().unwrap_or_default(),
            presence.label()
        );
    }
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

async fn run_tui(config: Config) -> Result<()> {
    let poll_seconds = config.ui.poll_seconds.max(1);
    let client = Arc::new(signed_in_client(config).await?);

    let (tx, mut rx) = mpsc::unbounded_channel::<AppEvent>();
    let (key_tx, mut key_rx) = mpsc::unbounded_channel::<Event>();

    // crossterm's reader is blocking, so it gets its own thread.
    std::thread::spawn(move || {
        while let Ok(event) = event::read() {
            if key_tx.send(event).is_err() {
                break;
            }
        }
    });

    let mut terminal = setup_terminal()?;
    let mut app = App::new();
    app.status = "signed in".to_string();

    let mut tick = tokio::time::interval(Duration::from_secs(poll_seconds));
    tick.tick().await;

    let result = loop {
        if terminal.draw(|frame| boomslang::tui::ui::draw(frame, &mut app)).is_err() {
            break Ok(());
        }
        tokio::select! {
            Some(event) = key_rx.recv() => {
                if let Event::Key(key) = event
                    && key.kind == KeyEventKind::Press
                    && let Some(action) = handle_key(&mut app, key)
                    && let Err(err) = dispatch(action, &client, &tx, &mut app)
                {
                    app.error = Some(err.to_string());
                }
            }
            Some(event) = rx.recv() => {
                apply_event(&mut app, event);
            }
            _ = tick.tick() => {
                let chat_id = app.selected_chat_id();
                spawn_refresh(client.clone(), tx.clone(), chat_id);
            }
        }
        if app.should_quit {
            break Ok(());
        }
    };

    restore_terminal(&mut terminal)?;
    result
}

fn setup_terminal() -> Result<Terminal<CrosstermBackend<Stdout>>> {
    enable_raw_mode()?;
    let mut stdout = std::io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    Ok(Terminal::new(CrosstermBackend::new(stdout))?)
}

fn restore_terminal(terminal: &mut Terminal<CrosstermBackend<Stdout>>) -> Result<()> {
    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableMouseCapture
    )?;
    terminal.show_cursor()?;
    Ok(())
}

/// Turn a keystroke into an action, or handle it in place.
fn handle_key(app: &mut App, key: KeyEvent) -> Option<Action> {
    if app.overlay_is_open() {
        let action = app.handle_overlay_key(key);
        if let Some(cornichon::domain::MenuAction::Selected(item)) = action {
            // The slash palette puts the command in the name; the chat
            // picker puts the chat id in the description.
            return Some(match app.overlay {
                Overlay::Commands(_) => command_action(item.name()),
                _ => Action::OpenChat(item.description().to_string()),
            });
        }
        return None;
    }

    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    match key.code {
        KeyCode::Char('c') if ctrl => Some(Action::Quit),
        KeyCode::Char('q') => Some(Action::Quit),
        KeyCode::Char('?') => {
            match shortcut_sheet() {
                Ok(modal) => app.overlay = Overlay::Shortcuts(modal),
                Err(err) => app.error = Some(format!("{err:?}")),
            }
            None
        }
        KeyCode::Char('/') => {
            match command_menu() {
                Ok(menu) => app.overlay = Overlay::Commands(menu),
                Err(err) => app.error = Some(format!("{err:?}")),
            }
            None
        }
        KeyCode::Char('p') if ctrl => {
            match chat_picker(&app.chats) {
                Ok(menu) => app.overlay = Overlay::ChatPicker(menu),
                Err(err) => app.error = Some(format!("{err:?}")),
            }
            None
        }
        KeyCode::Char('r') => Some(Action::Refresh),
        KeyCode::Tab => {
            app.focus = match app.focus {
                Focus::Chats => Focus::Messages,
                Focus::Messages => Focus::Compose,
                Focus::Compose => Focus::Chats,
            };
            None
        }
        KeyCode::Up => {
            if app.focus == Focus::Chats {
                app.select_previous();
            }
            None
        }
        KeyCode::Down => {
            if app.focus == Focus::Chats {
                app.select_next();
            }
            None
        }
        KeyCode::Enter => match app.focus {
            Focus::Chats | Focus::Messages => {
                app.focus = Focus::Compose;
                None
            }
            Focus::Compose => {
                let text = app.compose.trim().to_string();
                if text.is_empty() {
                    None
                } else {
                    app.compose.clear();
                    Some(Action::Send(text))
                }
            }
        },
        KeyCode::Esc => {
            if app.focus == Focus::Compose {
                app.focus = Focus::Chats;
            }
            None
        }
        KeyCode::Backspace => {
            if app.focus == Focus::Compose {
                app.compose.pop();
            }
            None
        }
        KeyCode::Char(c) => {
            if app.focus == Focus::Compose {
                app.compose.push(c);
            }
            None
        }
        _ => None,
    }
}

/// Map a slash-menu command name onto an action.
fn command_action(name: &str) -> Action {
    match name {
        "/quit" => Action::Quit,
        "/refresh" => Action::Refresh,
        "/logout" => Action::Logout,
        other if other.starts_with("/call ") => {
            Action::Call(other.trim_start_matches("/call ").trim().to_string())
        }
        other if other.starts_with("/open ") => {
            Action::OpenChat(other.trim_start_matches("/open ").trim().to_string())
        }
        _ => Action::Refresh,
    }
}

fn dispatch(
    action: Action,
    client: &Arc<TeamsClient>,
    tx: &mpsc::UnboundedSender<AppEvent>,
    app: &mut App,
) -> Result<()> {
    match action {
        Action::Quit => {
            app.should_quit = true;
        }
        Action::Refresh => {
            let chat_id = app.selected_chat_id();
            spawn_refresh(client.clone(), tx.clone(), chat_id);
        }
        Action::Send(text) => {
            let Some(chat_id) = app.selected_chat_id() else {
                app.error = Some("select a chat first".into());
                return Ok(());
            };
            spawn_send(client.clone(), tx.clone(), chat_id, text);
        }
        Action::OpenChat(chat_id) => {
            if let Some(index) = app.chats.iter().position(|c| c.id == chat_id) {
                app.selected = index;
                app.focus = Focus::Messages;
                spawn_messages(client.clone(), tx.clone(), chat_id);
            } else {
                app.error = Some(boomslang::error::Error::NotFound(chat_id).to_string());
            }
        }
        Action::Logout => {
            client.sign_out()?;
            drop(tx.send(AppEvent::Notice(
                "signed out — the cached token was removed".into(),
            )));
        }
        Action::Call(user_id) => {
            spawn_call(client.clone(), tx.clone(), user_id);
        }
    }
    Ok(())
}

/// Turn an API failure into something worth reading in the status bar.
fn describe(err: &boomslang::error::Error) -> String {
    if err.needs_reauth() {
        format!("{err} — sign in again with \"boomslang login\"")
    } else {
        err.to_string()
    }
}

fn apply_event(app: &mut App, event: AppEvent) {
    match event {
        AppEvent::Chats(chats) => {
            app.busy = false;
            app.chats = chats;
            if app.selected >= app.chats.len() {
                app.selected = app.chats.len().saturating_sub(1);
            }
            app.status = format!("{} chats", app.chats.len());
        }
        AppEvent::Messages(chat_id, messages) => {
            app.busy = false;
            if app.selected_chat_id().as_deref() == Some(chat_id.as_str()) {
                app.messages = messages;
            }
        }
        AppEvent::Sent(message) => {
            app.busy = false;
            app.status = format!("sent {}", message.id);
            app.messages.push(message);
        }
        AppEvent::Presence(presences) => {
            for presence in presences {
                let label = presence.label();
                if let Some(id) = presence.id {
                    app.presence.insert(id, label);
                }
            }
        }
        AppEvent::Call(call) => {
            app.busy = false;
            app.status = format!("call {} is {}", call.id, call.state());
        }
        AppEvent::Failed(message) => {
            app.busy = false;
            app.error = Some(message);
        }
        AppEvent::Notice(message) => {
            app.busy = false;
            app.status = message;
        }
    }
}

fn spawn_refresh(
    client: Arc<TeamsClient>,
    tx: mpsc::UnboundedSender<AppEvent>,
    chat_id: Option<String>,
) {
    tokio::spawn(async move {
        match client.chats().await {
            Ok(chats) => {
                let ids: Vec<String> = chats
                    .iter()
                    .flat_map(|chat| chat.members.iter().filter_map(|m| m.id.clone()))
                    .take(20)
                    .collect();
                drop(tx.send(AppEvent::Chats(chats)));
                if !ids.is_empty()
                    && let Ok(presences) = client.presences(&ids).await
                {
                    drop(tx.send(AppEvent::Presence(presences)));
                }
            }
            Err(err) => {
                drop(tx.send(AppEvent::Failed(describe(&err))));
                return;
            }
        }
        if let Some(id) = chat_id {
            match client.messages(&id).await {
                Ok(messages) => {
                    drop(tx.send(AppEvent::Messages(id, messages)));
                }
                Err(err) => {
                    drop(tx.send(AppEvent::Failed(describe(&err))));
                }
            }
        }
    });
}

fn spawn_messages(
    client: Arc<TeamsClient>,
    tx: mpsc::UnboundedSender<AppEvent>,
    chat_id: String,
) {
    tokio::spawn(async move {
        match client.messages(&chat_id).await {
            Ok(messages) => {
                drop(tx.send(AppEvent::Messages(chat_id, messages)));
            }
            Err(err) => {
                drop(tx.send(AppEvent::Failed(describe(&err))));
            }
        }
    });
}

fn spawn_send(
    client: Arc<TeamsClient>,
    tx: mpsc::UnboundedSender<AppEvent>,
    chat_id: String,
    text: String,
) {
    tokio::spawn(async move {
        match client.send_message(&chat_id, &text).await {
            Ok(message) => {
                drop(tx.send(AppEvent::Sent(message)));
            }
            Err(err) => {
                drop(tx.send(AppEvent::Failed(describe(&err))));
            }
        }
    });
}

fn spawn_call(
    client: Arc<TeamsClient>,
    tx: mpsc::UnboundedSender<AppEvent>,
    user_id: String,
) {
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

    #[test]
    fn slash_commands_map_to_actions() {
        assert!(matches!(command_action("/quit"), Action::Quit));
        assert!(matches!(command_action("/refresh"), Action::Refresh));
        assert!(matches!(command_action("/logout"), Action::Logout));
    }

    #[test]
    fn a_call_command_carries_its_target(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        match command_action("/call abc-123") {
            Action::Call(user_id) => {
                assert_eq!(user_id, "abc-123");
                Ok(())
            }
            other => Err(format!("expected a call, got {other:?}").into()),
        }
    }

    #[test]
    fn an_open_command_carries_its_chat(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        match command_action("/open chat-1") {
            Action::OpenChat(id) => {
                assert_eq!(id, "chat-1");
                Ok(())
            }
            other => Err(format!("expected an open, got {other:?}").into()),
        }
    }
}
