use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use crate::api::calendar::{Calendar, Event};
use crate::api::calls::{Call, Calls};
use crate::api::channels::{ChannelRef, Channels};
use crate::api::chats::{
    Attachment, Chat, ChatMessage, Chats, DeltaRound, MessagePage, OutgoingBody, OutgoingMessage,
    Profile, UserIdentity,
};
use crate::api::files::{Files, Upload};
use crate::api::graph::GraphClient;
use crate::api::presence::{self, Presence, UserPresence};
use crate::api::search::{MessageHit, Person, Search};
use crate::auth::app_token::AppTokenSource;
use crate::auth::authorization_code::BrowserSignIn;
use crate::auth::delegated::{DelegatedSource, DeviceCodeInfo, RefreshTokenStore};
use crate::auth::session::SessionStore;
use crate::auth::source::{AccessToken, CredentialSource};
use crate::auth::token::{TokenCache, TokenClient, TokenStore};
use crate::auth::types::{Audience, ClientId, ScopeSet, TenantId, TokenIdentity};
use crate::config::Config;
use crate::error::{Error, Result};

/// The audience a delegated Graph token is minted for.
const GRAPH_AUDIENCE: &str = "https://graph.microsoft.com";

/// The beta endpoint beside the one that is configured.
///
/// The version is the last part of the path, so it is the part that is
/// swapped: `.../v1.0` becomes `.../beta`.
fn beta_base(base: &str) -> String {
    let base = base.trim_end_matches('/');
    match base.rsplit_once('/') {
        Some((head, _)) => format!("{head}/beta"),
        None => format!("{base}/beta"),
    }
}

/// The scope an app-only token asks for.
const APP_SCOPE: &str = "https://graph.microsoft.com/.default";

/// How long the application's presence session lasts.
///
/// Graph takes at most four hours. The app puts the session again
/// while it runs, so it lasts as long as the app is open.
const SESSION_DURATION: &str = "PT4H";

/// The state an application session holds when the state the person
/// chose is one only the preferred presence takes.
///
/// The session is there so the preferred presence has one to take
/// effect against; the preferred presence outranks it, so what Teams
/// shows is still what the person chose.
const AVAILABLE_SESSION: (&str, &str) = ("Available", "Available");

/// The client the whole application talks through.
///
/// The client holds two Graph clients, and the difference matters: the
/// delegated one carries a person's token and the app-only one carries
/// the application's own permissions. They are separate clients, backed
/// by separate token identities, and neither can borrow the other's
/// token.
pub struct TeamsClient {
    config: Config,
    session: Arc<SessionStore>,
    delegated: Arc<DelegatedSource>,
    graph: GraphClient,
    app_graph: GraphClient,
    /// The beta endpoint, for the searches that are only documented
    /// there.
    beta_graph: GraphClient,
    identity: TokenIdentity,
    /// Whether Graph accepts expanding the last-message preview alongside
    /// the members. Cleared the first time it refuses, so the refusal is
    /// paid for once per session.
    previews: AtomicBool,
}

impl TeamsClient {
    /// Builds a client from the configuration.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Config`] when no client id is configured or one
    /// of the configured values is not a usable identifier, and
    /// [`Error::Io`] when the session file cannot be read.
    pub fn new(config: Config) -> Result<Self> {
        let client_id = config.auth.client_id.trim();
        if client_id.is_empty() {
            return Err(Error::Config(
                "no client_id configured — set [auth].client_id in the config file".into(),
            ));
        }
        let client = ClientId::parse(client_id)?;
        let tenant = TenantId::parse(config.auth.tenant.trim())?;
        let audience = Audience::parse(GRAPH_AUDIENCE)?;
        let scopes = ScopeSet::parse(&config.auth.scopes)?;
        let authority = config.authority();

        let session = SessionStore::open(config.session_path()?)?;
        let refresh_tokens: Arc<dyn RefreshTokenStore> = session.clone();
        let delegated = Arc::new(DelegatedSource::new(
            authority.clone(),
            client.clone(),
            scopes.clone(),
            audience.clone(),
            refresh_tokens,
        )?);

        let identity = TokenIdentity::new(
            authority.clone(),
            tenant.clone(),
            client.clone(),
            audience.clone(),
            scopes.clone(),
        );

        let source: Arc<dyn CredentialSource> = delegated.clone();
        let store: Arc<dyn TokenStore> = session.clone();
        let delegated_client =
            TokenClient::new(source, identity.clone(), audience.clone(), scopes, store);
        let bearer = Arc::new(delegated_client);
        let graph = GraphClient::new(config.graph.base.clone(), bearer.clone())?;

        // The call APIs are application-only, so they need their own
        // client and their own token. It is kept in memory: an app token
        // is cheap to mint again and does not belong in the session file,
        // which holds the person's own session.
        let app_scopes = ScopeSet::parse([APP_SCOPE])?;
        let app_source = AppTokenSource::new(
            authority.clone(),
            client_id,
            config.auth.client_secret.clone(),
            app_scopes.clone(),
            audience.clone(),
        )?;
        let app_identity = TokenIdentity::new(
            authority,
            tenant,
            client,
            audience.clone(),
            app_scopes.clone(),
        );
        let app = TokenClient::new(
            Arc::new(app_source),
            app_identity,
            audience,
            app_scopes,
            Arc::new(TokenCache::new()),
        );
        let app_graph = GraphClient::new(config.graph.base.clone(), Arc::new(app))?;

        // The person search and the message search are only documented
        // on the beta endpoint, so there is a third client for them.
        // It carries the person's own token: both searches are asked on
        // their behalf.
        let beta_graph = GraphClient::new(beta_base(&config.graph.base), bearer)?;

        Ok(Self {
            config,
            session,
            delegated,
            graph,
            app_graph,
            beta_graph,
            identity,
            previews: AtomicBool::new(true),
        })
    }

