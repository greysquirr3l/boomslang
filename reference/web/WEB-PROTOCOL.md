# Protocol map — the Teams web bundle

**DO NOT SHARE — INTERNAL WORKING DOCUMENT.** See [NOTICE.md](../NOTICE.md).

This is the companion to [PROTOCOL.md](../PROTOCOL.md). That document maps the
native app and stops at a wall: *the chatsvc request shapes are not in the
bundle, they live in the JavaScript the app downloads at run time.* This
document is what is on the other side of that wall.

Everything here was recovered from the **Teams web bundle** — the JavaScript
the native shell downloads from `teams.live.com` and runs inside WebView2. The
bundle is not committed. What is committed is an evidence file, one line per
recovered claim, each line naming the asset it came from and the byte offset
inside it.

## How to read a claim

| Label | Means |
|---|---|
| `web bundle xref` | A literal in the downloaded web bundle, at the cited evidence line. |
| `inference` | Read off two or more literals, but the composition itself is not a literal. |
| `public documentation` | Microsoft Learn documents it. |

Citations are `web/evidence.txt:NN` — line numbers in
[evidence.txt](evidence.txt). Check them with:

```bash
python3 ../../Other/reverse/tools/verify_citations.py reference/web/WEB-PROTOCOL.md --root reference
```

Nothing in this document is implemented in boomslang yet. See §7.

---

## 1. Getting the bundle

The native shell is a WebView2 host. The page it loads is
`https://teams.live.com/v2/?skipauthstrap=1` (`string xref`,
`strings/MSTeams.txt:13578`), and that page is the whole client.

The chain from a cold HTTP request to the asset list is four hops:

1. **`GET https://teams.live.com/v2/?skipauthstrap=1`** returns the app
   shell. The version it was serving when this was captured is in a
   `<meta name="containerVer">` tag — `web bundle xref`,
   `web/evidence.txt:72`.
2. The shell preloads its chunks from a single CDN host,
   `tflteams.public.onecdn.static.microsoft`, under
   `teams-modular-packages/hashed-assets/` — `web bundle xref`,
   `web/evidence.txt:73`.
3. **`GET https://teams.live.com/v2/serviceworker.js`** returns the service
   worker, which names one asset: `sw-manifest-<hash>.json` —
   `web bundle xref`, `web/evidence.txt:74`.
4. **`GET .../hashed-assets/sw-manifest-<hash>.json`** is the asset manifest:
   **11,059 entries**, each with a URL, a SHA-256 `integrity`, and the
   platform and environment it applies to.

The manifest is the useful part. It is a complete inventory of the client —
every chunk, every locale file, every worker — with a content hash per entry,
so the bundle can be fetched and checked.

Ten thousand of those assets were fetched and **verified against the
manifest's SHA-256** (789 MB). 697 assets failed the check: their recorded
hash is stale against what the CDN now serves, and all of them are video
player chunks (`oneplayer-chunks/`, `hydra-player/`) that carry no protocol
surface. The remaining ~4% are the locale bundles.

> The bundle is a moving target. `containerVer` changes with every rollout.
> The evidence file below is pinned to the container recorded at line 72.

---

## 2. The chatsvc (CSA) surface

Teams' chat service is called **CSA** — Chat Service Application. The bundle
names it in two places: a host in the environment configuration, and an AAD
audience in the authentication constants.

### 2.1 Host and audience

| Thing | Value | Where |
|---|---|---|
| CSA host | `https://teams.live.com/api/csa` | `web/evidence.txt:3` |
| Legacy CSA host | `https://api.conv.skype.com/` | `web/evidence.txt:4` |
| Token audience | `https://chatsvcagg.teams.microsoft.com` | `web/evidence.txt:1` |
| GCC sovereign audience | `https://chatsvcagg.gcc.teams.microsoft.com` | `web/evidence.txt:2` |

The audience is the important one: **`https://chatsvcagg.teams.microsoft.com`
is the resource a token must be minted for to talk to chatsvc.** It is not
Graph. A Graph token will not work here, and this is the single fact that
decides how a third-party client has to be built.

### 2.2 Paths

The chat service is a REST surface with `v1` paths — `web bundle xref`:

| Path | What |
|---|---|
| `/v1/threads` | Threads (chats and channels) visible to the user — `web/evidence.txt:8` |
| `/v1/threads/{threadId}/properties` | One thread's properties — `web/evidence.txt:8` |
| `/v1/threads/{threadId}/members` | One thread's members — `web/evidence.txt:8` |
| `/v1/users/ME/conversations/ALL/messages` | Messages across all conversations — `web/evidence.txt:7` |
| `/v1/users/ME/conversations/ALL/properties` | Property blob for every conversation — `web/evidence.txt:3` |

