# Personal Chat-Style File Transfer App
## Full Scope + Phased Build Plan — v1.0 (Locked)

**Owner:** Md Asif Rahman Hridoy (Asif)
**Locked:** 30 December 2026
**Route:** Build from scratch (not a fork of Bytween)
**Name:** FluidBeam (locked by Asif, 30 Dec 2026). Repo: `fluidbeam`, Android package: `com.asif.fluidbeam`.
**Status:** Scope locked. No code written yet. Next step is Phase 0 setup checks.

---

## 1. What this app is

A personal, local-network transfer program for Asif's home. Each device appears
as a person/contact in a WhatsApp/Messenger-style chat list. Tapping/clicking a
device opens its chat thread, where every text, link, file, and folder sent or
received with that device appears as a message bubble, in order, with the same
history synced on phone and PC.

It is built for one primary pair — Asif's vivo V23e phone and his desktop PC —
and must be **extremely fast and efficient**: saturate the Wi-Fi link with
near-zero wasted CPU, RAM, and battery, start instantly, and idle at almost
nothing.

No cloud. No account. No internet transfer. No ads. Nothing leaves the home
network.

### 1.1 Home setup it is optimized for

| Item | Detail |
|---|---|
| Asif's phone | vivo V23e (model V2116), Android 13, Helio G96, Wi-Fi 5 |
| Asif's PC | Desktop, Windows 11 Pro, Ryzen 5 5600, 16 GB RAM, NVMe + 2× HDD (C:, D:, L:), Zorin OS dual-boot (later) |
| PC connection | Ethernet cable to router (gigabit) |
| Router | TP-Link Archer C6 v4, Wi-Fi 5 AC1200 (867 Mbps @ 5 GHz, 400 Mbps @ 2.4 GHz), gigabit LAN |
| Sister's phone | POCO (exact model not given; better than Asif's phone) — secondary |
| Father's phone | realme 10 — secondary; father is rarely home |

Transfer path for the primary pair is phone → 5 GHz Wi-Fi → router → gigabit
cable → PC: only one Wi-Fi hop. Realistic ceiling is the phone's Wi-Fi link,
roughly 25–50 MB/s on 5 GHz in the same room, less through walls. The program's
job is to reach that ceiling, not to beat physics.

### 1.2 Priority order

1. **Asif's phone ↔ Asif's PC** — optimized first, zero-friction.
2. Sister's POCO and father's realme 10 — must work, with an Accept prompt,
   but are not the optimization target.
3. Everything else (other platforms, other people, internet) — out of scope.

---

## 2. Locked v1 scope

### 2.1 Interface: devices as chat contacts (Asif's idea)

- Home screen is a chat list. Each paired device is a "person" with name,
  icon/avatar, online/offline dot, last-seen time, last-message preview
  (e.g. "12 photos · 2.4 GB", a file name, or the last text), time, and
  unread badge.
- Tapping/clicking a device opens its chat thread: bubbles (own messages
  right, received left), date separators, search inside the chat, pin
  important messages, long-press/right-click for copy / open / resend / delete.
- Message types in the thread: text, link (with small preview), image
  (thumbnail), video, file card (name, size, type icon), folder card,
  clipboard text, and system events (e.g. "Downloaded movie.mkv from D:\\Movies").
- Transfer progress lives inside the bubble: percentage, current speed, ETA,
  pause/resume/cancel, then status ticks — pending (clock), sending,
  delivered, failed (with retry).
- Composer at the bottom: text box, attach files/folders, paste button.
- PC version mirrors this in two panes (device list left, chat right), like
  WhatsApp Web, with drag-and-drop straight into the conversation.