    /// The configuration this client was built from.
    #[must_use]
    pub const fn config(&self) -> &Config {
        &self.config
    }

    /// Whether a person is signed in.
    #[must_use]
    pub fn is_signed_in(&self) -> bool {
        self.session.is_signed_in()
    }

    /// Whether the app-only path is available.
    ///
    /// The client-credentials grant needs a client secret; a public
    /// client registration has none, and the call APIs cannot be reached
    /// without one.
    #[must_use]
    pub const fn has_app_secret(&self) -> bool {
        self.config.auth.client_secret.is_some()
    }

    /// Step one of the device-code sign-in: ask for a user code.
    ///
    /// Split from the polling step so a caller can show the code and the
    /// URL before the browser round-trip starts.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Http`] when the request fails and
    /// [`Error::Auth`] when the service refuses.
    pub async fn begin_device_sign_in(&self) -> Result<DeviceCodeInfo> {
        self.delegated.request_device_code().await
    }

    /// Step two of the device-code sign-in: wait for the person to finish.
    ///
    /// The refresh token and the access token are both written to the
    /// session file before this returns.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when the sign-in is declined, the code
    /// expires, or the service refuses.
    pub async fn complete_device_sign_in(&self, info: &DeviceCodeInfo) -> Result<AccessToken> {
        let token = self.delegated.poll_device_code(info).await?;
        self.session.put(&self.identity, &token)?;
        Ok(token)
    }

    /// Step one of the browser sign-in: start the loopback listener.
    ///
    /// The returned sign-in holds the listener and the URL, so the caller
    /// can show the URL and open it in a browser before waiting.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] when the listener cannot be bound and
    /// [`Error::Config`] when the authorization URL cannot be built.
    pub async fn begin_browser_sign_in(&self) -> Result<BrowserSignIn> {
        self.delegated.begin_browser_sign_in().await
    }

    /// Step two of the browser sign-in: wait for the code and exchange it.
    ///
    /// The refresh token and the access token are both written to the
    /// session file before this returns.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when the browser does not come back, the
    /// state does not match, or the directory refuses the code.
    pub async fn complete_browser_sign_in(&self, sign_in: &BrowserSignIn) -> Result<AccessToken> {
        let code = sign_in.wait_for_code().await?;
        let token = self.delegated.exchange_code(sign_in, &code).await?;
        self.session.put(&self.identity, &token)?;
        Ok(token)
    }

    /// Sign out: forget the cached token.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] when the session file cannot be removed.
    pub fn sign_out(&self) -> Result<()> {
        self.session.clear()
    }

    /// When Graph last asked us to slow down, and until when.
    ///
    /// The limit belongs to the application rather than to the call
    /// that met it, so it is kept for as long as the client lives.
    /// Nothing is asked of the service while this is in the future.
    pub fn throttled_until(&self) -> Option<Instant> {
        self.graph.throttled_until()
    }

    // ---- chat ----------------------------------------------------------