### 2.3 Headers

| Header | Where |
|---|---|
| `x-csendpoint` | chatsvc routing header — `web/evidence.txt:5` |
| `x-ms-continuation` | Continuation token, used by the push service — `web/evidence.txt:6` |

### 2.4 Where the host comes from

The host is **not** hard-coded. It is resolved from a **GTM region table** —
a geo-traffic-manager lookup, `regionGtm("chatSvcAggAfd")` —
`web bundle xref`, `web/evidence.txt:42`. The same mechanism resolves the
middle tier, `regionGtm("middleTier")` — `web/evidence.txt:43`.

The service registry itself is a named map: `chatSvcAggAfd`, `eventService`,
`teamsPushServiceAfd`, `groupsServiceV2`, `middleTier`, `unifiedPresence`,
`urlp`, `userProfileService`, and a block of calling entries —
`calling_conversationServiceUrl`, `calling_trouterUrl`,
`calling_registrarUrl` — `web bundle xref`, `web/evidence.txt:40` and
`web/evidence.txt:41`.

This is the same `api.fl.teams.microsoft.com` service-pinning scheme the
native app carries (`strings/MSTeams.txt:4385`), seen from the other side.

---

## 3. Three realtime channels, not one

This is the part that changes the design. Teams does not have one notification
channel. It has three, and they carry different things.

### 3.1 chatsvc long poll

`createEndpoint` on the chat service returns a subscription set; the client
takes `subscriptions[0].longPollUrl` and polls it — `web bundle xref`,
`web/evidence.txt:11`.

The endpoint is created with **two channels**:

| Channel | Where |
|---|---|
| `TrouterPush` | `web/evidence.txt:15` |
| `PushNotification` | `web/evidence.txt:16` |

and a **resource scope** string:

```
Agent,Presence2015,MessageProperties,CustomUserProperties,NotificationStream,SupportsSkipRosterFromThreads
```

— `web bundle xref`, `web/evidence.txt:17`.

That string is the subscription's scope. Note `NotificationStream` and
`Presence2015` in it: the long poll is where **presence** and **message
notifications** arrive.

The poll has a keepalive: an *active URL* is posted back to the service —
`web/evidence.txt:14` — and the poll timeout defaults to **135 seconds** —
`web/evidence.txt:18`.

Two details worth having:

- The endpoint id is normally **fetched from ECS** — namespace `7`, key
  `internaldata/sync_endpoint` — `web bundle xref`,
  `web/evidence.txt:12`. If that lookup fails, the client generates a local
  id instead — `web/evidence.txt:13`.
- `enableSingleChatServiceSubscription` is `false` in this build —
  `web/evidence.txt:9`.

### 3.2 The Teams push service (TPS)

A separate, explicit push channel:

| Thing | Value | Where |
|---|---|---|
| Host | `https://teams.microsoft.com/api/tps` | `web/evidence.txt:20` |
| Host (cloud) | `https://teams.cloud.microsoft/api/tps` | `web/evidence.txt:19` |
| Version | `/api/v1/` | `web/evidence.txt:19` |
| Route | `teams/users/me/metadata/pushupdates`, `POST` | `web/evidence.txt:22` |
| Audience | `https://chatsvcagg.teams.microsoft.com` | `web/evidence.txt:21` |
| Retry budget | 320 s max, 6 exponential retries, 5 total | `web/evidence.txt:23` |

It is the same audience as chatsvc and it uses the `x-ms-continuation`
header to walk a queue. It is the **durable** counterpart to the long poll:
the long poll is the low-latency path, TPS is what you drain when you were
offline.

### 3.3 Trouter — the websocket

Trouter is a **websocket** signalling channel with a registration step.

| Thing | Value | Where |
|---|---|---|
| Client websocket | `wss://go.trouter.teams.microsoft.com/v3/c` | `web/evidence.txt:24` |
| Anonymous websocket | `wss://go.trouter.teams.microsoft.com/v4/a` | `web/evidence.txt:26` |
| Default endpoint | `https://go.trouter.skype.com/v4/a` | `web/evidence.txt:25` |
| Registrar | `https://teams.microsoft.com/registrar/prod/v2/registrations` | `web/evidence.txt:27` |
| Registrar (default) | `https://edge.skype.com/registrar/prod/v2/registrations` | `web/evidence.txt:28` |
| Registration TTL | 604800 s (7 days) | `web/evidence.txt:29` |
| Web registration TTL | 3600 s | `web/evidence.txt:30` |

