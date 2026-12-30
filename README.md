# Construct

[![License](https://img.shields.io/badge/License-Apache_2.0-blue.svg)](LICENSE)

**Construct is a personal assistant that runs on your computer.**

It is part of [Constructor Fabric](http://www.constructorfabric.com/). The Construct gear of
[Constructor Fabric Gears](https://github.com/constructorfabric/gears-rust) builds a living profile of a
person from the tools they already use. The desktop app has an Electron window you can open and close
and a Rust agent that keeps working in the background. The agent, the
data it collects and the settings stay on your machine. The only service the agent calls is the model you
configure yourself.

> **Status:** early development.

## Download

When a Linux x86_64 `.deb` or an Apple Silicon `.dmg` is available, download it from [GitHub Releases](https://github.com/constructorfabric/construct/releases).
A fork can publish its own releases by listing itself in the `RELEASE_REPOSITORIES` Actions variable
(see [mobile/RELEASING.md](mobile/RELEASING.md)).
`SHA256SUMS` covers the packages included when the release was first published. A package added later may
lack an entry. Check that the file lists your package before using it to verify the download.
Open a terminal in the download directory and install the package.

```bash
sudo apt install ./construct_*.deb
```

For Apple Silicon Macs, get the `.dmg` from GitHub Releases, or the `macos-arm64-dmg` artifact from the
[Desktop release workflow](https://github.com/constructorfabric/construct/actions/workflows/release.yml).
Choose a successful run for a release tag or a reviewed commit on `main`. Check the run's ref and commit
before downloading, then extract the ZIP and follow the [macOS installation steps](#macos-apple-silicon).

For Windows x64, get `Construct-x64-Setup.exe` from GitHub Releases when available.
The same file is in the `windows-x64-setup` artifact from a successful Desktop release workflow
for a release tag or a reviewed commit on `main`. SmartScreen may warn about the unsigned installer.
Open Status in the app to see why the Construct agent is unavailable on Windows.

## What it does today

- **Reads your AI tools.** The agent follows the session logs of Claude Code and Codex, and the chats
  and Cowork sessions the Claude app keeps on a Mac, and turns every prompt and answer into a record,
  within seconds. Their files are only opened for reading; the Claude app's cache is read from a copy
  that is removed after each read. Nothing is read until you agree: on a new install every source is
  off, and once you agree, the sources you chose are read from their last 30 days.
- **Keeps the records on your computer.** On Apple Silicon Macs, the agent stores records in one encrypted profile. Linux uses the local data directory.
- **Runs the Construct gear.** On Linux x86_64 and on macOS (Apple Silicon) the agent starts the Construct gear inside itself, next to an
  embedded PostgreSQL database with pgvector that serves graph storage. Nothing listens beyond your machine:
  the agent socket and the database socket are open to your user only, and the gear's REST interface is on the
  loopback address and needs a token that only your user can read.
- **Builds your profile from what you type.** Every new prompt in Claude Code, Codex or the Claude app goes to the
  Construct gear with the ten turns before it as context, and the gear turns it into facts about you.
  Prompts from before you agreed to collection go out only when you ask for them (see
  [Your profile from past prompts](#your-profile-from-past-prompts)).
- **Keeps working after you close the window.** The installed app registers the agent to start at login, as a
  systemd user service on Linux and a LaunchAgent on macOS.
- **Shows what the agent is doing.** The Status page shows whether the agent is running, its version, its
  process id, the model in use (`not set` until the address, the name and the key are all saved, and again
  after the key is removed) and whether it starts at login. It also shows the database and the Construct gear,
  each `ready`, `starting` or `failed`, with a short reason when it is not ready (for example
  `pgvector is not built for this platform yet` on macOS). While the gear is not ready, the Chat page says that
  the profile is not available, so an answer without facts about you is not taken for a fault of the model.
- **Talks to the model you choose.** The Settings page takes the address, the name and the API key of a model,
  can test the call, and can remove the key. The key is never written to a log or shown in the status. A
  change applies to the next call, with no restart.
- **Chat.** The Chat page streams the model's answers as Markdown, lets you stop an answer, and keeps your
  conversations on your computer. A link in an answer opens in a panel beside the chat (the chat stands on the
  right of the page), with Back, Forward, Reload and a button that opens the page in your system browser; the
  page has its own cookies, apart from the app and the Glasshouse page, and does not save downloads. While the
  chat is a column beside another page, a link opens in the Browser page instead (see
  [The Browser page](#the-browser-page)).
- **The chat beside every page.** The chat is a column on the right of every page (the Browser page, Glasshouse,
  My tracker, Memory, Suggestions, Status and Settings), and the same conversation, with what you have typed, stays
  in it as you move between pages. Drag its left edge (or focus the edge and press the arrow keys) to choose its
  width. The cross in its head closes it, and Ctrl+J (⌘J on a Mac) or the "Ask Construct" bar, or on a page that
  shows a web page the strip on the right, opens it again; the width and whether it is open are kept for the next
  run. The button in its head opens it as the Chat page, and New chat or a chat of Recents does the same. In a window
  narrower than 52 rem there is no room for a column beside a page: an open chat is the page itself, and choosing a
  page gives the page back.

To try the suggestions path on a Mac with the real windows and the real Claude Code chat, and to see the times
and the steps that do not work yet, read [Suggestions on a Mac, end to end](docs/suggestions-on-a-mac.md).

The window follows the light or dark theme of your system.

## Encrypted memory on Apple Silicon Macs

New installations open without an authentication prompt. To require a fingerprint or your Mac
password, turn on **Require Touch ID** in **Settings → Privacy**.
If your memory is already protected, macOS asks you to confirm before turning off the lock.
**Anyone using your signed-in Mac account can open your memory when the lock is off.** Disk encryption
stays on in either case.

Unlock Construct once to open your full profile. On the **Memory** page, use **Work** and **Personal**
to switch between groups without another prompt. These groups share one database, chat history, source
selection and settings. To use your Mac password, select the password option in the macOS dialog.

Use **Lock Construct** at the top of the expanded sidebar or press **⌘⇧L**. In **Settings → Privacy**,
change the lock setting, choose **Lock now**, or set **Auto-lock after** to 1, 5, 10, 30 or 60 minutes.
The default is 10 minutes. Memory also closes when you close the window, quit, lock the screen or put
your Mac to sleep. The lock screen covers the entire app. While locked, the menu bar icon shows
the agent’s status and lets you reopen or quit Construct without showing private details. Quitting
removes the icon. The background agent stays running, but chat, profile processing, backfill,
MCP memory tools and phone sync require unlocked memory. If a file prevents ejection, close
that file and retry locking. Wait for the lock to finish before leaving the Mac.

With **Require Touch ID** off, memory that closed while you were away opens again when you are back.
The screen then also stays on while the first setup reads your sessions, because the setup waits
while memory is closed. Lock the screen yourself if you leave the Mac during a setup.

Choose sources on first use or in Settings. After an open session the running agent can encrypt new
Claude Code, Codex and ChatGPT log records from the sources you enabled while Construct is locked.
It processes them when you next unlock. Restarting the agent pauses collection until the next unlock.
Claude app snapshots, screen capture and model processing also wait for you to unlock.

This development build starts a fresh profile. If the previous development disk is present,
Touch ID protection starts on. Construct leaves the old files in place without importing them.
Files from builds that stored data in plain text remain outside this protection.
See [Encrypted memory](docs/encrypted-memory.md) for storage locations, limits and verification steps.

## Your profile from past prompts

The agent sends every prompt you type after you agree to collection to the Construct gear by itself. The history it
found in the logs of the last 30 days is not sent by itself, because every prompt costs one model call.
`backfill` sends it when you ask, oldest first:

```bash
construct-agent backfill --dry-run     # count the prompts per tool, send nothing
construct-agent backfill --limit 50    # a small first run: the 50 oldest prompts
construct-agent backfill               # everything that is left (--days N changes the 30)
construct-agent status                 # the "facts" part shows the progress
```

The agent remembers which prompts it sent, so a prompt is never sent twice: not by a second `backfill`, not
after a restart or a crash, and not when a prompt is both in the history and new. A prompt goes out with the
turns before it in the same session, cut to the limits of the gear (4,000 characters for the prompt, 16,000 for
the context, the oldest turns first). The agent reads the logs of the tools every 5 seconds. A new prompt then
waits until no other has come for 2 seconds, and at most 10 seconds, so the prompts of a chat synced from the
phone go together: the prompts of one session that wait go in one call, and a new prompt goes before the rest of
a `backfill`. A group whose prompts all have 20 characters or fewer, such as "yes" or "do it", is not sent: it
holds nothing for the profile, and the "facts" part of `status` counts its prompts as `short`. Such a prompt
still goes in the context of the next prompt of its session. A `backfill` stops with its reason in `status` when
the gear refuses it or the model does not answer.
Prompt text is never written to a log or to the status.

The texts the agent reads from your windows (while the screen switch under **Settings > Collection** is on) also go
to the Construct gear, as screen text records: only the lines that are new in a window since it was last read,
gathered per window and sent as one record when you leave the window or after five minutes. Nothing is sent from a
private browser tab, from a window or website you switched off, or from the app's own windows. Switching the screen
off, erasing your data or switching a window off drops what was gathered and not yet sent.

The agent keeps a ledger of the records it sent, with each record's window (application, window title and website,
never the text) and the time. When you switch an app or a website off, or narrow an app to some chats, the gear is
told to forget the records sent from the windows that are no longer allowed, and told once more ten minutes later for
a record that was still waiting there to be processed. A fact the gear learned only from those windows leaves
your profile; a fact that also came from elsewhere, or that you wrote yourself, stays. The ledger is erased with your
data.

A session that nobody typed in, one a script started (`claude -p`, the SDKs, the jobs of other agents), is not kept
in Memory, is not counted in the time of the Time tracker and starts no suggestion: not by `backfill`, not as a live
prompt. The log tells who wrote a prompt, and a session whose prompts all come from scripts is left out; a session whose
prompts have no mark stays, since the agent never guesses. A session in which a person typed even once is kept whole,
the prompts of the scripts before that one and after it included.

## The memory check

`memory-check` asks the running agent to run its committed memory cases on the model you connected (the same
Claude Code or the same address and key). Each case goes through a second agent on a scratch home, so your own
memory, logs and settings are not touched, and the connected model judges the memory it ends with. A run is many
model calls on your own quota, so one runs at a time. It prints a line for each case and each type of entity, and
last the verdict and the tokens used:

```bash
construct-agent memory-check   # exit code 0 only when the verdict is "good enough"
```

The cases are part of the program. No text of a case or of the memory is written to a log.

## The phone endpoint

The agent can listen for phones on your local network (`agent/src/phone`). A phone pairs once with a one-time secret, shown as a QR payload and as an 8-digit
code; after that every byte between the phone and the agent is encrypted, and the agent answers only paired phones.

- **Channel.** TLS 1.3 with one self-signed certificate that the agent makes on its first start and keeps in
  its config directory. The phone trusts that certificate only by the SHA-256 fingerprint in the QR payload,
  not by the address or a name, so a hotspot address or `10.0.2.2` of an Android emulator works. There is no
  plain HTTP, not even for the pairing.

- **Pairing.** The secret is never sent: the phone sends a keyed hash of the certificate it saw, the agent
  answers with a keyed hash of its own, and the agent hands the phone a token. The agent keeps only a hash of
  the token. A secret works once, for five minutes, and three wrong tries close the pairing. The wrong tries of all peers
  count together, so a peer on the network can stop a pairing; the person then opens a new one.

- **Strangers.** A connection that does not prove itself gets no answer: after the TLS handshake, which any peer can make,
  the agent sends nothing and closes it. Only a phone
  that proved itself is told that its protocol version is too old (`update needed`).

- **When it listens.** The agent opens no port before the first pairing. It listens while a pairing is open
  and, once a phone has paired, always (also after a restart) on port 47821, until the last phone is unpaired.
  The app asks through the agent's local protocol: `phone-pairing-open` (answers the QR payload and the
  code), `phone-pairing-status` (whether the offer is still usable), and `phone-pairing-close`.
  `phone-list {"after": null}` gives the first page of phones. Use the returned `next` as `after`
  until it is null. Each row gives an id, a name and the time of pairing. `phone-unpair {"id": "<id>", "ack_only": true}` ends that phone's open channels at once and acknowledges the removal.

To start the endpoint alone, with no database and no Construct host, and get an address and a code to pair
with:

```bash
cargo run -p construct-agent --example phone_pairing -- --host 127.0.0.1
```

It prints `payload` (the text of the QR code, `construct-pair://<address>?v=1&fp=<hex>&s=<hex>`), `address`,
`code`, `fingerprint` and `dir`, then `ready`, and keeps running until it is stopped. `--host` is the address
to put in the payload (the address of this computer's default route by default, which is the hotspot's on a
phone's hotspot; with no default route, or under a VPN that takes all traffic, name it), `--bind` the address to listen on
(`0.0.0.0:0` by default), `--dir` where the certificate and the paired phones are kept (a new temporary
directory by default) and `--minutes` how long the pairing stays open (5 by default). The tests are
`cargo test -p construct-agent --test phone`.

- **What a paired phone copies.** The facts, the chats and the dashboard numbers, with a token for each that
  changes when the part changes. The commands and the format of the items are described in the header of
  `agent/src/phone/sync.rs`.
- **When everything is deleted.** `sync-check` also answers `reset`, a text kept with the paired phones that changes
  each time `memory-erase` runs. A phone that sees a `reset` other than the one it saw last empties itself and keeps the
  new one; a phone that has none yet keeps the current one and empties nothing. While an erasure runs every sync
  command answers the error `erasing`, and the phone asks again later.

To serve made-up facts, chats and numbers instead of the real ones, give the example a file with `--data FILE`
(its shape is in the header of `agent/examples/phone_pairing.rs`). The example reads the file again at every
command, so a test can change it while the program runs. Stop it with Ctrl-C (or `stop` on stdin with `--control`)
and start it again with the same `--dir` and a fixed port in `--bind`, for example `--bind 0.0.0.0:47821`: it keeps its
certificate and its paired phones, so a paired phone connects again to the same address.

## The Browser page

The Browser page is the app's own web browser, and it opens by itself each time the app starts, with the chat in a column
on its right. It has tabs, an address bar, Back, Forward and Reload, a
star that keeps a page as a bookmark, and a button that opens the page in your system browser. A text that is an address
opens at once (`example.com/docs`, `localhost:3000`, `https://…`; only `http` and `https` open), and any other text is
searched for on DuckDuckGo. A tab with no page lists the bookmarks. A page that asks for a new window gets a new tab.

The first tab opens `https://pass.cfabric.org/` when the page is first shown after the app starts. A tab you add (the
plus button) has no page and lists the bookmarks, and a first tab you close stays blank. `CONSTRUCT_BROWSER_URL` in the
environment of the app replaces the start address, and an empty value means a blank first tab. A link that the system
hands to the app before the page is shown takes the first tab instead.

Unlike the Glasshouse page it has none of the restrictions of restricted mode: any site opens, copying, printing and
screenshots work, and it names itself an ordinary browser, never Construct. Its session (cookies and site storage) stays
on disk between runs, apart from the app's, the Glasshouse page's and the link panel's. Like the link panel, it saves no
download (it says so and offers the system browser), gives a page no permission but writing to the clipboard, hands a
site that asks for a client certificate none, and says what a passkey needs when a page waits for one. The bookmarks are
in `browser-bookmarks.json` in the app's data folder. A link of a chat answer opens in the active tab when it has no page
yet, and in a new tab otherwise.

On macOS the app declares the `http` and `https` schemes in its Info.plist, so the system treats it as a web browser: it
is offered for links, and you may choose it under System Settings, Desktop & Dock, Default web browser. The app never
makes itself the default. A link that the system opens with the app opens in the Browser page, in a tab of its own, with
the window up front, whatever page the app was on; on Windows and Linux a link given as an argument of a second launch does
the same. Apple grants its browser entitlement for passkeys only to an app that is a web browser.

### The chat in the Browser page

The chat can read the tabs of the Browser page, take screenshots of them, and click, type, scroll and navigate in them,
with an existing browser tool and none of the app's own: the app opens Chromium's debugging port on `127.0.0.1` (a
random one) and the chat's Claude Code is given the `chrome-devtools-mcp` server for it. It works with the window hidden
or behind another one, and needs no extra system permission. Settings, Model, "Let the chat use the Browser page" is the
switch. It is on by default; the port is opened when the app starts, so a change applies after the app starts again.

Only the chat on Claude Code has the Browser. The chat on My model (the one with an API key) does not yet. The server is
not shipped with the app: `npx` fetches `chrome-devtools-mcp` at its pinned version the first time the chat uses it, so it
needs Node and the network. The agent looks for `npx` on `PATH`, then in `~/.local/bin`, `~/.claude/local`,
`~/.npm-global/bin`, `~/.volta/bin`, `~/.bun/bin`, `/opt/homebrew/bin`, `/usr/local/bin` and `/usr/bin`. Without it the
chat silently has no browser server; the Settings row says so when the app does not find `npx` either.

The port is written in `browser-endpoint.json`, next to the agent's socket (`$TMPDIR/construct/` on macOS,
`$XDG_RUNTIME_DIR/construct/` on Linux; there is no file on Windows, where the agent does not run yet), a file that only
you can read, in a folder that only you can enter. It says the port, the path of the browser on that port and the tab in
front, and goes with the app:

```json
{
  "port": 54321,
  "ws": "/devtools/browser/0a1b2c3d-4e5f-6789-abcd-ef0123456789",
  "active": { "url": "https://example.com/", "title": "Example" }
}
```

`ws` is the second line of Chromium's own `DevToolsActivePort` file in the app's data folder, which is new at each start
of the app: a program that reads the port can ask `http://127.0.0.1:<port>/json/version` and check that its
`webSocketDebuggerUrl` ends with it, to know the port is this app's. `active` is `null` when the tab in front has no page;
its address is cut at 500 characters and its title at 200 (with `...`), and it follows the tab at most a second late.
The file is there once the port answers, which can take a few seconds after the app starts. Where the app opens no port,
on Windows, the Settings page has no such switch. Any other agent that speaks MCP (Claude Code, Codex, OpenCode) is
pointed at the same port with the same entry, once the port is read from that file:

```sh
npx -y chrome-devtools-mcp@1.15.0 --browser-url http://127.0.0.1:<port> --no-usage-statistics --no-performance-crux
```

The `new_page` tool is not supported by the Browser page (open an address in a tab that is there, with `navigate_page`);
the other tools list the tabs, read a page, take a snapshot or a screenshot, and click, fill, press keys and wait.

One security fact: an open debugging port can be reached by any program on this computer, and it controls every page of the
app, its own window included. That is accepted for now; turn the switch off to have no port.

## The Glasshouse page

The Glasshouse page of the app, and of the iPhone and Android apps, opens `https://studio-test.cfabric.org/` with no
address typed. On the Mac, `CONSTRUCT_GLASSHOUSE_URL` in the environment of the app replaces it, and an empty value means no
start address; `CONSTRUCT_GLASSHOUSE_URL=https://… pnpm run make` puts another address into a build. On the phones,
`GLASSHOUSE_START_ADDRESS` (iPhone) and `-PconstructGlasshouseStartAddress` (Android) do the same; see
[mobile/README.md](mobile/README.md).

On the Mac the page is hidden from screenshots and screen sharing, and a release build always hides it: it never reads
the setting below. Copying out of the page, downloads, printing, PDF and developer tools stay blocked in every build.

### Demo build

A demo build lets one Mac setting turn the hiding off, so that the page shows in a screen share. The build says so when it is
made, and the flag is fixed in the package. Make one on a Mac with `CONSTRUCT_DEMO_BUILD=1 pnpm run make`, or run the
`release` workflow by hand (`workflow_dispatch`) with `demo` ticked: it makes a signed `*-demo.dmg` artifact beside the normal
build and publishes nothing. A demo build hides the page until the setting is turned on.

Protection off (the page shows in a screen share):

```bash
defaults write cf.construct.browser GlasshouseAllowsCapture -bool true && osascript -e 'quit app "Construct"' && sleep 2 && open -a "Construct"
```

Protection on again:

```bash
defaults delete cf.construct.browser GlasshouseAllowsCapture; osascript -e 'quit app "Construct"' && sleep 2 && open -a "Construct"
```

The app reads the setting once, when it starts, so it is restarted after each line.

## Chat with your other apps (macOS)

On a Mac the chat can read and use the other apps you have open, with no browser extension. It has five
tools, the same in the chat on your model API and in the chat on Claude Code: `ax_apps` lists the running
apps and their windows, `ax_read` reads the accessibility tree of a window (one element per line, with a ref,
its text and what it can do), and `ax_press`, `ax_type` and `ax_scroll` press an element, set the text of a
field and scroll to an element. They act only through the actions an app offers to accessibility tools: the
agent sends no key or mouse event. Browsers and Electron apps build their tree when they are asked to, so the
first read of one takes about a second.

The tools need the Accessibility grant of macOS, the one the window text of the Apps and websites
collection uses (see [Install from source](#macos-apple-silicon)). With it the chat can read and act in any
app you have open, with no question per action, except the apps you switched off under **Settings >
Collection > Apps and websites**: `ax_apps` leaves them out, and the other tools answer that the app is
switched off and where to switch it on. The switch of a website applies to the window text reads only, not
to these tools. Without the grant every tool answers that Construct has no Accessibility access and where
to give it: the Accessibility row under **Settings > Collection > Apps and websites**, or **System
Settings > Privacy & Security > Accessibility**.
What a tool reads from an app reaches the model between marker lines, as data and not as instructions; the
value of a password field is never read; and a tree that is too long for the model is cut, with a note that
says where and how to read the rest. Only what the two reading tools return is marked: the web tools of the
chat and the Browser page's tools are not, and they can steer `ax_press` and `ax_type`, with no question per
action. `ax_type` sets the whole text of a field, refuses to replace a text longer than a read shows (it can
add to the end of it instead), and says plainly when it cannot check a write, as in a password field. A ref
whose element has changed since the read is refused, and so is a job that waited too long: it is not done
afterwards. Windows (UI Automation) and Linux (AT-SPI) are follow-ups: the tools are not listed there.

On Claude Code the tools reach the model through the agent's socket, which every program of yours can open.
So the socket serves them to the app's own server of the chat alone: a command has to carry a random token
that only that server is started with (it is made when the agent starts), and the tools are served only while
the chat runs on Claude Code. A program that can read the command line or the environment of another one of
yours can read the token too.

## Size and memory

Measured on Linux x86_64 with the release build (`make build`): the agent is one 118 MB file, with the
database inside it. With the database and the gear ready and nothing to do, the agent holds about 57 MB and
PostgreSQL about 35 MB (proportional set size, so shared memory counts once), 92 MB together. The first start,
which creates the database, takes about 100 MB for the agent.

## Where your data lives and who can read it

On Apple Silicon Macs the agent stores memory in an AES-256 encrypted APFS disk image at
`~/.local/share/construct-vaults/profile/memory.sparsebundle` by default. Keep the matching
`memory-<disk UUID>.key` and `profile-id` files alongside it. The key file holds a Secure Enclave
key representation bound to this Mac. Losing access to the Mac or its keys can make the image
permanently unreadable. There is no separate recovery key. The image size and timestamps are visible
on disk. Other programs running as you can access the contents while the volume is mounted.

This protection covers Construct memory. Browser cookies and bookmarks, original files in other tools,
sessions you send to external agents, information already sent to a model or phone, previous backups
and filesystem snapshots have their own storage and privacy settings. Keep FileVault enabled.

On Linux the records, profile and database are user-only plain files under `~/.local/share/construct`
by default. Use operating system disk encryption there. The Windows agent is still unavailable.

## What works on each system

| Part                                                         | Linux x86_64         | macOS (Apple Silicon)    | Windows                                                                |
| ------------------------------------------------------------ | -------------------- | ------------------------ | ---------------------------------------------------------------------- |
| Window, Status, Settings and Chat pages                      | yes                  | yes                      | the window opens; Status says `unknown`, Settings says "not available" |
| Agent socket and `status`                                    | yes                  | yes                      | no: the agent stops with "not implemented on this platform"            |
| Start at login                                               | systemd user service | LaunchAgent              | no: "not implemented on Windows yet"                                   |
| Log readers (Claude Code, Codex), settings, model test, chat | yes                  | yes (no database needed) | no: the agent does not start                                           |
| Embedded PostgreSQL with pgvector                            | yes                  | yes                      | no                                                                     |
| Construct gear                                               | yes                  | yes                      | no                                                                     |
| Encrypted memory                                             | no                   | yes                      | no                                                                     |
| Chat tools for your other apps (Accessibility)               | no                   | yes                      | no                                                                     |

`make smoke` installs the Linux package in a clean Ubuntu 24.04 container and starts it there. Tested on Linux x86_64 (Ubuntu 24.04).

The macOS cells for the database and the Construct gear rest on a manual run on an Apple Silicon Mac (macOS 27.2): the packaged agent reported the database and the gear `ready`, and `create extension vector` with the `<->` operator worked. The integration test that starts PostgreSQL (`agent/tests/database.rs`) runs on Linux only. On macOS, `scripts/test-memory-service-mac.py` starts PostgreSQL on a disposable encrypted disk and checks recovery after a worker crash.

## Build and test

You need Rust (the toolchain in `rust-toolchain.toml` is installed by `rustup`), [pnpm](https://pnpm.io/installation) (it
downloads the Node.js and the pnpm that `app/package.json` names), and
`protoc` with the protobuf headers (Debian and Ubuntu: `protobuf-compiler` and `libprotobuf-dev`; macOS:
`brew install protobuf`). The agent build (`make build`, and so `make package`) also builds pgvector against the
bundled PostgreSQL; for that it needs `curl` and `tar`, and on Linux `make` and `gcc`, on macOS the Xcode command
line tools for `make` and `clang` (`xcode-select --install`). `make test` needs `xvfb-run` for the Electron window, so it runs on Linux. `make smoke` and the Linux package (`pnpm run make`) also need `dpkg` and `fakeroot`.

```bash
make build    # build the agent: target/release/construct-agent
make test     # format check, clippy, agent tests, then the app tests and the Electron test
make lint     # the app's lint, format and type check
make run      # build the agent and start the app in development mode
make package  # package the app with the agent inside
make smoke    # build the .deb, install it in a clean Ubuntu 24.04 container and start it (needs Docker)
```

`make help` lists the targets. `make test` runs the Electron test under a virtual display; it opens the
window, takes a screenshot of each page in both themes and fails on any content security policy violation.
`make smoke` checks that the installed agent answers `status` with `running` and that the app is still alive
after 15 seconds.

The Electron tests (Playwright, `app/tests`) use temporary homes and sockets. On macOS the shared
fixture uses Cargo to build a test-only worker with a disposable profile. Tests of the lock screen
use a stand-in for the supervisor so they never request a fingerprint or a password.
The Playwright config sets `CONSTRUCT_TEST_RUN=1`, and in such a run the app refuses to
register the agent as a login service unless the folder that holds the service file (on a Mac `HOME`, on Linux the
systemd user folder) and the service tool (`launchctl` on a Mac, `systemctl` on Linux) are inside the temporary
directory. The test that makes the app register the agent (`app/tests/register-agent.spec.ts`) gives it a private
`HOME` and a stand-in service tool; a new test that sets `CONSTRUCT_AGENT_REGISTER=1` must do the same, with
`makeSandbox` there as the example. A test run has no menu bar icon either: the icon reads
the settings on its own, which the tests that count the window's reads would see. The test that lets the agent run on after the app quits needs a stand-in
`systemctl` that starts it, so it is skipped on a Mac.

## Install from source

Build the app from source when a [download](#download) is unavailable for your system or you need a specific
revision. First install the tools from [Build and test](#build-and-test), then follow the steps for your system.
All commands run in the root of this repository.

### Linux (Ubuntu and Debian, x86_64)

```bash
make build app-deps
(cd app && pnpm run make)
sudo apt install ./app/out/make/deb/x64/*.deb
```

Start **Construct** from your application menu, or run `construct-browser`. The installed app
registers the agent to start at login. `make smoke` builds the package and installs it in a clean container.

### macOS (Apple Silicon)

To build the disk image locally, run the following commands.

```bash
make build app-deps
(cd app && pnpm run make)
```

Electron Forge writes the disk image to `app/out/make/dmg/arm64/`. A disk image built this way, or
by a pull request, uses an ad hoc signature and ships without notarization. The disk image of a release
(a `v*` tag, or a manual run of the Desktop release workflow) is signed with the team's Developer ID
certificate and notarized when the `release` environment holds the signing secrets. Without them the release
ships the ad hoc image. Only a build signed with the team's provisioning profile can use Touch ID passkeys in the
web panel; [Passkeys on macOS](docs/passkeys-on-macos.md) says what the team has to set up for that.

Install with one script, for the first install and for every update. Run it only for a release of this
repository or a disk image built from a reviewed commit: it clears the quarantine of the copy it installs, so
the Gatekeeper exception (**Open Anyway**) is not needed. Downloading a release needs the GitHub CLI (`gh`),
signed in.

```bash
scripts/install-mac.sh                                    # the newest snapshot release
scripts/install-mac.sh --tag snapshot-<commit>            # a given release
scripts/install-mac.sh app/out/make/dmg/arm64/*.dmg       # a disk image on this Mac, nothing is downloaded
```

The script does the following, in this order, and stops at the first step that fails.

1. It refuses to go on while a setup run is going (the Status page shows it), because restarting the agent
   cancels that run. `--force` installs anyway.
1. It downloads the disk image of the release and checks it against the SHA-256 that the release lists.
1. It copies the app beside **Applications** and removes the quarantine from the copy.
1. For an ad hoc build, it signs the agent and the app with the requirements
   `designated => identifier "cf.construct.agent"` and `designated => identifier "cf.construct.browser"`, and keeps
   their entitlements. The build signs them so already, and the script then leaves them as they are. A build
   signed with a Developer ID is left as it is: its requirement names the team.
1. It checks the signature of the copy, and that the agent in it is the agent of the disk image.
1. It quits the app, stops the agent and installs `/Applications/Construct.app`. On upgrade it removes
   the previous `Construct Browser.app` after checking the bundle identifier. Construct reuses the existing
   desktop profile for bookmarks and settings. The encrypted memory stays in place. When the new agent starts, it
   points a `construct` memory server of Claude Code, the Claude app or Codex that still starts the removed app's
   agent at itself; restart those tools afterwards. In Claude Code and Codex, an entry with arguments, variables or
   settings of your own is left as it is. Settings that `claude mcp get` or `codex mcp get` does not show, such as
   per-tool approvals, are lost when an entry is connected again. In the Claude app, only the program and the
   runtime directory of the entry change.
1. It starts the app, waits for the agent of the new app to report `running`, and prints the permissions the
   agent reports. `--no-open` skips this step. The script ends with the two requirements of the installed app.

On first launch, the app registers the agent in `~/Library/LaunchAgents/cf.construct.agent.plist`. The Status
page shows `running` once the agent starts.

Opening memory starts the database and Construct gear. The Apple Silicon agent bundles pgvector.
If pgvector is unavailable in a build, the database on the
Status page shows `failed` with the reason `pgvector is not built for this platform yet`.

The app declares why it sends Apple Events (`NSAppleEventsUsageDescription` in its `Info.plist`), which macOS needs
before it asks you to let the agent read the tab of your browser.

To grant Accessibility access, open **System Settings > Privacy & Security > Accessibility**, click **+**,
choose `/Applications/Construct.app/Contents/Resources/construct-agent` and turn it on.
macOS keeps the grants of Accessibility and Automation under the requirement of the agent, and the keychain
entry "Construct Safe Storage" under the requirement of the app. An ad hoc signature without them holds
the hash of that one build, so every update lost the grants (the switch in System Settings stays on, and the
Status page shows the permission as missing) and asked for the login password again. Installing with the script
gives both the same requirement from build to build, so there is no need to remove or add the entry in
System Settings. The entry that an older build made trusts only the hashes of older builds, so the first start of
the app with the new requirement asks for the login password once: choose **Always Allow**, and the updates
after it do not ask again.

### Windows

To start the window in development mode, install [pnpm](https://pnpm.io/installation) and run in PowerShell:

```powershell
cd app
pnpm install
pnpm exec install-electron
pnpm start
```

## Contributing and license

Contribution rules and how to report a security issue are in the
[Constructor Fabric governance repository](https://github.com/constructorfabric/governance), starting with
[CONTRIBUTING.md](https://github.com/constructorfabric/governance/blob/main/CONTRIBUTING.md). Commits are
signed off, as the [DCO](https://github.com/constructorfabric/governance/blob/main/DCO.md) asks.

Construct is licensed under the Apache License 2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
