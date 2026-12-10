# boomslang

A terminal UI Microsoft Teams client, in Rust.

```
┌ Chats ────────────┐┌ Messages ──────────────────────────────┐
│ @ Ada Lovelace    ││  Ada Lovelace  09:14                  │
│ @ Grace Hopper    ││  the compiler is a lie, the hardware  │
│ # Design          ││  is the truth                        │
│                   ││  Ada Lovelace  09:15                  │
│                   ││  agreed. shipping it now.              │
└───────────────────┘└────────────────────────────────────────┘
┌ Compose (Enter sends, Esc leaves) ──────────────────────────────┐
│ >                                                              │
└──────────────────────────────────────────────────────────────────┘
 2 chats · Available (Available) · ? help  / commands  q quit
```

## What it is

A single binary that signs you in to Microsoft 365 with your own Azure AD
application, then gives you a chat list, the messages in each chat, presence,
and call signalling — in the terminal.

- **Chat** — list chats, read messages, send messages, via Microsoft Graph.
- **Presence** — who is in the chat and what they are doing.
- **Calls** — create, answer, mute, unmute and hang up a call.

The protocol behind it was recovered from the Microsoft Teams macOS app; the
map, with citations, is in [reference/PROTOCOL.md](reference/PROTOCOL.md). The
Teams-native surface the app downloads at run time — chatsvc, the realtime
channels, and incoming calls — is mapped separately in
[reference/web/WEB-PROTOCOL.md](reference/web/WEB-PROTOCOL.md). None of that is
implemented yet; Graph is what boomslang calls.

## Requirements

- Rust stable **1.100.1** or newer (the toolchain is pinned in
  `rust-toolchain.toml`)
- An Azure AD application you can register (below)
- A Microsoft 365 work or school account with Teams

## Build

```bash
cargo build --release
./target/release/boomslang --help
```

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
3. **API permissions → Add a permission → Microsoft Graph → Delegated
   permissions**, and add:

   | Permission | Why |
   |---|---|
   | `User.Read` | who am I |
   | `Chat.Read` | read chats and their messages |
   | `ChatMessage.Send` | send messages |
   | `Presence.Read.All` | presence |

   Leave `Chat.ReadWrite` out unless you widen the client — `Chat.Read`
   plus `ChatMessage.Send` covers everything boomslang does, and the
   narrower consent is easier to grant.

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
scopes = ["offline_access", "openid", "profile", "User.Read", "Chat.Read", "ChatMessage.Send", "Presence.Read.All"]

[graph]
base = "https://graph.microsoft.com/v1.0"

[ui]
poll_seconds = 5
page_size = 50
```

The client secret is only needed for the call paths, which use the
client-credentials grant. It is wrapped so it never reaches a log line, but
the config file is plain text — keep it out of version control.

## Use it

```bash
boomslang login               # browser sign-in; opens a page and waits for you
boomslang login --device-code # the code-and-URL flow instead
boomslang chats               # list chats
boomslang messages <chat-id>  # print a chat's messages
boomslang send <chat-id> "hi"
boomslang presence <user-id> [<user-id>…]
boomslang                     # the TUI
```

The first run asks you to sign in:

```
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

```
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

| Key | Does |
|---|---|
| `Tab` | next pane |
| `↑` `↓` | move through chats |
| `Enter` | jump to compose, or send |
| `Esc` | leave compose |
| `r` | reload |
| `/` | command palette — `/refresh`, `/open <id>`, `/call <id>`, `/logout`, `/quit` |
| `Ctrl+P` | jump to a chat |
| `?` | keyboard shortcuts |
| `q` | quit |

The palette, the chat picker, the shortcut sheet and the spinner come from
[cornichon](https://github.com/greysquirr3l/cornichon), a small ratatui widget
library for exactly these patterns.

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
   only the delegated user token and need no secret.
2. **Graph carries signalling, not media.** boomslang can create, answer,
   mute and terminate a call, but the audio needs the Teams media platform,
   which has no Rust SDK. You will see the call move through its states; you
   will not hear it.

For a user-to-user call in a chat, the Teams client uses its own
`chatsvc` backend instead, whose request shapes are not in the macOS bundle
— they live in the web app the app downloads at run time.
[reference/PROTOCOL.md](reference/PROTOCOL.md#6-what-is-not-in-the-bundle-and-what-that-costs)
says what that costs and what was checked instead.

## Layout

```
src/
  main.rs        CLI, event loop, wiring
  lib.rs         the library half: the client itself
  config.rs      config file, scopes, session path
  auth/          the token layer (see above)
  api/           Graph client: chats, presence, calls
  teams/         the client façade — the token clients and the API surface
  tui/           ratatui state and rendering
  cornichon_menu.rs  the cornichon widgets, in one place
reference/       the recovered protocol map, with citations
```

## The recovered material

[reference/](reference/) holds the protocol map, the route table, the
identities and the evidence they cite. It is a consuming corpus: the material
lives next to the code that depends on it, and every claim cites a line in an
extract that can be checked.

The extracts under `reference/strings/` contain literals from Microsoft's
proprietary application. They are committed so the citations resolve — see
[reference/NOTICE.md](reference/NOTICE.md) before doing anything with this
repository.

## Licence

boomslang is MIT. The recovered material in `reference/` is **not** covered
by that licence; see [reference/NOTICE.md](reference/NOTICE.md).