    /// The chats the signed-in person can see.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when nobody is signed in, and
    /// [`Error::Api`] when Graph refuses.
    pub async fn chats(&self) -> Result<Vec<Chat>> {
        let chats = Chats::new(&self.graph, self.config.ui.page_size);
        if self.previews.load(Ordering::Relaxed) {
            match chats.list(true).await {
                Err(Error::Api {
                    status: 400,
                    code: _,
                    message: _,
                }) => {
                    self.previews.store(false, Ordering::Relaxed);
                }
                other => return other,
            }
        }
        chats.list(false).await
    }

    /// The newest page of messages in a chat, newest first.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when nobody is signed in, and
    /// [`Error::Api`] when Graph refuses.
    pub async fn messages(&self, chat_id: &str) -> Result<MessagePage> {
        Chats::new(&self.graph, self.config.ui.page_size)
            .messages(chat_id)
            .await
    }

    /// The page of older messages a previous page linked to.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when nobody is signed in, and
    /// [`Error::Api`] when Graph refuses or the link has expired.
    pub async fn older_messages(&self, link: &str) -> Result<MessagePage> {
        Chats::new(&self.graph, self.config.ui.page_size)
            .page(link)
            .await
    }

    /// The signed-in person.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when nobody is signed in, and
    /// [`Error::Api`] when Graph refuses.
    pub async fn me(&self) -> Result<Profile> {
        self.graph.get("/me?$select=id,displayName").await
    }

    /// The people who match a search.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when nobody is signed in, and
    /// [`Error::Api`] when Graph refuses.
    pub async fn search_people(&self, query: &str) -> Result<Vec<Person>> {
        Search::new(&self.beta_graph).people(query).await
    }

    /// The messages that match a search, across every chat.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when nobody is signed in, and
    /// [`Error::Api`] when Graph refuses.
    pub async fn search_messages(&self, query: &str) -> Result<Vec<MessageHit>> {
        Search::new(&self.beta_graph).messages(query).await
    }

    /// The events between two moments.
    ///
    /// # Errors
    ///
    /// Returns an error when Graph refuses.
    pub async fn events(&self, from: jiff::Timestamp, to: jiff::Timestamp) -> Result<Vec<Event>> {
        Calendar::new(&self.graph).events(from, to).await
    }

    /// The files a message carries.
    ///
    /// # Errors
    ///
    /// Returns an error when Graph refuses.
    pub async fn message_files(&self, chat_id: &str, message_id: &str) -> Result<Vec<Attachment>> {
        Files::new(&self.graph)
            .attachments(chat_id, message_id)
            .await
    }

    /// The bytes of a file in a chat.
    ///
    /// # Errors
    ///
    /// Returns an error when the file cannot be reached.
    pub async fn download_file(&self, url: &str) -> Result<Vec<u8>> {
        Files::new(&self.graph).download(url).await
    }

    /// Puts a file in a chat, as a message that carries it.
    ///
    /// # Errors
    ///
    /// Returns an error when Graph refuses.
    pub async fn upload_file(
        &self,
        chat_id: &str,
        name: &str,
        bytes: &[u8],
    ) -> Result<ChatMessage> {
        Files::new(&self.graph).upload(chat_id, name, bytes).await
    }

    /// Puts several files in a chat, as one message that carries them.
    ///
    /// The message is the one that would have gone out anyway: the
    /// words, and the people they name. Without any words, the
    /// message carries the files alone.
    ///
    /// # Errors
    ///
    /// Returns an error when Graph refuses.
    pub async fn upload_files(
        &self,
        chat_id: &str,
        files: &[Upload],
        message: &OutgoingMessage,
    ) -> Result<ChatMessage> {
        Files::new(&self.graph)
            .upload_files(chat_id, files, message)
            .await
    }

    /// Puts several files in a channel, as one message that carries
    /// them.
    ///
    /// The files go into the team's `SharePoint` library, in the folder
    /// that backs the channel. With `reply_to`, the message is a
    /// reply in that thread.
    ///
    /// # Errors
    ///
    /// Returns an error when Graph refuses.
    pub async fn upload_to_channel(
        &self,
        channel: &ChannelRef,
        reply_to: Option<&str>,
        files: &[Upload],
        message: &OutgoingMessage,
    ) -> Result<ChatMessage> {
        Files::new(&self.graph)
            .upload_to_channel(channel, reply_to, files, message)
            .await
    }

    /// The bytes of a picture hosted on Graph.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when nobody is signed in, and
    /// [`Error::Api`] when Graph refuses.
    pub async fn image_bytes(&self, url: &str) -> Result<Vec<u8>> {
        self.graph.get_bytes(url).await
    }