- **The same chat history is synced on phone and PC** (Asif's decision).
  Deleting a message on one side syncs the deletion to the other.
- If a device is offline, messages/files can still be "sent": they sit in the
  thread as pending and deliver automatically when the device comes online.

### 2.2 Core transfer

- Send files and whole folders (subfolder structure preserved) in both
  directions, any file type, any size limited only by storage.
- **Auto-accept** between Asif's phone and Asif's PC. No Accept prompt on his
  own devices.
- Sister/father devices require tapping Accept before receiving.
- Pause/resume, including resume after Wi-Fi drop, app close, or PC restart —
  only missing pieces are re-sent.
- Queue: multiple sends line up and run in order; pending items survive
  restarts on both sides.
- Integrity verification of every file (BLAKE3); a corrupted transfer is
  detected and repaired/resumed, never silently delivered broken.
- Received files save to a folder Asif chooses per device (default:
  `Downloads\<AppName>` on PC, `Download/<AppName>` on Android). The chat
  bubble points to the saved file; if the file is later moved/deleted outside
  the app, the bubble shows "file moved" with a re-download option.

### 2.3 Text, links, and clipboard (manual, one tap)

- Type or paste text in the chat composer and send it as a message.
- **Share sheet:** from any Android app (Gallery, Chrome, YouTube, Files),
  Share → "Send to PC" sends photos/files/links/text straight into the PC
  chat without opening the app first.
- **Copied text on phone:** Quick Settings tile "Send clipboard to PC" (one
  tap; Android blocks silent background clipboard reading, so the tap is the
  permission), or paste button inside the chat.
- **Copied text on PC:** tray icon / hotkey sends PC clipboard to the phone
  chat and phone clipboard.
- **Links sent to the PC just show in chat for Asif to click** (his decision).
  No auto-open in browser, no auto-copy to clipboard. Click opens in the
  default browser; right-click offers Copy. Video links show a small
  title/thumbnail preview in the bubble.
- Explicit "Send clipboard" actions do place text on the receiving clipboard,
  because that is what the action says.

### 2.4 Browse any PC folder from the phone (read-only)

- From the PC chat, a **Browse PC** button opens a file browser over the
  whole PC: all drives (C:, D:, L:), any folder, no pre-allowed-folder limit
  (Asif's decision).
- **Read-only: browse + download only.** No delete, move, rename, or upload
  into browsed folders from the phone (Asif's decision).
- Only Asif's phone gets full-PC browse access. Sister/father devices never
  get it.
- Lazy loading: only the opened folder is listed (paginated), no whole-drive
  scanning. Sort by name/date/size, filter/search within the current folder,
  show file sizes and dates, basic type icons, image thumbnails on demand.
- Downloads from browsing appear as messages in the PC chat thread, so they
  are findable later in history.
- Hidden/system files hidden by default with a toggle. Folders Windows denies
  access to show a clear "no access" state instead of hanging.

### 2.5 Paste-to-send (kept from research list)

- PC chat: Ctrl+V pastes copied screenshots, images, files, or text as a
  ready-to-send message.
- Phone chat: paste button does the same for clipboard text/images where
  Android allows.
- Copy-received: one action copies a received text/image/file back to the
  system clipboard.

### 2.6 Prevent sleep during transfer (kept from research list)

- While a transfer is active: phone keeps Wi-Fi awake (high-performance
  Wi-Fi lock + foreground service), screen-off transfers keep running, and
  the PC is prevented from sleeping.
- All wake locks release immediately when transfers finish. No battery drain
  at idle.

### 2.7 Space check + duplicate skip (kept from research list)

- Before a transfer starts, the receiver reports free space; if the batch
  does not fit, warn immediately with exact numbers instead of failing at 90%.
- If an identical file (same BLAKE3 hash) already exists at the destination,
  offer Skip / Replace / Keep both, with "apply to all" for batches. Skipping
  duplicates is the default suggestion for photo batches.

### 2.8 Speed test + connection diagnostics

- Built-in speed test between any two paired devices: memory-to-memory
  (network ceiling) and disk-to-disk (real file speed), up and down.
- Shows current Wi-Fi band (5 GHz vs 2.4 GHz) with a clear warning if a phone
  is stuck on slow 2.4 GHz, signal strength, negotiated link rate, and the
  measured MB/s. This is the tool that proves the app saturates the link.

### 2.9 Desktop integration (Windows)

- Tray app: starts with Windows (optional), near-zero idle CPU/RAM, click to
  open chats, right-click menu (open, send clipboard to phone, settings, quit).
- Drag-and-drop files/folders into a chat to send.
- Explorer right-click "Send to phone" (and to sister/father) on files/folders.
- Windows notifications for received items from sister/father and for failed
  transfers; Asif's own phone→PC sends are silent by default (configurable).

### 2.10 Android integration

- Share-sheet target ("Send to PC" / device names) for files, images, text,
  links, including multiple items.
- Quick Settings tile: "Send clipboard to PC".
- Foreground service only during active transfers, with a progress
  notification (pause/cancel actions). No permanent background service.
- Battery-optimization exemption guidance per brand (vivo Funtouch, POCO
  HyperOS/MIUI, realme UI), because these skins aggressively kill background
  apps. One-time setup screens with exact steps per brand.
- Minimum Android version: 11 (covers all three phones safely).

### 2.11 Pairing and trust

- Pair once by QR code (PC shows, phone scans, or reverse). Pairing exchanges
  permanent device keys; after that, devices recognize each other forever with
  no codes, no accounts, no re-pairing.
- Trust levels: **Owner** (Asif's phone + PC: auto-accept, full PC browse)
  and **Family** (sister/father: Accept prompt, no PC browse).
- Any paired device can be renamed, given an icon, or revoked (unpaired)
  from either side. Revoking deletes trust immediately.
- Discovery: automatic on the home network (mDNS), plus instant reconnect to
  last-known IP for paired devices, plus manual IP entry as a fallback if
  discovery is blocked (guest Wi-Fi/client isolation, VPN, subnet quirks).

### 2.12 Security

- All traffic encrypted with fast hardware-accelerated encryption
  (ChaCha20-Poly1305 or AES-GCM; measured cost at Wi-Fi speeds is invisible).
  Encryption is always on; there is no unencrypted mode in v1.
- Mutual authentication by pinned device keys from pairing: an unpaired
  device on the network cannot read, inject, or impersonate.
- Nothing is written to disk from family devices before Accept. Owner devices
  auto-accept only because Asif paired them himself.
- No cloud, no telemetry, no analytics, no third-party servers. The app works
  fully offline on the LAN once installed.


---

## 3. Explicitly out of scope for v1

Removed by Asif during scoping — do not re-add without his say-so:

- Wake PC from phone (Wake-on-LAN)
- Auto photo backup / automatic folder sync
- Family shared folder
- Send to everyone / broadcast
- Clipboard auto-sync (manual one-tap clipboard sending stays)
- Find-my-phone, battery/storage header display
- Home-screen shortcut/widget
- Stream/preview media while browsing PC (download first, then play)
- Search PC files by name across drives (search within current folder stays)
- Phone notification mirroring to PC
- Phone as PC remote (touchpad/keyboard/media control)
- Guest send/receive via browser code/QR without installing
- Browser extension
- Saved Messages self-chat

Also out by design: iPhone/iPad, macOS, Android TV, internet/remote transfer,
share links, cloud storage, user accounts, group chats, voice/video calls,
Play Store / Microsoft Store publishing. Zorin OS (Linux) support is a
possible later phase from the same core, not v1.

---

## 4. Architecture

### 4.1 Stack

| Layer | Choice | Why |
|---|---|---|
| Transfer engine (shared core) | **Rust** | No garbage collector, tiny memory, one codebase for Android + Windows (+ Linux later), direct control of sockets/buffers for maximum speed |
| Android app | **Kotlin + Jetpack Compose**, calling the Rust core via UniFFI/JNI | Native UI performance (120 Hz capable), same stack as Become, full access to share sheet / Quick Settings tile / foreground service |
| Windows app | **Tauri v2** (Rust backend + lightweight web UI) | Reuses the Rust core natively, small installer, tray support, two-pane chat UI is fast to build; engine runs in Rust, UI never blocks transfers |
| Local database | **SQLite** on each device | Chat history, message sync state, transfer resume state, paired devices; single file, zero administration |
| Discovery | mDNS + last-known-IP reconnect + manual IP fallback | Instant for paired devices, robust when discovery is blocked |
| Transport | TCP with custom framing (see 4.3) | Predictable, resumable, saturates Wi-Fi; QUIC is a possible later experiment, not v1 |
| Encryption/auth | Noise Protocol pattern or TLS 1.3 (rustls) with pinned device keys, X25519 + ChaCha20-Poly1305/AES-GCM | Mutual authentication from pairing keys, hardware-fast encryption |
| Hashing | BLAKE3 | Fastest practical hash, parallel, used for integrity + duplicate detection |

Decision note: Tauri's web UI is the one place "extremely efficient" could be
questioned. Mitigation: the engine, database, and networking are pure Rust;
the UI only renders chat bubbles. Idle target is < 80 MB RAM and ~0% CPU with
the window closed to tray. If that target is missed in Phase 4 testing, the
fallback is a native Rust UI (Slint) reusing the same core — the core/UI split
makes that swap possible without touching the engine.

### 4.2 Repository layout (monorepo)

```
<app-name>/
  core/            Rust engine: protocol, crypto, discovery, transfer,
                   browse RPC, history sync, speed test (no UI code)
  android/         Kotlin + Compose app, UniFFI bindings to core
  desktop/         Tauri v2 app (Rust shell + web UI)
  protocol/        Protocol specification document (versioned)
  docs/            Scope (this file), setup guides per phone brand, test logs
```

### 4.3 Transfer protocol design (the speed core)

- **Connection:** one persistent encrypted control connection per paired
  device (chat messages, sync, browse requests, presence), plus data streams
  opened per transfer batch.
- **Chunking:** files split into 4–16 MB chunks (adaptive by file size).
  Receiver keeps a chunk bitmap per in-progress file; resume requests only
  missing chunks.
- **Parallelism:** 1–4 parallel TCP streams per batch, adaptive — more streams
  help many-small-files and lossy Wi-Fi; a single stream is enough for one
  large file on a clean link. Streams are tuned by benchmark, not guesswork.
- **Small-file packing:** many small files are packed into one continuous
  stream with a manifest, avoiding per-file handshake overhead. A folder of
  1,000 photos must not pay 1,000 round trips.
- **Buffers:** large socket buffers (1–4 MB), TCP_NODELAY on the control
  channel, Nagle-friendly bulk data path, zero-copy file sending where the OS
  allows (sendfile / TransmitFile / FileChannel.transferTo equivalents via
  the Rust core's platform layer).
- **Disk:** destination file pre-allocated to full size before writing
  (avoids fragmentation and late "disk full" failures), sequential writes,
  fsync once at completion (configurable), hash verified while receiving —
  not as a second pass.
- **No compression by default.** Photos/videos/archives are already
  compressed; recompressing burns CPU and slows transfers. Optional fast
  compression (zstd level 1) only for clearly compressible types, off by
  default, benchmark-gated.
- **Backpressure and fairness:** bounded memory queues; UI progress updates
  throttled to ~10/second so rendering never steals CPU from the transfer.
- **Presence:** lightweight heartbeat on the control connection; online/
  offline and last-seen in the chat list update within seconds.

### 4.4 Chat history sync design

- Every message has a UUIDv7 ID, sender device ID, timestamp, type, and
  payload/metadata. File messages reference content by BLAKE3 hash + size +
  name; the file bytes live in the save folder, not in the database.
- On connect, devices exchange sync vectors (highest contiguous sequence per
  conversation) and transfer only missing message metadata — kilobytes, never
  whole history.
- Deletions sync as tombstones. Edits are not supported (chat messages are
  immutable; delete + resend instead).
- Pending (offline) messages queue locally with their payloads and deliver in
  order when the peer appears. File payloads for pending sends are referenced
  in place, not copied, until sending starts.
- Clock differences between devices are handled by ordering on
  (sender sequence, timestamp) rather than trusting wall clocks alone.

### 4.5 Browse-PC design

- Read-only RPCs only: list drives, list folder (paginated, sorted), stat
  file, download file/folder. There is no write/delete/rename RPC in the
  protocol at all — read-only is enforced by design, not by a UI toggle.
- Only Owner-trust devices may call browse RPCs; the PC rejects them from
  Family devices at the protocol level.
- Directory listings are streamed/paginated so a folder with 50,000 files
  opens instantly and scrolls smoothly.
- Downloads reuse the normal transfer engine (resume, hash, duplicate check)
  and create a system message in the PC chat thread.

### 4.6 Performance targets (measurable, tested each phase)

| Metric | Target |
|---|---|
| Large-file throughput, phone↔PC, 5 GHz same room | ≥ 90% of measured iperf-style ceiling of the same link |
| CPU during transfer | Phone: no thermal throttling on a 10 GB transfer; PC: < 1 core |
| App cold start (Android) | < 1 s to chat list |
| Idle RAM | Android: no resident service when idle; PC tray: < 80 MB |
| Idle CPU / battery | ~0%; no wake locks, no polling storms (mDNS + heartbeat only) |
| Chat list scroll | 60/120 fps with 10,000+ messages (virtualized list, cached thumbnails) |
| APK / installer size | As small as practical; no bundled runtimes beyond the Rust core |
| Resume correctness | Kill app / drop Wi-Fi / restart PC mid-transfer → resumes, hash-verified, zero corruption |

---

## 5. Phased build plan

Each phase ends with something Asif can run and verify on his real devices.
No phase starts until the previous phase's acceptance checks pass. All code
is written and compiled on Muse's computer (toolchains installed there, not
on Asif's PC — see the zero-install rule in Phase 0); Asif receives finished
portable builds (Windows exe folder + Android APK) and his device testing is
the source of truth each phase.

### Phase 0 — Setup and baseline (no app code, nothing installed on Asif's PC)

**Zero-install rule (Asif, 30 Dec 2026):** Asif recently did a fresh Windows
install to remove unnecessary things and does not want to install or do
anything on his PC for building. He prefers free online systems to do all
building: **GitHub Actions** is the build system (Android APK on a Linux
runner, Windows exe on a Windows runner, finished files downloaded as build
artifacts). Asif chose a **public repo** (30 Dec 2026): standard runners are
free and unlimited on public repositories, so builds never touch his private
Actions allowance or the Oracle hunt pool. Trade-off accepted: code is public;
secrets/signing keys must never be committed (GitHub Secrets only), and device
pairing keys are generated on-device, never in the repo. Muse writes
code and workflow files; GitHub's machines compile. Asif only receives
finished builds:

- **Windows:** a single portable `.exe` in a folder — no installer, no
  registry entries, no services, nothing in Program Files. Delete the folder
  and it is gone. The only unavoidable PC actions are running the exe,
  clicking Allow on the one-time Windows Firewall prompt, and possibly
  SmartScreen "More info → Run anyway" (unsigned personal build). Explorer
  right-click integration and start-with-Windows are optional toggles inside
  the app, off by default, fully removable from the same toggle.
- **Android:** a signed APK he installs on the phone (sideload). No PC
  involvement.

- Set up toolchains on Muse's computer: Rust (done 30 Dec 2026, with
  Windows + Android targets), JDK, Android SDK/NDK, cross-compile proof for a
  portable Windows exe and a hello-world APK.
- Measure the real ceiling later using the app's own built-in speed test
  (Phase 4) — no iperf or other tools installed on Asif's PC. Router check
  (5 GHz SSID, 80 MHz width, AP isolation off) is done in the router admin
  page only if speeds look wrong.
- **Acceptance:** Muse's computer builds a portable Windows exe and an APK;
  Asif runs the exe from a folder and installs the APK, nothing else.

### Phase 1 — Rust core + protocol proof (PC-to-PC / CLI)

- Core crate: pairing keys, encrypted connection, discovery, manifest +
  chunked transfer with resume bitmap, BLAKE3 verification, speed-test mode.
- A small CLI harness to send/receive files between two endpoints and run
  benchmarks (this is a test tool, not the product UI).
- Protocol specification written down and versioned (`protocol/`).
- **Acceptance:** 10 GB file and 1,000-small-files folder transfer correctly;
  kill/restart mid-transfer resumes; throughput ≥ 90% of Phase 0 ceiling on
  wired/localhost tests; corrupted chunk is detected and repaired.

### Phase 2 — Android app: chat shell + send/receive

- Kotlin/Compose app: chat list, device chat thread, composer, attach
  files/folders, progress bubbles, history in SQLite.
- UniFFI bridge to the Rust core; QR pairing with the Phase 1 endpoint/PC
  prototype; share-sheet target; Quick Settings clipboard tile; foreground
  service + wake locks during transfer; brand battery-exemption setup screens.
- **Acceptance:** Asif sends photos/files/text phone→PC and PC→phone from the
  real UI; share-sheet send works from Gallery and Chrome; screen-off
  transfer completes; history persists across app restarts.

### Phase 3 — Windows app: tray + two-pane chat

- Tauri app: tray icon, two-pane chat UI, drag-and-drop into chat,
  paste-to-send (Ctrl+V), Explorer right-click "Send to phone", clipboard
  hotkey, notifications, start-with-Windows option.
- History sync between phone and PC (delta sync, tombstones, pending queue).
- **Acceptance:** identical thread on phone and PC after sends from both
  sides, including offline-queued messages; delete syncs; idle tray RAM/CPU
  within target; right-click send works from Explorer.

### Phase 4 — Browse PC (read-only) + speed test UI

- Browse RPCs in core, phone file-browser UI (drives, folders, pagination,
  sort, in-folder filter, hidden-files toggle), download-to-chat.
- Speed test screen (network ceiling + disk speed, band warning) on phone
  and PC.
- Space check + duplicate skip dialogs wired into all send paths.
- **Acceptance:** browse C:/D:/L: from phone, download a large file and a
  folder with resume; Family device is refused browse at protocol level;
  speed test numbers match Phase 0 baseline method; duplicate photo batch
  skips correctly.

### Phase 5 — Family devices + hardening

- Sister's POCO and father's realme 10 pairing, Accept flow, per-brand
  battery setup, rename/icon/revoke, unread badges, notifications.
- Edge cases: router reboot/IP change, VPN on phone, guest Wi-Fi isolation
  fallback (manual IP), PC sleep during queue, phone storage full, PC disk
  full, very long file names, Unicode/Bengali file names, zero-byte files,
  deeply nested folders.
- Security review pass: unpaired device cannot connect/read/inject; revoked
  device is locked out; browse RPCs unreachable for Family trust.
- **Acceptance:** full test matrix (section 6) passes on all four devices.

### Phase 6 — Polish and daily-driver release

- Visual design pass (chat UI must not look like a generic AI-built app:
  deliberate typography, color, motion; smooth 120 Hz animations).
- App name, icon, versioning; signed release APK (sideload) + Windows
  installer; update procedure documented (manual install over previous).
- Backup/export of chat history database; settings screen (save folders,
  auto-accept rules, notifications, start with Windows, fsync, streams).
- Final benchmark run vs Phase 0 baseline, recorded in test logs.
- **Acceptance:** Asif uses it as his daily phone↔PC tool for a week with no
  fallback to other transfer apps; performance targets in 4.6 met.

### Later (not v1, only if Asif asks)

Zorin/Linux desktop build from the same core; any feature from the
out-of-scope list, one at a time, re-scoped before building.

---

## 6. Test matrix (minimum, every release)

Devices: vivo V23e, POCO, realme 10, Windows PC. Network: Archer C6 v4.

- 1 large file (≥ 5 GB) each direction, 5 GHz same room + through-wall room
- 1,000 small files folder; deeply nested folder; empty folder; zero-byte file
- Bengali/Unicode and very long file names
- Text, link, clipboard tile, paste-to-send image, share-sheet from Gallery/
  Chrome/YouTube
- Offline queue: send with PC off → PC on → auto-deliver; same reverse
- Interruptions: Wi-Fi off/on, app killed, PC restarted, phone screen off,
  battery saver on — resume + hash verify every time
- Browse: each drive, huge folder, no-access folder, download file + folder
- Space-full receiver; duplicate batch (skip/replace/keep both)
- Family Accept flow; revoked device locked out; unpaired device rejected
- Speed test on 5 GHz and 2.4 GHz; confirm 2.4 GHz warning appears
- History sync: sends from both sides, deletions, 10,000-message thread scroll

---

## 7. Risks and honest limits

- **Wi-Fi is the ceiling.** No code beats the Archer C6 v4 + V23e link.
  Through-wall and 2.4 GHz speeds will be far below same-room 5 GHz numbers.
  The speed test exists to make this visible instead of mysterious.
- **OEM battery killers** (Funtouch/HyperOS/realme UI) can still kill
  background work despite foreground service + exemption; Phase 2/5 testing
  on the real phones decides if extra workarounds are needed.
- **Android clipboard rules:** silent background clipboard reading is blocked
  by Android; manual tile/paste triggers are the design, not a bug.
- **Unsigned/sideloaded installs:** personal use means sideloading the APK and
  a Windows installer without a paid code-signing certificate; Windows
  SmartScreen and Android install prompts will warn. Acceptable for personal
  use; documented in setup guides.
- **Full-PC browse is powerful:** anyone holding Asif's unlocked phone could
  download anything from the PC. Mitigations: Owner-only trust, read-only
  protocol, revoke anytime. Asif accepted this trade-off for convenience.
- **Build environment:** Muse writes and compiles everything on its own
  computer; Asif installs no build tools and only runs portable builds.
  Each phase still needs his real-device test feedback before the next
  phase is trustworthy, because his Wi-Fi, phones, and PC are the target.

---

## 8. Open decisions (not blocking Phase 0)

1. App name and icon.
2. Default save folders on PC and phone (defaults proposed in 2.2).
3. Desktop UI confirmation: Tauri first, Slint fallback if idle targets miss.
4. Whether Zorin/Linux build is wanted after v1.
5. Exact POCO model and Android versions on sister/father phones (for the
   test matrix; minimum Android 11 already covers them).

---

## 9. Decision log (how this scope was reached, 30 Dec 2026)

- Researched bytween.app fully: free MIT local transfer, no text/clipboard
  feature, Enterprise private preview. Asif chose to recreate the idea with
  his own features for personal use, extremely fast and efficient.
- Encryption stays on: at his Wi-Fi speeds hardware encryption cost is
  invisible; no unencrypted mode.
- Devices listed by Asif; PC on ethernet confirmed; sister's POCO better than
  his phone; father rarely home → primary pair is Asif's phone ↔ PC.
- Menu round 1: kept text/clipboard, pull/browse PC, speed test; removed
  Wake PC, auto backup, family folder, send-to-everyone, clipboard auto-sync.
- Browse upgraded to any PC folder, read-only browse + download only.
- Interface: Asif's chat-per-device idea; same history synced phone + PC.
- Links to PC: show in chat to click; no auto-open/auto-copy.
- Research round 2 (LocalSend, KDE Connect, Pushbullet, Join, Blip, PairDrop,
  LANDrop): kept paste-to-send, prevent-sleep, space check + duplicate skip;
  the other nine proposals were not kept.
- Route locked: build from scratch, Rust core, this scope + build plan.
