# Protocol map — Microsoft Teams for macOS

**DO NOT SHARE — INTERNAL WORKING DOCUMENT.** See [NOTICE.md](NOTICE.md).

This is the map of what `Microsoft Teams.app` (build 26304.1206.5384.1209,
`com.microsoft.teams2`, arm64) actually says, recovered from the bundle and
from public documentation. It is the evidence behind boomslang's API layer.

The analysed build is identified in [bundle/identity.json](bundle/identity.json)
by name and SHA-256. The bundle itself is not committed.

## How to read a claim

Every claim below carries an evidence label. The labels are the same three the
bench uses, and they mean what they mean:

| Label | Means |
|---|---|
| `string xref` | A literal in the analysed binary, at the cited line. |
| `public documentation` | Microsoft Learn documents it. |
| `public third-party research` | A third party documents it. Not verified here. |

Citations are `path:line` into the extracts in [strings/](strings/). Those
extracts have the same line numbers as the full `strings` dumps they came
from, so a citation resolves whether you read the extract or regenerate the
whole dump. Run:

```bash
python3 ../../Other/reverse/tools/verify_citations.py reference/PROTOCOL.md --root reference
```

## 1. The shape of the client

Microsoft Teams for macOS is **not** the client. It is a native shell around a
WebView.

- The shell is `MSTeams` (29 MB, C++ with libc++). It hosts a WebView2 and
  loads the web client from `https://teams.live.com/v2/?skipauthstrap=1`
  — `string xref`, `strings/MSTeams.txt:13578`. The `skipauthstrap`
  parameter is the shell telling the web app *I have already signed in*; the
  same URL is hard-coded against the commercial host at
  `strings/MSTeams.txt:18409`.
- Sign-in is native. The shell links `OneAuth.framework`, Microsoft's identity
  SDK, and calls it in-process.
- Media is native. `libskypert.dylib` and the pod hosts under
  `*.pods.officeapps.live.com` (`strings/MSTeams.txt:20033`) carry calls.
- **The chat protocol is not in the bundle.** It lives in the JavaScript the
  shell downloads at run time. That JavaScript has since been recovered —
  see [web/WEB-PROTOCOL.md](web/WEB-PROTOCOL.md).

That last point decides the shape of boomslang. The chat surface boomslang
uses is **Microsoft Graph**, which is documented; the Teams-native services
(`chatsvc` and friends) are *named* by the shell, but their request shapes
are not recoverable from the bundle alone. They have since been recovered
from the web bundle — [web/WEB-PROTOCOL.md](web/WEB-PROTOCOL.md) — and are
recorded there. Section 6 says what that means in practice.

## 2. Authentication

### 2.1 The identity SDK

`OneAuth.framework` is the Microsoft Account Library plus MSAL for
Objective-C. It contains:

| Thing | Where |
|---|---|
| Authority fallback list and the sovereign matrix | `strings/OneAuth.txt:8399`, `strings/OneAuth.txt:8401` |
| The AAD broker plugin scheme | `strings/OneAuth.txt:8662` |
| The primary-refresh-token (PRT) resource | `strings/OneAuth.txt:8663` |
| The device-code flow controller | `strings/OneAuth.txt:8781`, `strings/OneAuth.txt:12012` |
| The scope set OneAuth adds by itself | `strings/OneAuth.txt:12405` |
| Token and refresh endpoints | `strings/OneAuth.txt:11158` |
| OIDC metadata discovery | `strings/OneAuth.txt:8672` |
| Home realm discovery | `strings/OneAuth.txt:9959` |
| The Graph calls the app itself makes | `strings/OneAuth.txt:9918`, `strings/OneAuth.txt:9919` |
| The Substrate profile and image calls | `strings/OneAuth.txt:10560`, `strings/OneAuth.txt:10561` |

### 2.2 Authorities and sovereignty