    /// Whether the signed-in person's token carries a scope.
    pub fn has_scope(&self, scope: &str) -> bool {
        self.identity
            .scopes()
            .iter()
            .any(|granted| granted == scope)
    }

    /// Starts a chat with one person.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when nobody is signed in, and
    /// [`Error::Api`] when Graph refuses.
    pub async fn create_chat(&self, my_id: &str, their_id: &str) -> Result<Chat> {
        Chats::new(&self.graph, self.config.ui.page_size)
            .create_one_on_one(my_id, their_id)
            .await
    }

    /// Sends a message to a chat.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when nobody is signed in, and
    /// [`Error::Api`] when Graph refuses.
    pub async fn send_message(
        &self,
        chat_id: &str,
        message: &OutgoingMessage,
    ) -> Result<ChatMessage> {
        Chats::new(&self.graph, self.config.ui.page_size)
            .send(chat_id, message)
            .await
    }

    /// Every channel of every team the signed-in person is in, as list
    /// entries, in team order then channel order.
    ///
    /// A team whose channels cannot be listed is left out rather than
    /// failing the rest.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when nobody is signed in, and
    /// [`Error::Api`] when Graph refuses the list of teams — a 403 when the
    /// session lacks `Team.ReadBasic.All`, or when it lacks
    /// `Channel.ReadBasic.All` for every team.
    pub async fn channels(&self) -> Result<Vec<Chat>> {
        let api = Channels::new(&self.graph, self.config.ui.page_size);
        let mut teams = api.joined_teams().await?;
        teams.retain(|t| t.is_archived != Some(true));
        teams.sort_by_key(|t| t.display_name.clone().unwrap_or_default().to_lowercase());
        let mut entries = Vec::new();
        let mut refused = None;
        for team in &teams {
            match api.list(&team.id).await {
                Ok(mut channels) => {
                    channels.retain(|c| c.is_archived != Some(true));
                    // "General" first, the way Teams lists them.
                    channels.sort_by_key(|c| {
                        let name = c.display_name.clone().unwrap_or_default().to_lowercase();
                        (name != "general", name)
                    });
                    entries.extend(channels.iter().map(|c| Chat::from_channel(team, c)));
                }
                Err(err) => refused = Some(err),
            }
        }
        match refused {
            Some(err) if entries.is_empty() && !teams.is_empty() => Err(err),
            _ => Ok(entries),
        }
    }

    /// The newest page of a channel's threads, with their replies.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when nobody is signed in, and
    /// [`Error::Api`] when Graph refuses — a 403 when the session lacks
    /// `ChannelMessage.Read.All`.
    pub async fn channel_threads(&self, channel: &ChannelRef) -> Result<MessagePage> {
        Channels::new(&self.graph, self.config.ui.page_size)
            .threads(channel)
            .await
    }

    /// The page of a channel's threads a previous page linked to.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when nobody is signed in, and
    /// [`Error::Api`] when Graph refuses or the link has expired.
    pub async fn older_threads(&self, link: &str) -> Result<MessagePage> {
        Channels::new(&self.graph, self.config.ui.page_size)
            .page(link)
            .await
    }

    /// Starts a thread in a channel, or with `reply_to` replies in one.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when nobody is signed in, and
    /// [`Error::Api`] when Graph refuses — a 403 when the session lacks
    /// `ChannelMessage.Send`.
    pub async fn post_to_channel(
        &self,
        channel: &ChannelRef,
        reply_to: Option<&str>,
        message: &OutgoingMessage,
    ) -> Result<ChatMessage> {
        Channels::new(&self.graph, self.config.ui.page_size)
            .post(channel, reply_to, message)
            .await
    }

    /// Hides a chat from the signed-in person's list, or shows it again.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when nobody is signed in, and
    /// [`Error::Api`] when Graph refuses — a 403 when the session lacks
    /// `Chat.ReadWrite`.
    pub async fn set_chat_hidden(
        &self,
        chat_id: &str,
        user: &UserIdentity,
        hidden: bool,
    ) -> Result<()> {
        Chats::new(&self.graph, self.config.ui.page_size)
            .set_hidden(chat_id, user, hidden)
            .await
    }