Mechanics, all `web bundle xref`:

- The client **rewrites** its own configured URL, replacing a trailing
  `/v3/c` with `/v4/a` — `web/evidence.txt:26`.
- It **registers** with the registrar, sending `registrationId`,
  `registrarServiceUrl` and `registrarTtlInSeconds` — `web/evidence.txt:31`.
- The **connection record** carries `connectionId`, `connectedClientId`,
  `domId`, `url`, `c2cUrlBase` and `expirationTsSec` — `web/evidence.txt:36`.
- Auth is `Authorization` plus **`X-Skypetoken`** — `web/evidence.txt:35`.
- The correlation header is **`X-Microsoft-Skype-Message-ID`** —
  `web/evidence.txt:37`.
- Transport is websocket, and it **falls back to long poll**:
  `/v4/c falling back to longpoll` — `web/evidence.txt:33` — via an
  `xhr-polling` transport — `web/evidence.txt:34`.
- The web stack carries an **incoming-call push-notification-handler**
  config: `pnhAppId`, `pnhTemplate`, `pnhContext` — `web/evidence.txt:32`.
- The notification stack is enabled with `enableCallingIntents` —
  `web/evidence.txt:39`.

### 3.4 Summary

| Channel | Transport | Carries | Auth |
|---|---|---|---|
| chatsvc long poll | HTTP long poll | notifications, presence | AAD token for `chatsvcagg` + Skype token |
| TPS | HTTP POST + continuation token | the durable notification queue | AAD token for `chatsvcagg` |
| Trouter | websocket (xhr-polling fallback) | signalling, incl. calls | `Authorization` + `X-Skypetoken`, after registrar registration |

---

## 4. Incoming calls

### 4.1 The notification vocabulary

The bundle carries two parallel enumerations of notification types. Both
include the call family — `web bundle xref`, `web/evidence.txt:52`:

| Type | Value |
|---|---|
| Call | `call` |
| Missed call | `missedCall` |
| Voicemail | `voicemail` |
| Call-or-meetup | `callOrMeetup` |
| Call transfer failed | `callTransferFailed` |
| Skype consumer call | `SkypeConsumerCall` — `web/evidence.txt:53` |

and a second, parallel set keyed on the same words plus `Meetup`, `Bot`,
`Channel`, `OneOnOneChat`, `GroupChat` — `web/evidence.txt:54`.

### 4.2 The incoming-call payload

There is a dedicated builder, `createIncomingCallNotification`, and its
payload object is a single literal — `web bundle xref`,
`web/evidence.txt:55` and `web/evidence.txt:56`. The fields, in the order the
bundle assigns them:

| Field | What it carries |
|---|---|
| `sourceId` | Identifier of the notification itself |
| `teamsCallId` | The call, in Teams' own numbering |
| `callId` | The call id |
| `callerMri` | The caller's identity |
| `user`, `callerNumber` | Display name and, for PSTN, the number |
| `meetupParticipants`, `image` | Roster size and avatar |
| `timeout`, `preventRingTone`, `muteAudio` | Ringer behaviour |
| `audioDeviceLabel`, `audioDeviceId`, `audioApplicationDeviceId` | Which audio device to ring, and the secondary device |
| `headerData`, `ringtoneCallType`, `crossClientScenarioName` | What the banner shows and which ringtone to play |
| `callType`, `isVideoEnabled` | Call classification and whether it carries video (carried in the spread of the call-type data) |
| `isSpam`, `scamSuspected`, `isPstnSpamSuspected` | Trust classification |
| `isAnonymous` | Anonymous PSTN caller |
| `callPhoneLineType`, `calleeAlternateId`, `calleeNumber` | Callee identity and line type |
| `customContext` | Caller-supplied context |
| `isAudioDropInCall` | True for a `huddleGroupCall` conversation — `web/evidence.txt:58` |
| `isAnyCallActive` | Whether another call was already up |
| `trustworthy` | Caller trust |
| `shouldShowPaRedirect`, `transferorEndpointType` | Personal-assistant redirect and call transfer |

The three identifiers that matter for detection are **`teamsCallId`**,
**`callId`** and **`callerMri`**.

Calls are classified: `callType` can be `spamCall` or `scamCall` —
`web/evidence.txt:57`. Audio drop-in calls are marked by
`conversationType === "huddleGroupCall"` — `web/evidence.txt:58`.

### 4.3 A second, simpler signal: the meeting-start notification