The commercial authority is `https://login.microsoftonline.com/{tenant}`
(`strings/OneAuth.txt:8401`). The sovereign clouds are a first-class part of
the build, not an afterthought — `string xref`:

| Cloud | Authority | Graph |
|---|---|---|
| Commercial | `login.microsoftonline.com/common` (`strings/OneAuth.txt:8401`) | `graph.microsoft.com` (`strings/OneAuth.txt:8388`) |
| US Government | `login.microsoftonline.us/common` (`strings/OneAuth.txt:8407`) | `graph.microsoft.us` (`strings/OneAuth.txt:8408`) |
| China | `login.partner.microsoftonline.cn/common` | `microsoftgraph.chinacloudapi.cn` |
| Germany | `login.sovcloud-identity.de/common` | `graph.svc.sovcloud.de` (`strings/OneAuth.txt:8418`) |
| France | `login.sovcloud-identity.fr/common` (`strings/OneAuth.txt:8412`) | `graph.svc.sovcloud.fr` |

Which authority owns an account is resolved by **home realm discovery**:
`GET /odc/v2.1/hrd` on `odc.officeapps.live.com`, with a v3 variant
(`strings/OneAuth.txt:9959`, `strings/OneAuth.txt:9961`). The commercial
shell also recognises the legacy personal-account endpoints
`login.live.com/oauth20_authorize.srf` and
`login.microsoftonline.com/common/oauth2/nativeclient`
(`strings/MSTeams.txt:33661`, `strings/MSTeams.txt:26206`).

### 2.3 Client identities in the bundle

The shell registers itself with Azure AD using a redirect URI and two
application ids:

| Value | Where |
|---|---|
| `msauth.com.microsoft.teams2://auth` | `strings/MSTeams.txt:4381` |
| `1fec8e78-bce4-4aaf-ab1b-5451cc387264` | `strings/MSTeams.txt:4380` |
| `8ec6bc83-69c8-4392-8f08-b3c986009232` | `strings/MSTeams.txt:4383` |
| `https://api.spaces.skype.com` | `strings/MSTeams.txt:4382` |
| `https://teams.microsoft.com` | `strings/MSTeams.txt:4384` |

These are Microsoft first-party registrations, shipped inside Microsoft's own
application. **boomslang does not use them.** It uses an application id you
register yourself, so your tenant's consent screen names your app and nobody
else's.

### 2.4 What the app trusts, host by host

The shell carries a download allowlist that says, for each host, how the
request authenticates: `none`, `cae` (continuous access evaluation) or
`aad` — `string xref`, `strings/MSTeams.txt:20683`. The interesting
entries:

- `graph.microsoft.com`, `graph.microsoft.us`, `dod-graph.microsoft.us`,
  `microsoftgraph.chinacloudapi.cn`, `graph.svc.sovcloud.*` → **`aad`**
- `*.asyncgw.teams.microsoft.com`, `*.asm.skype.com`, `storage.asm.skype.com` → **`cae`**
- `*.statics.teams.cdn.office.net`, `*.teams.microsoft.us` → **`none`**

So the Graph surface is the one the app authenticates with an ordinary AAD
bearer token — which is exactly the surface boomslang uses.

## 3. The service map

### 3.1 Teams-native services

Named by the shell, in its network-diagnostic rules and its outage tooling:

| Service | Route | Where |
|---|---|---|
| Chat service | `/api/chatsvc/*` | `strings/MSTeams.txt:21260`, `strings/MSTeams.txt:23152` |
| MT | `/api/mt` | `strings/MSTeams.txt:23144` |
| Apps platform | `/api/apps` | `strings/MSTeams.txt:23146` |
| CSA | `/api/csa` | `strings/MSTeams.txt:23148` |
| CSA-DF | `/api/csa-df` | `strings/MSTeams.txt:23150` |

The shell also carries wildcard trust rules for these host families:
`teams=*teams.*` (`strings/MSTeams.txt:21261`) and
`auth=*login.microsoft*` (`strings/MSTeams.txt:21262`).