    /// Set the signed-in person's own availability.
    ///
    /// The state is what a person would say — "busy", "donotdisturb" —
    /// and Graph wants the availability and the activity that go with
    /// it. The duration is an ISO 8601 one, such as "PT8H".
    ///
    /// Both of Graph's ways of being told are used: the preferred
    /// presence, which is the person's own choice and lasts, and the
    /// application's presence session, which is what is true while the
    /// app is running. A state Graph takes only one way is put that
    /// way.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Config`] when the state is not one Graph
    /// knows, and [`Error::Auth`] when the token may not write the
    /// person's presence.
    pub async fn set_presence(
        &self,
        user_id: &str,
        state: &str,
        duration: Option<&str>,
    ) -> Result<()> {
        let Some(state) = presence::state(state) else {
            return Err(Error::Config(format!(
                "no presence state called “{state}” — try one of: {}",
                presence::state_names().join(", ")
            )));
        };
        let preferred = state.preferred;
        if preferred.is_none() && state.session.is_none() {
            return Err(Error::Config(format!(
                "Teams does not let an application set “{}”",
                state.label
            )));
        }
        // A session is always held, even for a state only the
        // preferred presence takes: Graph says the preferred presence
        // takes effect only while a session exists, and the session
        // outranks nothing — the preferred presence does.
        let session = state.session.or(Some(AVAILABLE_SESSION));
        if let Some((availability, activity)) = preferred {
            Presence::new(&self.graph)
                .set_preferred(user_id, availability, activity, duration)
                .await?;
        }
        if let Some((availability, activity)) = session {
            Presence::new(&self.graph)
                .set_session(
                    user_id,
                    self.session_id(),
                    availability,
                    activity,
                    Some(SESSION_DURATION),
                )
                .await?;
        }
        Ok(())
    }

    /// Put the application's presence session again.
    ///
    /// A session lasts four hours at the most, so it is put again
    /// while the app runs; the preferred presence lasts days and is
    /// left alone.
    pub async fn keep_presence(&self, user_id: &str, state: &str) -> Result<()> {
        let Some(state) = presence::state(state) else {
            return Ok(());
        };
        let (availability, activity) = state.session.unwrap_or(AVAILABLE_SESSION);
        Presence::new(&self.graph)
            .set_session(
                user_id,
                self.session_id(),
                availability,
                activity,
                Some(SESSION_DURATION),
            )
            .await
    }

    /// The id of this application, which owns its presence session.
    fn session_id(&self) -> &str {
        self.config.auth.client_id.trim()
    }

    /// Set the signed-in person's status message: the line under the
    /// name, the "heads down until Friday" of Teams.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when the token may not write presence,
    /// and [`Error::Api`] when Graph refuses the message.
    pub async fn set_status_message(&self, user_id: &str, text: &str) -> Result<()> {
        Presence::new(&self.graph)
            .set_status_message(user_id, text)
            .await
    }

    /// The messages that changed in every chat the person is in.
    ///
    /// The delta query is an application-only one: it needs an app
    /// token with `Chat.Read.All`, not the person's own token. A
    /// registration without a client secret has no such token, and the
    /// caller falls back to fetching each chat's page.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when nobody is signed in, and
    /// [`Error::Api`] when Graph refuses — a 403 when the app
    /// registration has not been given `Chat.Read.All`.
    pub async fn delta_messages(&self, user_id: &str, cursor: Option<&str>) -> Result<DeltaRound> {
        Chats::new(&self.app_graph, self.config.ui.page_size)
            .delta(user_id, cursor)
            .await
    }

    /// Reacts to a message, with the reaction as the character itself.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when nobody is signed in, and
    /// [`Error::Api`] when Graph refuses — a 403 when the session
    /// lacks `ChatMessage.Send`.
    pub async fn set_reaction(
        &self,
        chat_id: &str,
        message_id: &str,
        reaction: &str,
    ) -> Result<()> {
        Chats::new(&self.graph, self.config.ui.page_size)
            .set_reaction(chat_id, message_id, reaction)
            .await
    }

    /// Takes a reaction back.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when nobody is signed in, and
    /// [`Error::Api`] when Graph refuses.
    pub async fn unset_reaction(
        &self,
        chat_id: &str,
        message_id: &str,
        reaction: &str,
    ) -> Result<()> {
        Chats::new(&self.graph, self.config.ui.page_size)
            .unset_reaction(chat_id, message_id, reaction)
            .await
    }

    /// Deletes a message of the signed-in person's own.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when nobody is signed in, and
    /// [`Error::Api`] when Graph refuses — a 403 when the session
    /// lacks `Chat.ReadWrite`.
    pub async fn delete_message(
        &self,
        user_id: &str,
        chat_id: &str,
        message_id: &str,
    ) -> Result<()> {
        Chats::new(&self.graph, self.config.ui.page_size)
            .delete_message(user_id, chat_id, message_id)
            .await
    }