Independently of the call notification, the client recognises a
**meeting-start** notification. Its `notificationType` is either
`MeetingStart` or `MeetingStartFromLobby` — `web bundle xref`,
`web/evidence.txt:59` — it arrives on **event id 128** —
`web/evidence.txt:60` — and it carries `threadId`, `callId`, `messageId`,
`groupCallInitiator`, `firstUserToJoinModality` and an `expiration` —
`web/evidence.txt:61`.

### 4.4 The call in the chat data model

The chatsvc data model is a GraphQL-style schema embedded in the bundle, and
the `Message` type carries the call:

| Field | Meaning | Where |
|---|---|---|
| `callId` | The call this message belongs to | `web/evidence.txt:64` |
| `isCallStartedMessage` | This message *is* a call having started | `web/evidence.txt:65` |
| `activityType` | Activity discriminator | `web/evidence.txt:66` |

So a call shows up twice: as a **notification** on the realtime channel, and
as a **message** in the conversation. `isCallStartedMessage` is the flag that
separates "a call started" from "a message about a call".

The `Conversation` type carries a call affordance
(`oneOnOneChatHeaderCallButtonValue`) — `web/evidence.txt:67` — and meeting
information (`meetingInformation`) — `web/evidence.txt:68`.

### 4.5 The client-side handling

- A `CallingNotificationService` exists — `web bundle xref`,
  `web/evidence.txt:62`.
- Its actions include `AcceptIncomingCallWithVideo` — `web/evidence.txt:63`.
- The calling conversation service exposes
  `conv/participants/getParticipant` on `https://api.conv.skype.com/` —
  `web/evidence.txt:44`.

---

## 5. Joining in a browser

This is the part that decides whether "detect a call, then open a browser"
is possible.

### 5.1 The call deep link

**There is one.** It is a plain URL:

```
https://teams.microsoft.com/l/call/0/0?users=<email>&withVideo=true
```

The bundle contains both halves of it.

The **builder** emits `https://${domain}/l/call/0/0?users=…&withVideo=…&source=…`
— `web bundle xref`, `web/evidence.txt:79`. The host is injected at run
time rather than hard-coded, and the same code path can emit a
scheme-qualified form, `${scheme}://${host}/l/call/0/0?…` —
`web/evidence.txt:83`.

The **handler** is in the web app itself. It matches the path
`/l/call/0/0` — `web/evidence.txt:80` — reads `users` as a
comma-separated list of targets and `withVideo` —
`web/evidence.txt:81` — and turns them into `{targets,
requestedModalities: [audio, video]}` — `web/evidence.txt:82`.

The **host** is confirmed by the native app, whose own strings carry the
same deep-link shape for the app scheme:
`msteams://teams.microsoft.com/l/chat/newchat/conversations` —
`string xref`, `strings/MSTeams.txt:14959` — and
`msteams:///l/chat/newchat/conversations` —
`strings/MSTeams.txt:14891`.

So: the web URL is `https://teams.microsoft.com/l/call/0/0?users=…`, and
the native-app URL is `msteams://teams.microsoft.com/l/call/0/0?users=…`.

**The caveat, stated plainly:** this deep link *places* a call to the named
targets. It is not a way to *join* a call somebody else is already in. For
"someone is calling me" it is the wrong mechanism — see §3.3 for the one
that is not.

### 5.2 The meeting embed

- A browser-joinable **meeting** embed URL:
  `https://teams.microsoft.com/convene/meetings?url={joinUrl}&embed=true` —
  `web bundle xref`, `web/evidence.txt:70`.
- A `meetingJoinUrl` field on the `Meeting` type —
  `web/evidence.txt:69`.
- The `msteams:` deep-link scheme is handled by the web app —
  `web/evidence.txt:71`.

### 5.3 What is still missing

- **No way to join an existing one-to-one call from outside the client.**
  `convene/meetings?url=` takes a *meeting* join URL, which only exists
  for scheduled or channel-created meetings. A 1:1 call between two people
  has a `callId` and a `teamsCallId` but no `joinUrl` in the shapes
  recovered above.

So the honest answer to "detect a call and open a browser to do the call" is:

> **Detection: yes, and it is well specified.**
> **Answering an incoming call: not from a URL.** The deep link starts a
> *new* call to someone. Answering one that is already ringing needs the
> signalling stack.