A certificate-pinning rule is present for the front-end load balancer:
`service::api.fl.teams.microsoft.com::MBI_SSL`
(`strings/MSTeams.txt:4385`). boomslang does not pin.

### 3.2 Substrate

Substrate is the profile/search backend behind Office identities:

| Route | Where |
|---|---|
| `/search/api/v1/suggestions` | `strings/MSTeams.txt:22036` |
| `/search/api/v1/events` | `strings/MSTeams.txt:22037` |
| `/search/api/v2/init` | `strings/MSTeams.txt:22038` |
| `/profileb2/v2.0/me/V1Profile` | `strings/OneAuth.txt:10560` |
| `/imageB2/v1.0/me/image/$value` | `strings/OneAuth.txt:10561` |
| Scope `https://substrate.office.com/.default` | `strings/OneAuth.txt:10558` |

### 3.3 ECS — the configuration service

The most precisely recoverable protocol in the bundle. ECS is the
"experimentation and configuration service": it serves feature flags and
settings, per namespace, per ring, with ETag caching.

The request shape — `string xref`:

| Piece | Value | Where |
|---|---|---|
| URL template | `{}/config/v1/{namespace}/{}` | `strings/OneAuth.txt:8440` |
| Query string | `ecs_client_library_name=…,ecs_client_app_name=…,ecs_client_version=…` | `strings/OneAuth.txt:8444` |
| Change gates | `/OneAuth-MSAL/ChangeGates` | `strings/OneAuth.txt:8566` |
| Request headers | `ApplicationID`, `OneAuthVersion`, `X-ECS-Client-Last-Telemetry-Events`, `If-None-Match` | `strings/OneAuth.txt:8441` |
| Response headers | `Expires`, `ETag` | `strings/OneAuth.txt:8438` |

The hosts, commercial and sovereign — `string xref`,
`strings/MSTeams.txt:34951`:

```
https://config.teams.microsoft.com/config/v1/
https://config.ecs.dod.teams.microsoft.us/config/v1/
https://config.ecs.gov.teams.microsoft.us/config/v1/
https://mooncake.config.teams.microsoft.com/config/v1/
https://config.ecs.teams.eaglex.ic.gov/config/v1/
https://config.ecs.teams.microsoft.scloud/config/v1/
https://c2s.config.ecs.svc.sovcloud.fr/config/v1/
https://c2s.config.ecs.svc.sovcloud.de/config/v1/
```

The *values* ECS serves are the app's feature flags. Recovered examples:
`ariaTenantToken` (`strings/MSTeams.txt:20119`),
`enablePrivacyGuard` (`strings/MSTeams.txt:20769`), and a family of
per-cloud tenant-token settings (`strings/MSTeams.txt:20753`).

The shipped `ecs_settings_editor.html` in the app's Resources confirms the
model from the user's side: it edits values per **namespace** and per
**ring**, and posts overrides.

### 3.4 Media, telemetry, trust

- **Media**: one pod host per region under `*.pods.officeapps.live.com`
  (`strings/MSTeams.txt:20033`).
- **Telemetry**: OneCollector at
  `https://teams.events.data.microsoft.com/OneCollector/1.0/`
  (`strings/MSTeams.txt:20736`), with per-cloud collectors at
  `mobile.events.data.microsoft.com`, `eu-teams.events.data.microsoft.com`
  and others.
- **Client telemetry header**: `x-ms-clitelem`, versioned, parsed by OneAuth
  (`strings/OneAuth.txt:12147`, `strings/OneAuth.txt:12177`).
- **Trusted domains**: a suffix allowlist covering `teams.microsoft`,
  `substrate`, `trouter.teams`, `ic3.teams`, `skype.com`,
  `login.microsoftonline`, `microsoft365` and others
  (`strings/MSTeams.txt:20889`).

## 4. The Graph surface boomslang uses

