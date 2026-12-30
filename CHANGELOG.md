# Changelog

Every change worth knowing about is written here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the
versions follow [semantic versioning](https://semver.org/).

## [Unreleased]

## [0.1.2] - 2026-12-30

The interface comes from crates.io, so there is no checkout beside the
tree to make.

### Changed

- cornichon is a crate dependency now, `0.2.1`, rather than a path
  dependency taken from a checkout beside the tree. The checkout was
  there because no cornichon release carried the toolkit yet, and
  cornichon 0.2.1 does: the toast grows to fit what it has to say, and
  the splash's rain draws from Latin glyphs. A fresh clone builds with
  `cargo build` alone, and the release workflow no longer clones a
  sibling repository to get the interface.

## [0.1.1] - 2026-12-30

The first release after the first: the pictures come out as pictures
rather than as a mosaic, the dependencies are moved up, and the
release pipeline no longer takes a published release off the download
page when a tag is moved by hand.

### Changed

- Pictures in a chat are drawn from the average of what each cell
  covers, not a single pixel picked out of it, so they read as a
  blend and not a mosaic. They are drawn in quadrant blocks, four
  pixels to a cell; `[ui] picture_style` can set `half` for the old
  two, or `braille` for eight, in dots.
- The dependencies are moved up. Three of them needed a change in the
  source: `rand` 0.10 moved `fill_bytes` off `RngCore` and onto
  `Rng`. `base64` 0.23 and `sha2` 0.11 came in without one.

### Fixed

- The release pipeline never touches a published release. A tag moved
  by hand points at a commit the pipeline never tagged, and the next
  run found the release for it, published, and edited it back into a
  draft: off the download page, with the notes a maintainer wrote
  replaced by the changelog's. The draft job now asks whether the
  release is a draft, and stops there if it is not.

## [0.1.0] - 2026-12-15

The first release: the whole of it, in one go. Binaries for Linux,
macOS and Windows are attached to the release; the rest builds from
the source.

### Added

- A Microsoft Teams client in the terminal: sign in with your own Azure
  AD application, then a chat list, the messages in each chat,
  presence, and calls — create, answer, mute, unmute and hang up.
- Teams and channels beside the chats: read the threads, start one,
  reply in one.
- The interface: bubbles with rounded corners and tints, rich text with
  quotes, lists, code, links and `@mentions`, quoted replies,
  reactions, files, edits, pins, unread counts, a `NEW` rule, day
  rules, and a picture of the message.
- Six themes — boomslang, synthwave, aurora, ember, daylight and mono
  — and a motion setting that turns the transitions down or off.
- A fuzzy chat search that matches names and members, and a people
  picker for the `@mention` that goes out as a real mention.
- A local cache, so the interface opens with the chats and messages it
  had, and switching chats does not wait for the network.
- `boomslang demo`, a made-up workspace that needs no account and no
  network.
- The checks that run before every push, and a secret scan in CI.
- Files can be attached to a message. `^O` (or `/attach`) opens a
  browser of the files on this machine: the folders and the files
  beside the cursor, a filter that narrows them as you type, and
  `space` to mark several so that they go out together. The files are
  shown under the compose box, and the message you write goes out with
  them — one message carries the words and the files. `⌫` on an empty
  compose box takes the last file off, and the files go when another
  chat is opened, because they belong to the conversation they were
  chosen in. The files are put in the chat's own folder in OneDrive or
  SharePoint, and a file of a name that is already there is renamed
  rather than replacing the one the last message points at. A channel
  is in it too: the files go into the team's SharePoint library, in
  the folder that backs the channel, and a reply in a thread carries
  them with it. That library is behind a permission of its own,
  `Sites.ReadWrite.All`, so a channel needs an administrator's consent
  before a file can go into it; without it the app says which
  permission is missing. The files of a chat live in the person's own
  drive, so a file in a chat needs `Files.ReadWrite`, which a person
  can consent to for themselves, and it is in the code's default scope
  list.

  The body of a message that carries files is HTML, and every file is
  marked in it: Graph reads the marker to know there is a file on the
  message, and refuses a message whose body does not carry one — it
  answers "Body does not contain marker for attachment with Id ...".
  The mark is the id of the file, which is the guid the drive gives
  it, braces and all.

- Your own status can be set from the window. Click the presence at the
  top of the window — the dot beside your name — and a picker opens:
  the states are a list, the line under your name is a box you can type
  in, and `⏎` puts both to Teams. The states are chosen with the arrows
  or with a click, and a click on one sets the status there and then.
  Only what was changed is sent, so opening the picker and closing it
  again changes nothing.

- Your own presence and status message can be set. `boomslang presence
  --set busy` sets the availability — available, busy, inacall,
  presenting, donotdisturb, berightback, away, offline — and
  `boomslang presence --status "heads down"` sets the line under your
  name. `--for 8h` says how long it lasts, and `--clear-status` takes
  the message back. The command palette has the same thing:
  `/status`, `/status busy`, `/status message heads down`. It needs
  the `Presence.ReadWrite` permission, which a person can consent to
  for themselves.
- The theme you choose is remembered. `T` cycles the themes, and the
  one you settle on is kept in the cache file, so the next run starts
  in it instead of the one in the config file.
- The delta query: Graph is asked, in one call, what changed in every
  chat, instead of one call for the chat on screen every few seconds.
  It is an application-only query, so it needs a client secret and
  `Chat.Read.All` as an application permission; without either, each
  chat's page is fetched as before. The cursor is kept in the cache
  file, so the query carries on across restarts.
- The read state goes to Graph. With `ui.sync_read_state` on, a chat that
  has been read here is marked read in Graph too, so the browser, Outlook
  and the phone show it read as well. The endpoint that does it is a beta
  one, so it is off by default.
- Reactions can be given and taken back: `boomslang react <chat-id>
  <message-id> 👍`, and `unreact` for taking one back.
- A message of your own can be deleted and brought back: `boomslang
  delete` and `boomslang undelete`.
- A reply can quote the message it answers: `boomslang quote <chat-id>
  <message-id> "text"`.
- A chat can be started with several people: `boomslang group
  <user-id>…`.
- The search API, for finding people and messages: `boomslang people
  <query>` and `boomslang search <query>`. The person search is only in
  Graph's beta endpoint, so both go there.
- The files of a chat, in and out: `boomslang files <chat-id>
  <message-id>` lists what a message carries, `download` fetches those
  files, and `upload <chat-id> <file>…` puts a file into a chat. The
  download asks the preauthenticated URL Graph hands out, which names
  another host and carries its own ticket, so the person's token does
  not go with it.
- The calendar: `boomslang calendar --days 7` lists the meetings of the
  next few days. The times are asked for in UTC, so they read the same
  wherever they are read.
- The pictures of the people in a chat, drawn in place of their
  initials. It needs `ProfilePhoto.Read.All`, which an administrator
  has to grant, so it is not in the default sign-in: add it to `scopes`
  and sign in again, and the pictures are only looked for when the
  token says the permission is there.
- A log, beside the config and owner-only: `logging.level` says how
  much to write, and `RUST_LOG` overrides it. It is a file and not the
  terminal, because the terminal belongs to the interface.
- A cursor over the messages. `↑` `↓` move it, and the bar down the
  gutter says where it is. `e` opens a picker of reactions, and the
  same reaction again takes it back; `d` asks before deleting a
  message of your own; `y` puts what you write next in reply to the
  message under the cursor.

- CI runs the checks the pre-push hook does: the tests, the doctests, the
  lint profile and the advisories. The lint profile lives in
  `.cargo/config.toml` as `cargo l`, so the hook, CI and the editor all
  run the same one.

- Notifications go to the desktop's own notification daemon as well as
  to the terminal. The daemon is the freedesktop one, so GNOME, KDE
  Plasma, XFCE, Cinnamon and MATE answer to the same call — and so do
  the daemons that window managers use, dunst, mako, swaync and waybar.
  There is nothing to install per desktop.
- `ui.notify_channel` picks where a notification goes: `auto` (the
  daemon when it answers, the terminal otherwise), `terminal`,
  `desktop` or `both`.
- `ui.notify_protocol` picks the escape sequence the terminal is
  asked with: `auto`, `osc9`, `osc777` or `osc99`.
- OSC 777, for the terminals that ignore OSC 9 — the ones built on VTE
  (gnome-terminal, Tilix, Terminator, xfce4-terminal), and Windows
  Terminal, Konsole and rxvt.
- OSC 99, kitty's own protocol, for kitty and foot.
- GNU screen gets the same passthrough wrapping tmux does.
- The files in a message are links. Teams keeps the files in a chat in
  OneDrive or SharePoint, under a folder called \"Microsoft Teams Chat
  Files\", and Graph says where each one lives. The attachment is a
  link: a click on it opens the file in a browser, where the person's
  own session is what signs them in.
- A release pipeline, and the platforms it builds for. A green build on
  `main` tags the version, the release is drafted, the binaries for
  Linux, macOS and Windows are built and uploaded to the draft, and one
  approval from a required reviewer publishes it. Nothing reaches a
  download page on an unattended run.

### Removed

- The pictures of people are off for now. The avatar beside a message
  came out as colour noise instead of a face, because the picture was
  point-sampled rather than scaled down, and there is no way to undo
  that in a four-cell gutter. People in a chat are drawn with their
  initials again, and the app no longer asks Graph for their pictures
  at all, so `ProfilePhoto.Read.All` is not needed. The pictures
  shared in messages are still drawn. The issue that tracks the work
  is [#5](https://github.com/greysquirr3l/boomslang/issues/5).

### Fixed

- Setting your own presence now takes. Graph has two ways of being
  told about a presence — the person's own preferred presence, and the
  presence session an application holds while it runs — and only the
  second one is what the service shows while a client is signed in.
  Setting it now puts both, and the app keeps its session alive while
  it runs, so the state lasts as long as the app is open. The service
  has the last word: when it does not take the state that was asked
  for, the app says which state it is showing rather than reporting a
  change that did not happen.

- The command palette filters again. Its filter was seeded with the "/"
  that opens it, while every command's name was compared without its
  slash, so nothing ever matched: the list came up empty and the
  palette did nothing. The "/" is drawn in front of the query now, and
  the commands are there to be picked.
- The delta refusal says what the service said. The Graph error that
  refused the delta query was thrown away and replaced with a summary of
  it, and the toast cut that summary off, so the reason could not be
  read. The code and the message are kept now — in the toast, in full,
  and in the log.
- A rate limit is answered instead of ignored. When Graph says 429, the
  wait it asked for is honoured, and a backoff of our own — five seconds,
  doubling with every refusal in a row, up to five minutes — is used
  when it says nothing. Nothing is asked of the service during the wait,
  and the status bar counts down to the moment it can be asked again.
- The desktop daemon is asked only where there is one. The crate that
  speaks to it offers the call on Linux alone, so the tree did not build
  on macOS or on Windows. Neither has a freedesktop daemon to ask, so
  the daemon path is compiled out of both and the terminal is the way
  out — which is what the fallback already did when the daemon refused.

### Changed

- The clock comes from jiff, not chrono. chrono is unmaintained
  (RUSTSEC-2026-0543) and no version of it is fixed, so the tree asks
  jiff for the times instead. What is written to disk does not change:
  the same RFC 3339, to the nanosecond, so an existing cache and an
  existing token file still open. The one visible difference is the
  time printed by `boomslang messages`, which now ends in `Z` rather
  than `+00:00`.
- The advisory step in CI is given the token it needs to publish what it
  finds, and the permission to write the check run it publishes it as.
  Without either the step failed on every push.
- A remote session keeps its notifications to the terminal. The bus on
  the machine it is running on belongs to the machine, and nobody is
  watching it.
- The multiplexer wrapping doubles every escape in the sequence rather
  than the one at its head, which the two-chunk kitty sequence needs.
- The presence of everyone in the chat list is not fetched while the
  terminal is in the background. It is the largest of the calls and the
  least worth the quota — it paints the dots beside the names, and
  nobody reads them in a window they are not looking at. Coming back to
  the window fetches them again.

[Unreleased]: https://github.com/greysquirr3l/boomslang/compare/v0.1.2...HEAD
[0.1.2]: https://github.com/greysquirr3l/boomslang/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/greysquirr3l/boomslang/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/greysquirr3l/boomslang/releases/tag/v0.1.0
