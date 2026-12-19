<p align="center">
  <img src="assets/boomslang.png" alt="boomslang: a green snake coiled in an S" width="160">
</p>

<h1 align="center">boomslang</h1>

<p align="center">A terminal UI Microsoft Teams client, in Rust.</p>

![boomslang, in its own theme](docs/screenshots/boomslang.svg)

Try it without an account — nothing is fetched and everyone in it is made up:

```bash
cargo run --release -- demo
```

## What it is

A single binary that signs you in to Microsoft 365 with your own Azure AD
application, then gives you a chat list, the messages in each chat, presence,
and call signalling — in the terminal.

- **Chat** — list chats, read messages, send messages, via Microsoft Graph.
- **Channels** — your teams' channels beside your chats: read the threads,
  start one, reply in one.
- **Presence** — who is in the chat and what they are doing.
- **Calls** — create, answer, mute, unmute and hang up a call.

## The interface

| | |
| --- | --- |
| ![splash](docs/screenshots/splash.svg) | ![synthwave](docs/screenshots/synthwave.svg) |
| ![aurora help](docs/screenshots/help.svg) | ![daylight](docs/screenshots/daylight.svg) |
| ![a channel, replying in a thread](docs/screenshots/channels.svg) | |

- **Bubbles.** Other people's messages sit on the left under a round
  avatar, yours on the right. A run of messages from one person shares one
  bubble, tinted with their colour, with corners rounded off in quadrant
  blocks. `z` flattens them (compact density).
- **Rich text.** Bold, italic, strikethrough, inline and block code,
  quotes, lists, links (underlined; `o` opens the newest one on screen,
  and a click opens the one under the cursor),
  `@mentions`, and Teams' `<emoji>` tags — all kept when a line wraps.
- **Everything a message carries.** Quoted replies, reaction chips with
  counts (yours highlighted), files — which are links to the OneDrive or
  SharePoint where Teams keeps them — edits (`✎`), `‼ URGENT` and
  `! important`, an `@you` badge and tinted bubble when you are mentioned,
  and system events — calls with their length, people joining, renames,
  pins — as centred pills.
- **A cursor over the messages.** `↑` `↓` (or `j` `k`) move it, and the
  bar down the gutter says where it is; the message it is on is tinted.
  `e` opens a picker of reactions — the same one again takes it back —
  `d` asks before deleting a message of your own, and `y` puts what you
  write next in reply to the message under the cursor.
- **Where you left off.** Unread counts from Teams' own read marker, a
  `NEW` rule at the first unread message, day rules, and `n` to jump to
  the next unread chat. The window title carries the unread count. With
  `ui.sync_read_state` on, what you have read here is told to Graph, so
  the other devices agree.
- **Live.** New messages glow as they land. Scrolled up, a pill counts
  what arrived below. Messages you send show at once with a spinner and are
  handed back to the compose box if Graph refuses them.
- **Notifications.** Toasts slide in for messages in other chats; with the
  window in the background, a desktop notification goes out. It goes to the
  desktop's own notification daemon where there is one — GNOME, KDE Plasma,
  XFCE, Cinnamon and MATE answer to the same call, and so do the daemons
  that window managers use, dunst and mako and swaync — and to the terminal
  otherwise, with the escape sequence that terminal answers to.