Documented by Microsoft (`public documentation`); the route table with
permissions is in [api-docs/routes.json](api-docs/routes.json) and
[api-docs/API.md](api-docs/API.md).

| Operation | Route | Least-privileged delegated permission |
|---|---|---|
| List chats | `GET /me/chats` | `Chat.ReadBasic` |
| List messages | `GET /chats/{chat-id}/messages` | `Chat.Read` |
| Send a message | `POST /chats/{chat-id}/messages` | `ChatMessage.Send` |
| Presence | `POST /communications/getPresencesByUserId` | `Presence.Read.All` |
| Place a call | `POST /communications/calls` | *application only* (`Calls.Initiate.All`) |

Two things about the call API are worth stating plainly, because they shape
the code:

1. **Creating a call is an application-permission API.** The delegated form is
   documented as "Not supported". A user token cannot place a call through
   Graph. boomslang therefore takes an app-only token (client credentials)
   for the call paths, and keeps the user token for everything else.
2. **Graph carries signalling, not media.** Media needs the Teams media
   platform, which has no Rust SDK. boomslang can create, answer, mute and
   terminate a call; it cannot carry the audio.

## 5. Authentication flow boomslang implements

Device code (RFC 8628) against Azure AD v2, because a terminal has no browser
to redirect into:

```
POST {authority}/oauth2/v2.0/devicecode      -> user_code, verification_uri, interval
POST {authority}/oauth2/v2.0/token            -> access_token, refresh_token
     grant_type=urn:ietf:params:oauth:grant-type:device_code
```

Poll at the interval the service asks for; `authorization_pending` means keep
waiting, `slow_down` means back off. The refresh token is cached at 0600 and
exchanged for a new access token when it is within a minute of expiry.

boomslang adds `openid`, `offline_access` and `profile` the way OneAuth
does (`strings/OneAuth.txt:12405`), and requests the least-privileged Graph
set on top: `User.Read`, `Chat.Read`, `ChatMessage.Send`,
`Presence.Read.All`. It deliberately does **not** request
`Chat.ReadWrite`; `Chat.Read` covers reading and `ChatMessage.Send` covers
sending, so the consent screen stays narrow.

## 6. What is not in the bundle, and what that costs

This is the section that keeps the rest honest.

- **The chatsvc request shapes were not in the bundle, and are still not
  implemented.** The shell names `/api/chatsvc/*` and its outage tooling
  knows the host, but the routes, methods and bodies live in the JavaScript
  bundle the shell downloads from `teams.live.com`. They have since been
  recovered from that bundle and written down in
  [web/WEB-PROTOCOL.md](web/WEB-PROTOCOL.md), with the recovery documented
  and hashed in [web/assets.json](web/assets.json). boomslang does not call
  them yet: where a chat-service equivalent exists in Graph, boomslang uses
  Graph.
- **Public research on the chat service** exists — third-party projects
  describe `https://teams.cloud.microsoft/api/chatsvc/<region>/v1` and a
  chat aggregator at `chatsvcagg.teams.microsoft.com`
  (`public third-party research`). It is **not** verified here and boomslang
  does not call it. The note exists so the next person does not have to
  rediscover it. The recovered bundle partly contradicts it: the current
  client does not use `/api/chatsvc/<region>/v1` at all, but
  `https://teams.live.com/api/csa` for chat and
  `https://teams.microsoft.com/api/tps` for push
  ([web/WEB-PROTOCOL.md](web/WEB-PROTOCOL.md) §2).
- **Presence through chatsvc** is likewise undocumented. boomslang uses the
  documented `getPresencesByUserId`.
- **Media** is out of reach without the Teams media platform.

## 7. Reproducing this

The extracts in [strings/](strings/) were produced from `strings -a -n 6` runs
over the binaries named in [bundle/identity.json](bundle/identity.json), then
filtered with the bench's `extract_evidence.py`, which preserves line numbers
so citations keep resolving. The commands and the SHA-256 of every input are
in [PROVENANCE.json](PROVENANCE.json).
