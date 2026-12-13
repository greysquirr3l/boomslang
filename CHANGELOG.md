# Changelog

Every change worth knowing about is written here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the
versions follow [semantic versioning](https://semver.org/).

## Unreleased

### Added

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

### Fixed

- A rate limit is answered instead of ignored. When Graph says 429, the
  wait it asked for is honoured, and a backoff of our own — five seconds,
  doubling with every refusal in a row, up to five minutes — is used
  when it says nothing. Nothing is asked of the service during the wait,
  and the status bar counts down to the moment it can be asked again.
- The desktop daemon is asked only where there is one. The crate that
  speaks to it offers the call on Unix but not on macOS, so the tree
  did not build there. macOS has no freedesktop daemon to ask, so the
  daemon path is compiled out of it and the terminal is the way out —
  which is what the fallback already did when the daemon refused.

### Changed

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

## 0.1.0

The first release.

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