    /// Brings a deleted message back.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when nobody is signed in, and
    /// [`Error::Api`] when Graph refuses — a 404 when the message is
    /// gone for good.
    pub async fn undo_delete(&self, user_id: &str, chat_id: &str, message_id: &str) -> Result<()> {
        Chats::new(&self.graph, self.config.ui.page_size)
            .undo_delete(user_id, chat_id, message_id)
            .await
    }

    /// Replies, quoting the messages named.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when nobody is signed in, and
    /// [`Error::Api`] when Graph refuses.
    pub async fn reply_with_quote(
        &self,
        chat_id: &str,
        message_ids: &[String],
        body: &OutgoingBody,
    ) -> Result<ChatMessage> {
        Chats::new(&self.graph, self.config.ui.page_size)
            .reply_with_quote(chat_id, message_ids, body)
            .await
    }

    /// Starts a chat with several people.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when nobody is signed in, and
    /// [`Error::Api`] when Graph refuses — a 403 when the session
    /// lacks `Chat.Create`.
    pub async fn create_group(&self, my_id: &str, their_ids: &[String]) -> Result<Chat> {
        Chats::new(&self.graph, self.config.ui.page_size)
            .create_group(my_id, their_ids)
            .await
    }

    /// Tells Graph that a chat has been read, so the other devices
    /// show it read too.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when nobody is signed in, and
    /// [`Error::Api`] when Graph refuses — a 404 when the chat is
    /// gone, or a 403 when the session lacks `Chat.ReadWrite`.
    pub async fn mark_read(&self, chat_id: &str, user: &UserIdentity) -> Result<()> {
        Chats::new(&self.graph, self.config.ui.page_size)
            .mark_read(chat_id, user)
            .await
    }

    /// Leaves a chat by removing the signed-in person's own membership.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when nobody is signed in, and
    /// [`Error::Api`] when Graph refuses — a 403 when the session lacks
    /// `ChatMember.ReadWrite`.
    pub async fn leave_chat(&self, chat_id: &str, membership_id: &str) -> Result<()> {
        Chats::new(&self.graph, self.config.ui.page_size)
            .remove_member(chat_id, membership_id)
            .await
    }

    // ---- presence ------------------------------------------------------

    /// The presence of a set of users.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when nobody is signed in, and
    /// [`Error::Api`] when Graph refuses.
    pub async fn presences(&self, ids: &[String]) -> Result<Vec<UserPresence>> {
        Presence::new(&self.graph).for_users(ids).await
    }

    // ---- calls ---------------------------------------------------------

    /// Place a call to a user, with the application's own permissions.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when the registration has no client
    /// secret, and [`Error::Api`] when Graph refuses.
    pub async fn call_user(&self, user_id: &str) -> Result<Call> {
        Calls::new(&self.app_graph)
            .create_to_user(user_id, &["audio"])
            .await
    }

    /// The state of a call.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when the registration has no client
    /// secret, and [`Error::Api`] when Graph refuses.
    pub async fn call_state(&self, call_id: &str) -> Result<Call> {
        Calls::new(&self.app_graph).get(call_id).await
    }

    /// Hang up on a call.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when the registration has no client
    /// secret, and [`Error::Api`] when Graph refuses.
    pub async fn call_terminate(&self, call_id: &str) -> Result<()> {
        Calls::new(&self.app_graph).terminate(call_id).await
    }

    /// Answer an incoming call.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when the registration has no client
    /// secret, and [`Error::Api`] when Graph refuses.
    pub async fn call_answer(&self, call_id: &str) -> Result<Call> {
        Calls::new(&self.app_graph).answer(call_id).await
    }

    /// Mute yourself on a call.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when the registration has no client
    /// secret, and [`Error::Api`] when Graph refuses.
    pub async fn call_mute(&self, call_id: &str) -> Result<Call> {
        Calls::new(&self.app_graph).mute(call_id).await
    }

    /// Unmute yourself on a call.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when the registration has no client
    /// secret, and [`Error::Api`] when Graph refuses.
    pub async fn call_unmute(&self, call_id: &str) -> Result<Call> {
        Calls::new(&self.app_graph).unmute(call_id).await
    }
}

impl std::fmt::Debug for TeamsClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TeamsClient")
            .field("signed_in", &self.is_signed_in())
            .field("app_secret", &self.has_app_secret())
            .field("identity", &self.identity)
            .finish_non_exhaustive()
    }
}