- **Motion.** An opening screen where the wordmark decrypts out of glyph
  rain and a snake crosses underneath; a gradient that flows round the
  focused pane; shimmer on the wordmark; skeleton loaders; and transitions
  from [tachyonfx](https://github.com/ratatui/tachyonfx) on reveal, chat
  switches, menus, theme changes and sends. `E` cycles full → reduced
  (transitions only) → off.
- **Six themes.** `boomslang`, `synthwave`, `aurora`, `ember`, `daylight`
  (light) and `mono`. `T` cycles them. The one you choose is remembered, so
  the next run starts in it. Written in 24-bit colour and mapped onto the
  256-colour palette for terminals without it, Apple's Terminal included.
  `NO_COLOR` selects `mono`.
- **Search and compose.** `f` fuzzy-searches chats by name or member as you type (`gh` finds "Grace Hopper"), best match first, with the matched letters highlighted.
  The editor has a real cursor, word motions, multi-line messages
  (`⌥⏎`/`⇧⏎`), bracketed paste and `:shortcode:` emoji.
  An `@` at the start of a word opens a picker of the people in the chat:
  type a name or an email handle (`sbak` finds "Steven Baker"), `⏎` picks
  them, and the name goes out as a real mention, so Teams notifies them.
- **New chats.** `c` (or `/new`) starts a chat that does not exist
  yet: a row above the compose box says who it is for, the picker
  narrows the people down as you type, and what you write opens the
  conversation. The people on offer are the ones you already talk to —
  the chats name them — and `@` changes who it is for.
- **Pins.** `p` (or `/pin`) pins the selected chat to the top of the list,
  and again unpins it. Pins are kept in `pins.json` beside the config.
- **Hide and leave.** `x` (or `/hide`) hides the selected chat; it comes
  back when someone writes in it, and a search with `f` still finds it, where
  `x` shows it again. `X` (or `/leave`) leaves a group chat, after asking.
  Leaving needs a permission the default sign-in leaves out — see
  [the permissions boomslang needs](#the-permissions-boomslang-needs).
  A chat pinned in Teams cannot be hidden: Graph refuses until it is
  unpinned there, and says so rather than failing quietly.
- **Channels.** Each team you're in gets a heading under your chats, with
  its channels beneath it (General first). A channel reads as threads: each
  post with its latest replies indented under it. `[` and `]` pick a
  thread, which then shows every reply, and what you write goes in as a
  reply to it; `Esc` lets go, and what you write starts a new thread.
  Search finds channels by name or team. Reading a channel needs a
  permission that takes an administrator's consent — see
  [the permissions boomslang needs](#the-permissions-boomslang-needs).
- **Pictures.** A picture pasted into a chat is drawn in the message, small
  but true to its colours, four pixels to a cell. It comes down in the
  background, so the conversation keeps moving while it does. Under it
  is a link to the picture itself, for when the small copy is not
  enough — `[ui] pictures` can leave the blocks out, or leave the
  link out, as you please. The pictures *of people* — the avatar beside
  each message — are off for now: they came out as noise rather than a
  face, and the issue that tracks the work is
  [#5](https://github.com/greysquirr3l/boomslang/issues/5). People are
  drawn with their initials until then.
- **Files.** `^O` (or `/attach`) opens a browser of the files on this
  machine: the folders and the files beside the cursor, a filter that
  narrows them as you type (`rep` finds `report.pdf`), and `space`
  to mark several so they go out together. The files are shown under
  the compose box, and `Enter` sends them with whatever you have
  written — one message carries the words and the files. `⌫` on an
  empty compose box takes the last file off. The files are put in the
  chat's own folder in OneDrive, and a file of the same name is
  renamed rather than replacing the one that is already there. A
  channel keeps its files in the team's SharePoint library instead, in
  the folder that backs the channel, and a reply in a thread takes them
  with it. A file in a chat needs `Files.ReadWrite`; a file in a
  channel needs `Sites.ReadWrite.All`, which an administrator has to
  consent to. Without them the app says which permission is missing.
- **Mouse.** The wheel scrolls whatever it is over; clicks pick chats and
  focus panes. Clicking a section heading folds that section away, and
  clicking it again opens it — the arrow beside the name says which way
  it is. Clicking a link opens it. Clicking the presence at the top of
  the window opens the picker that sets your own status. Narrow
  terminals show one pane at a time. `m` hands the mouse back to the
  terminal, so that text can be selected and copied; `m` again takes it
  back.
- **Your own status.** Click the presence at the top of the window — the
  dot beside your name — and a picker opens. `↑` `↓` or a click chooses
  the state (available, busy, in a call, presenting, do not disturb, be
  right back, away, offline) and the line under your name is written in
  the box below it. `⏎` — or a click on one of the states — puts it to
  Teams, and only what you changed is sent: a picker that is opened and
  closed again changes nothing. A meeting and an out-of-office are not
  on the list: Teams works those out from your calendar. The command
  line says the same thing —
  `boomslang presence --set busy`, `boomslang presence --status "heads
  down"` — and so does `/status` in the command palette.

The screenshots are rendered by `cargo run --example screenshots`, from the
same demo workspace, so they always match the code.

The protocol behind it was recovered from the Microsoft Teams macOS app. That
recovered material is not part of this repository. The Teams-native surface
the app downloads at run time — chatsvc, the realtime channels, and incoming
calls — is not implemented yet; Graph is what boomslang calls.

## Requirements

- Rust stable **1.100.1** or newer (the toolchain is pinned in
  `rust-toolchain.toml`)
- An Azure AD application you can register (below)
- A Microsoft 365 work or school account with Teams

## Build

boomslang's interface is built on
[cornichon](https://github.com/greysquirr3l/cornichon), which it takes from a
checkout beside this one until a cornichon release carries the toolkit:

```bash
git clone https://github.com/greysquirr3l/cornichon ../cornichon
cargo build --release
./target/release/boomslang --help
```

To put `boomslang` on your `PATH` (in `~/.cargo/bin`), install it from the
checkout instead:

```bash
cargo install --path . --locked
```

A Linux binary is attached to the
[releases](https://github.com/greysquirr3l/boomslang/releases), for the
people who would rather not build it; the other platforms are built from
the source above.

## Register your Azure AD application

boomslang signs in with **your own** app registration, not one shipped by
Microsoft. That keeps your tenant's consent screen naming your application.

1. In the [Azure portal](https://portal.azure.com), create an app
   registration under **Microsoft Entra ID → App registrations**.
2. **Authentication → Platform configurations → Add a platform** →
   **Mobile and desktop applications**. Set the client id to `public`.
   A public client holds no secret, so there is nothing to keep safe, and
   the consent screen names your application rather than a secret.

   On that same platform, add a **Redirect URI** of `http://127.0.0.1`
   (and `http://localhost` if you would rather have both). boomslang
   listens on the loopback interface on a port the operating system
   picks, and the directory ignores the port for a loopback address — but
   the address itself has to be registered. This is what the browser
   sign-in redirects back to.

   The call paths are the one thing a public client cannot do: they mint
   their own token with the client-credentials grant, and a public client
   has no secret to grant it with. If you want to place a call, register
   the application as a **web** application with a client secret as well,
   and put the secret in the config file — see
   [Calls, honestly](#calls-honestly).
3. **API permissions → Add a permission → Microsoft Graph**, and add
   what the tables below name: the delegated ones under "Delegated
   permissions", the application ones under "Application permissions",
   then **Grant admin consent**.

   #### The permissions boomslang needs

   This is the whole list — nothing outside it is asked for. A permission
   that is missing is named in the error when the feature is used, so a
   registration that stops short of one still works, just less.

   **Delegated permissions.** The person's own token. The person consents
   for themselves, and no administrator is needed.

   | Permission | What it unlocks |
   | --- | --- |
   | `offline_access`, `openid`, `profile` | signing in, and the refresh token |
   | `User.Read` | who am I |
   | `Chat.ReadWrite` | read chats and their messages, react, hide a chat, mark it read — it covers reading, so `Chat.Read` is not wanted alongside it |
   | `Chat.Create` | start a chat, one to one or with a group |
   | `ChatMessage.Send` | send messages, and quote one |
   | `Presence.Read.All` | presence |
   | `Presence.ReadWrite` | setting your own presence and status message |
   | `Team.ReadBasic.All` | the teams you're in |
   | `Channel.ReadBasic.All` | their channels |
   | `ChannelMessage.Send` | post and reply in channels |
   | `Calendars.Read` | the calendar |
   | `Files.ReadWrite` | attaching a file in a chat, which lives in the chat's own folder |

   **Delegated permissions that take an administrator's consent.** They
   are asked for only when the feature is wanted, so they are not in the
   code's default scope list: a first sign-in never stops at "needs admin
   approval".

   | Permission | What it unlocks | Admin consent |
   | --- | --- | --- |
   | `ChatMember.ReadWrite` | leaving a chat (`X`) | yes |
   | `ChannelMessage.Read.All` | reading channel threads | yes |
   | `Sites.ReadWrite.All` | attaching a file in a channel, which lives in the team's SharePoint library | yes |

   **Application permissions.** These are the application's own token,
   from the client-credentials grant, so they need a client secret on the
   registration and an administrator's consent.

   | Permission | What it unlocks | Admin consent |
   | --- | --- | --- |
   | `Chat.Read.All` | the delta query | yes |
   | `Calls.Initiate.All` | placing a call | yes |

   The delegated permissions are what `scopes` in the config file holds.
   To use one of the second table, add it to `scopes` as well as to the
   registration, then run `boomslang login` again; an administrator can
   grant the consent on the sign-in screen ("Consent on behalf of your
   organization") or under **API permissions → Grant admin consent**.
   Without it, the feature says which permission is missing.

   Setting your own presence and your status message needs
   `Presence.ReadWrite`. It is in the first table — a person can consent
   to it for themselves, no administrator needed — but it is not in the
   code's default scope list either, because it is only wanted by that
   feature: add it to `scopes` and sign in again, and the picker at the
   top of the window can put a presence and a status message to Teams.

   You can also leave this step out entirely. A permission that is not
   pre-registered is asked for on the consent screen the first time
   somebody signs in, which works — but pre-registering means the first
   sign-in has nothing to agree to.

4. Note the **Application (client) ID**.

## Configure

```bash
boomslang config --init
# edit the file it names, then:
boomslang config
```

The config lives at `~/.config/boomslang/config.toml`:

```toml
[auth]
client_id = "00000000-0000-0000-0000-000000000000"   # your app registration
tenant = "common"                                    # or a tenant id
scopes = ["offline_access", "openid", "profile", "User.Read", "Chat.ReadWrite", "Chat.Create", "ChatMessage.Send", "Team.ReadBasic.All", "Channel.ReadBasic.All", "ChannelMessage.Send", "Presence.Read.All", "Calendars.Read", "Files.ReadWrite"]
client_secret = "…only for the call paths…"          # optional

[graph]
base = "https://graph.microsoft.com/v1.0"

[logging]
level = "info"         # off, error, warn, info, debug or trace

[ui]
poll_seconds = 5
page_size = 50
cache = true            # keep loaded chats and messages on disk
theme = "boomslang"     # synthwave, aurora, ember, daylight, mono; a theme chosen in the app is remembered
motion = "full"         # reduced = transitions only; off = nothing moves
density = "cozy"        # compact = flat bubbles, one-line chat rows
color = "auto"          # truecolor or 256 to override detection
notify = true           # desktop notifications when the window is behind
notify_channel = "auto" # auto, terminal, desktop or both
notify_protocol = "auto" # auto, osc9, osc777 or osc99
pictures = "auto"       # blocks with a link to the picture; blocks or link alone
picture_style = "quadrant" # quadrant, half or braille: what the blocks are drawn with
splash = true           # the opening animation
delta_messages = true    # ask Graph what changed in every chat, in one call
sync_read_state = false # tell Graph when a chat is read, so other devices agree
```

`scopes` holds the delegated permissions, and it is the first table of
[the permissions boomslang needs](#the-permissions-boomslang-needs). The
three that take an administrator's consent are not in it by default; add
them there when you want the feature, then run `boomslang login` again.

With `cache = true` (the default), the chat list and the newest 200
messages of each chat you have opened are written to the platform cache
directory (`~/Library/Caches/boomslang/messages.json` on macOS,
`~/.cache/boomslang/messages.json` on Linux), owner-only. The UI opens with
them and switching chats is instant; Graph catches up in the background.
The file holds message text, so set `cache = false` if that is not
acceptable on this machine. `/logout` deletes it.

More than one directory is searched, and the first one that holds a
config wins:

1. `$XDG_CONFIG_HOME/boomslang`, when `XDG_CONFIG_HOME` is set
2. `~/.config/boomslang`
3. the platform's own directory — `~/Library/Application Support/boomslang`
   on macOS, `%APPDATA%\boomslang` on Windows

A new config is written to the first of those; one that was left at any
of them is found. `boomslang config` prints the file it settled on,
and the session file that goes with it.

The client secret is only needed for the call paths, which use the
client-credentials grant. It is wrapped so it never reaches a log line, but
the config file is plain text — keep it out of version control.

### Polling

`poll_seconds` is how often the chat list is fetched — five seconds by
default. The presence of everyone in it is fetched on the same beat, but
only while the terminal is in the foreground: it is the largest of the
calls and the least worth the quota, and nobody reads green dots in a
window they are not looking at. Coming back to the window fetches them
again.

Graph does not like being asked too often. When it answers 429, the wait
it asks for is honoured — and when it says nothing, a backoff of our own
is used, five seconds doubling with every refusal in a row, up to five
minutes. Nothing is asked of the service during the wait, and the status
bar counts down to the moment it can be asked again.

Two copies of boomslang fetch twice as often, and they share one session
file, which Microsoft does not like: a refresh token is used once, so the
second copy signs the first one out. One copy is the way.

### Read state

boomslang keeps its own record of what it has read, in the cache file, and
Graph keeps one too — the marker every device shows. By default the two are
kept apart: a chat is read here, and elsewhere it stays unread until you
look at it there.

`ui.sync_read_state` closes the gap. With it on, a chat you have read is
told to Graph, and the browser, Outlook and the phone show it read as well.

The endpoint that does it — `POST /chats/{chat-id}/markChatReadForUser` — is
a beta one. Microsoft says the beta APIs are subject to change and are not
supported in production use, so it is off unless it is asked for. It needs
`Chat.ReadWrite`, which the sign-in already asks for, so turning it on
costs nothing but the setting.

### The delta query

Graph can answer with everything that changed in every chat at once,
instead of one call for the chat on screen every few seconds. The query
is `GET /users/{id}/chats/getAllMessages/delta`, and it answers with a
link that remembers where it got to, so the next call brings only what
changed since.

Two things are needed for it, and both are about how the token is
minted. It is an **application-only** query — the person's own token is
not allowed to call it — so it needs an app token with `Chat.Read.All`.
That means a client secret on the app registration, and
`Chat.Read.All` added as an **application** permission, which takes an
administrator's consent. Without either, boomslang fetches each chat's
page as it always did, and says so.

`Chat.Read.All` has to be consented as an application permission.
Consenting it as a delegated one does nothing here: an app token carries
only the application's own permissions, and Graph answers "Missing role
permissions on the request" — which boomslang reports as the
registration not having been given `Chat.Read.All`. The full list is in
[the permissions boomslang needs](#the-permissions-boomslang-needs).

The cursor is kept in the cache file, so the query carries on across
restarts. The first round asks only for what changed from the moment it
started: the older messages are fetched a chat at a time, and that is
what the cache is built from.

`ui.delta_messages` turns it off.

### Notifications

Two settings decide where a notification goes and how the terminal is
asked for it.

`notify_channel` picks the destination: `auto` (the desktop's own
notification daemon when it answers, the terminal otherwise), `terminal`,
`desktop`, or `both`. The daemon is the freedesktop one, so GNOME, KDE
Plasma, XFCE, Cinnamon and MATE answer to the same call, and so do the
daemons that window managers use — dunst, mako, swaync, waybar. There is
nothing to install per desktop. The terminal is the fallback: a
notification the daemon refuses still goes out rather than nowhere. A
remote session keeps to the terminal, because the bus on the machine it
is running on belongs to the machine, and nobody is watching it.

`notify_protocol` picks the escape sequence: `auto` works it out from
the environment, and `osc9`, `osc777` and `osc99` ask for one by name.

| Sequence | Terminals |
| --- | --- |
| OSC 9 | iTerm2, Ghostty, WezTerm, Contour |
| OSC 777 | gnome-terminal, Tilix, Terminator, xfce4-terminal, Windows Terminal, Konsole, rxvt |
| OSC 99 | kitty, foot |

Two of them need something from the terminal:

- **Windows Terminal** keeps OSC 777 behind a setting of its own —
  `"compatibility.allowOSC777": true` in `settings.json` — which is off
  by default. Its OSC 9 is the ConEmu family, not a notification.
- **The VTE terminals** treat OSC 777 as a legacy API that the
  application has to enable, so it depends on the terminal: gnome-terminal
  does, others may not.

Inside tmux the sequence is wrapped in a passthrough, which tmux only
passes on when `set -g allow-passthrough on` is in its config. Inside GNU
screen it is wrapped the same way.

## Use it

```bash
boomslang login               # browser sign-in; opens a page and waits for you
boomslang login --device-code # the code-and-URL flow instead
boomslang logout              # forget the cached token
boomslang chats               # list chats
boomslang messages <chat-id>  # print a chat's messages
boomslang send <chat-id> "hi"
boomslang presence <user-id> [<user-id>…]     # whose presence to show
boomslang presence                            # your own presence
boomslang presence --set busy                 # set your own availability
boomslang presence --status "heads down"     # set your own status message
boomslang presence --clear-status             # take the status message back
boomslang presence --set busy --for 8h        # and for how long
boomslang people <query>                      # find the people who match
boomslang search <query>                      # find the messages that match
boomslang files <chat-id> <message-id>         # the files a message carries
boomslang download <chat-id> <message-id> [dir] # fetch those files
boomslang upload <chat-id> <file>…            # put files in a chat
boomslang calendar [--days N]                 # the meetings of the next few days
boomslang react <chat-id> <message-id> "👍"    # react to a message
boomslang unreact <chat-id> <message-id> "👍"  # take the reaction back
boomslang delete <chat-id> <message-id>        # delete a message of your own
boomslang undelete <chat-id> <message-id>      # bring a deleted message back
boomslang quote <chat-id> <message-id> "hi"    # reply, quoting the message
boomslang group <user-id> [<user-id>…]         # start a chat with several people
boomslang                     # the TUI
boomslang demo                # the TUI, offline, with a made-up workspace
```

The verbs that act on one message — reacting, deleting, quoting — are in
the interface too: the cursor walks the messages with `↑` `↓`, and `e`
`d` and `y` act on the one it is on. The command line does the same
without a cursor, which is what a script wants.

The first run asks you to sign in:

```plaintext
Open this URL to sign in:
  https://login.microsoftonline.com/<tenant>/oauth2/v2.0/authorize?…
A browser was opened.
Waiting for the sign-in…
Signed in. Token valid until 2026-12-10 22:27:09 UTC.
```

The browser flow listens on `127.0.0.1` for the redirect, and the URL is
printed as well as opened, so a machine with no browser can still sign in
by copying it.

### When the device-code flow is refused

Some tenants refuse the device-code flow for everybody. Microsoft ships a
Conditional Access policy called **"Block device code flow"** that does
exactly that: it applies to every user and every application, with no
exemption for administrators, and it cannot be turned off in the portal
because it is Microsoft-managed. The sign-in fails with *"You don't have
access to this"*.

That policy does not cover the authorization-code flow, which is why the
browser is the default. `--device-code` is still there for the tenants
that allow it.

## How the tokens work

The token layer is the part worth reading. It follows the design of
[`muss-core`](https://crates.io/crates/muss-core) — the same shape, lifted
into this project rather than depended on, so boomslang stays standalone.

Three ideas do the work:

- **An audience is a type.** A token is minted for one audience and is
  useless to another, so the type says so: a `TokenClient` is bound to one
  audience when it is built and no other audience is reachable from it. The
  delegated Graph token and the app-only Graph token are separate clients,
  backed by separate identities, and neither can borrow the other's token.
- **A token never renders itself.** The value lives in a `Redacted<String>`,
  which prints `[REDACTED]` in both `Debug` and `Display`. Reading it is
  an explicit act, named by the method that performs it, so a call site that
  discloses a secret says so where a reader can see it.
- **The store is a port.** `TokenStore` decides whether a token can be
  served from cache or has to be minted; `TokenCache` keeps one in memory
  and `SessionStore` keeps one on disk, 0600, one entry per identity.

The two credential sources are the delegated source — the browser flow, or
the device-code flow where the tenant allows it — for a signed-in person,
and the client-credentials grant for the application itself. Both implement
the same `CredentialSource` port, so the client never knows which one it
is talking to.

```plaintext
src/
  auth/
    types.rs       audience, tenant, client, scopes, Redacted, TokenIdentity
    source.rs      the CredentialSource port, TokenRequest, AccessToken
    token.rs       the TokenStore port, TokenCache, the audience-bound TokenClient
    session.rs     the file-backed store: refresh token plus one token per identity
    delegated.rs   the delegated source: device code, browser code, and the refresh grant
    authorization_code.rs  the browser sign-in: the loopback listener and the PKCE pair
    app_token.rs   the client-credentials grant
```

### Keys

`?` shows all of these in the app.

| Key | Does |
| --- | --- |
| `Tab` `⇧Tab` | next / previous pane |
| `↑` `↓` `j` `k` | move through chats, or move the cursor over messages |
| `g` `G` `Home` `End` | first / last chat, or oldest / newest message |
| `e` `d` `y` | react to, delete, or quote the message under the cursor |
| `PgUp` `PgDn`, wheel | scroll messages; past the top loads older history |
| `Enter` `i` | write; `Enter` sends, `⌥⏎` / `⇧⏎` / `^J` adds a line |
| `^W` `^U` `⌥←` `⌥→` | delete word, clear, move by word |
| `@` | mention someone in the chat |
| `f` `^F` | search chats |
| `n` | next unread chat |
| `o` | open the newest link on screen |
| `m` | hand the mouse back to the terminal, to select and copy text |
| `T` `E` `z` | theme, motion, density |
| `r` | reload |
| `/` | command palette — themes, motion, density, `/open <id>`, `/call <id>`, `/status`, `/attach`, `/logout`, `/quit` |
| `^P` | jump to a chat |
| `^O` | attach a file to the message |
| `q` `^C` | quit |

The look — palettes, motion, the splash, bubbles, rich text, the editor,
toasts, the key sheet, transitions — and the palette and chat picker all come
from [cornichon](https://github.com/greysquirr3l/cornichon). What is left in
boomslang is what is about Teams.

## Calls, honestly

Graph's call API is an **application-permission** API: creating a call is
documented as unsupported for delegated tokens. So:

```bash
boomslang call <user-id>            # needs a client secret on your app registration
boomslang call --state <call-id>
boomslang call --answer <call-id>
boomslang call --mute <call-id>
boomslang call --terminate <call-id>
```

Two limits are worth knowing before you plan around this:

1. **The app registration needs a client secret** for the call paths, because
   they use the client-credentials grant. The chat and presence paths use
   only the delegated user token and need no secret. `Calls.Initiate.All`
   has to be consented as an application permission as well — see [the
   permissions boomslang needs](#the-permissions-boomslang-needs).
2. **Graph carries signalling, not media.** boomslang can create, answer,
   mute and terminate a call, but the audio needs the Teams media platform,
   which has no Rust SDK. You will see the call move through its states; you
   will not hear it.

For a user-to-user call in a chat, the Teams client uses its own
`chatsvc` backend instead, whose request shapes are not in the macOS bundle
— they live in the web app the app downloads at run time. That surface is
not implemented in boomslang.

## Layout

```plaintext
src/
  main.rs        CLI, event loop, wiring
  lib.rs         the library half: the client itself
  config.rs      config file, scopes, session path
  auth/          the token layer (see above)
  api/           Graph client: chats, channels, files, presence, calls
  teams/         the client façade — the token clients and the API surface
  cache.rs       the local copy of chats and messages
  notify.rs      notifications: the desktop's daemon, or the terminal
  mentions.rs    the people a message names, and the HTML they go out in
  pins.rs        the chats pinned to the top of the list
  images.rs      the pictures in a message, made small enough to draw
  tui/
    app.rs       state: selection, scroll, unread, toasts, outbox, attachments
    ui.rs        the frame: header, panes, status bar, modals
    messages.rs  a Teams conversation as cornichon bubbles
    sidebar.rs   the chat cards and search
    files.rs     the browser that picks the files to attach to a message
    fuzzy.rs     the matching the chat search and the file filter use
    mentions.rs  the picker that turns `@` into a mention
    reactions.rs the picker that chooses a reaction for a message
    status.rs    the picker that sets your own presence and status message
    theme.rs     boomslang's palettes, from cornichon's
    fx.rs        presence and chat-list times
    demo.rs      the made-up workspace behind `boomslang demo`
  cornichon_menu.rs  the cornichon widgets, in one place
examples/
  screenshots.rs renders docs/screenshots/*.svg from the demo workspace
assets/          the logo
docs/            the screenshots the README shows
tests/           integration tests
CHANGELOG.md     what changed, and when
SECURITY.md      how to report a vulnerability
```

## Security

Vulnerabilities are reported privately — see [SECURITY.md](SECURITY.md).

## Licence

boomslang is MIT — the full text is in [LICENSE](LICENSE).