For a 1:1 call, the options are (a) keep using Graph's cloud communications
as boomslang does today — which is a *bot's* call, not a user's call; (b)
implement the Trouter signalling path (§3.3), which is the real thing and
means implementing a signalling stack with no public contract; (c) open the
Teams desktop app via `msteams://teams.microsoft.com/l/call/0/0?users=…`
and let it handle the call; or (d) place a new call to a target from the
browser with `https://teams.microsoft.com/l/call/0/0?users=…`, which needs
no signalling stack at all — only a signed-in browser session.

---

## 6. What is recoverable, and what is not

**Recoverable, with literals:**

- Every chatsvc host, audience, path and header in §2.
- The long-poll protocol shape: create endpoint, take
  `subscriptions[0].longPollUrl`, poll it, keep the active URL alive.
- The TPS push protocol shape, including its continuation-token loop.
- The Trouter websocket shape: register, connect, authenticate, correlate.
- The notification type vocabulary, including the whole call family.
- The incoming-call notification payload, field for field.
- The chatsvc `Message`/`Conversation` data model, including `callId` and
  `isCallStartedMessage`.
- The meeting-start notification, including its event id.

**Not recoverable from the bundle:**

- The **wire body** of a long-poll response and of a TPS push response. The
  client parses them into the schema above, but the server-defined JSON is
  not in the bundle. It would have to be captured live.
- The **Trouter framing** — the envelope, the binary layout, the
  registration response. The websocket client lives in `cmd-trouter-*.js`
  and the media stack in `calling-electron-*.js`
  (`web/evidence.txt:75`), which is the Skype calling SDK, ~1.3 MB of
  signalling and media plumbing. Reading it is possible; reproducing a
  compatible client against it is a project in itself.
- The **media plane** — ICE, DTLS, SRTP, Opus. The web bundle ships the
  Skype calling stack, and the native app ships `libskypert.dylib`, but
  there is no Rust equivalent of the Teams media platform.
- The **answering** half of a call. The deep link in §5.1 starts a new
  call to named targets; joining a call that is already ringing needs the
  Trouter signalling stack (§3.3), whose framing is not published.

---

## 7. What this means for boomslang

boomslang's current call support is **Graph cloud communications**: the
control plane for a call created as an *application*. It is not a user's
call, and it is documented.

The investigation says the native path is:

```
detect  ->  chatsvc long poll (or TPS)  ->  activity type "call"
         ->  callId / teamsCallId / callerMri
```

and that the join step is where it stops for 1:1 calls.

**Recommendation:** keep Graph as the shipped path, and treat the chatsvc
surface as a **documented-but-unimplemented** capability, exactly as
`PROTOCOL.md` §6 treats it today — but now with the actual shapes recorded,
so the decision can be revisited with facts rather than guesses.

If boomslang is ever to answer a real incoming call, the work is:

1. A chatsvc client: mint a token for `https://chatsvcagg.teams.microsoft.com`,
   create an endpoint, long-poll it, and decode the notification stream.
   This is the **detection** half and it is implementable — the shapes are
   known, the bodies would need one live capture to pin down.
2. A Trouter client: register, open the websocket, authenticate with
   `X-Skypetoken`, and speak the framing. This is the **answering** half and
   it is a much larger job.
3. Or: detect the call, and hand off to the desktop app with
   `msteams://teams.microsoft.com/l/call/0/0?users=…` (§5.1) — or, if the
   goal is to *place* a call rather than answer one, open
   `https://teams.microsoft.com/l/call/0/0?users=…` in a browser, which
   needs no signalling stack at all.

That is a materially different project from the chat client boomslang is
today, which is why it is written down rather than started.

---

## Appendix — reproducing this

```bash
# 1. the app shell
curl -sS 'https://teams.live.com/v2/?skipauthstrap=1' -o bootstrap.html

# 2. the service worker names the asset manifest
curl -sS 'https://teams.live.com/v2/serviceworker.js' -o serviceworker.js
#    -> hashed-assets/sw-manifest-<hash>.json

# 3. the manifest: 11,059 assets, each with a SHA-256
curl -sS "$CDN/hashed-assets/sw-manifest-<hash>.json" -o sw-manifest.json

# 4. fetch and verify every asset against the manifest's integrity
python3 fetch_bundle.py sw-manifest.json .

# 5. cut the citable evidence out of the bundle
python3 ../../Other/reverse/tools/extract_web_evidence.py \
  --assets out/teams-web/assets \
  --spec reference/web/spec.tsv \
  --output reference/web/evidence.txt --json
```

The spec at [spec.tsv](spec.tsv) is the list of claims and the literal each
one is found by. It is committed, so the evidence file can be regenerated and
compared. The extraction command and the asset hashes go into
[PROVENANCE.json](../PROVENANCE.json).