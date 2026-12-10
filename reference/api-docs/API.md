# API reference — the surface boomslang uses

**DO NOT SHARE — INTERNAL WORKING DOCUMENT.**

The machine-readable form is [routes.json](routes.json). This page is the
rendering. Evidence labels follow [../PROTOCOL.md](../PROTOCOL.md).

## Graph — Microsoft Graph v1.0

Base: `https://graph.microsoft.com/v1.0`

| Method | Route | Permission | Purpose | Evidence |
|---|---|---|---|---|
| GET | `/me/chats` | `Chat.ReadBasic`, `Chat.Read`, `Chat.ReadWrite` | List the signed-in user's chats | public documentation |
| GET | `/chats/{chat-id}/messages` | `Chat.Read` | Read a chat's messages | public documentation |
| POST | `/chats/{chat-id}/messages` | `ChatMessage.Send` | Send a chat message | public documentation |
| POST | `/communications/getPresencesByUserId` | `Presence.Read.All` | Presence for up to 650 users | public documentation |
| POST | `/communications/calls` | application only | Place an outgoing call | public documentation |
| GET | `/communications/calls/{call-id}` | application | Call state | public documentation |
| POST | `/communications/calls/{call-id}/answer` | application | Answer a call | public documentation |
| POST | `/communications/calls/{call-id}/mute` | application | Mute yourself | public documentation |
| POST | `/communications/calls/{call-id}/unmute` | application | Unmute yourself | public documentation |
| DELETE | `/communications/calls/{call-id}` | application | Hang up | public documentation |
| GET | `/v1.0/me/photo/$value` | `User.Read` | The signed-in user's photo | string xref (`strings/OneAuth.txt:9918`) |
| GET | `/v1.0/organization?$select=displayName` | `User.Read` | The signed-in organisation | string xref (`strings/OneAuth.txt:9919`) |

## Identity — Azure AD v2

Base: `https://login.microsoftonline.com/{tenant}`

| Method | Route | Purpose | Evidence |
|---|---|---|---|
| POST | `/oauth2/v2.0/devicecode` | Device code sign-in | public documentation; the flow is in the app's SDK at `strings/OneAuth.txt:8781` |
| POST | `/oauth2/v2.0/token` | Token, refresh and device-code-grant exchange | string xref (`strings/OneAuth.txt:11158`) |
| GET | `/oauth2/v2.0/authorize` | Interactive authorisation | string xref (`strings/MSTeams.txt:33660`) |
| GET | `/.well-known/openid-configuration` | Authority metadata | string xref (`strings/OneAuth.txt:8672`) |
| GET | `/odc/v2.1/hrd` on `odc.officeapps.live.com` | Home realm discovery | string xref (`strings/OneAuth.txt:9959`) |

## Teams-native services — recovered, not implemented

| Method | Route | Purpose | Evidence |
|---|---|---|---|
| ANY | `/api/chatsvc/*` | Chat service | string xref (`strings/MSTeams.txt:21260`) |
| ANY | `/api/mt` | Teams core backend | string xref (`strings/MSTeams.txt:23144`) |
| ANY | `/api/apps` | Apps platform | string xref (`strings/MSTeams.txt:23146`) |
| ANY | `/api/csa` | CSA | string xref (`strings/MSTeams.txt:23148`) |
| ANY | `/api/csa-df` | CSA data fabric | string xref (`strings/MSTeams.txt:23150`) |

## Substrate

Base: `https://substrate.office.com`

| Method | Route | Purpose | Evidence |
|---|---|---|---|
| GET | `/search/api/v1/suggestions` | Search suggestions | string xref (`strings/MSTeams.txt:22036`) |
| POST | `/search/api/v1/events` | Search telemetry | string xref (`strings/MSTeams.txt:22037`) |
| POST | `/search/api/v2/init` | Search session init | string xref (`strings/MSTeams.txt:22038`) |
| GET | `/profileb2/v2.0/me/V1Profile` | Substrate profile | string xref (`strings/OneAuth.txt:10560`) |
| GET | `/imageB2/v1.0/me/image/$value` | Substrate image | string xref (`strings/OneAuth.txt:10561`) |

## ECS — configuration service

| Method | Route | Purpose | Evidence |
|---|---|---|---|
| GET | `{host}/config/v1/{namespace}/{id}` | Settings for a namespace | string xref (`strings/OneAuth.txt:8440`) |
| GET | `/config/v1/OneAuth-MSAL/ChangeGates` | Boolean feature gates | string xref (`strings/OneAuth.txt:8566`) |

## Other

| Method | Route | Purpose | Evidence |
|---|---|---|---|
| ANY | `https://teams.live.com/v2/?skipauthstrap=1` | The web client the native shell loads | string xref (`strings/MSTeams.txt:13578`) |
| ANY | `*.pods.officeapps.live.com` | Calling media stack | string xref (`strings/MSTeams.txt:20033`) |
| POST | `https://teams.events.data.microsoft.com/OneCollector/1.0/` | Telemetry | string xref (`strings/MSTeams.txt:20736`) |
