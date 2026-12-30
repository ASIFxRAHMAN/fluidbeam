# FluidBeam

Chat with your own devices — fast local file & text transfer between phone
and PC over home Wi-Fi. No cloud, no account.

FluidBeam treats each device like a person in a chat list. Tap a device to
open its thread, where every text, link, file, and folder sent or received
with that device appears as a message — with the same history synced on
phone and PC.

## Status

Early development. Scope and build plan are locked; see
[`docs/Scope-and-Build-Plan-v1.md`](docs/Scope-and-Build-Plan-v1.md).

## Design goals

- **Extremely fast and efficient** — saturate the Wi-Fi link with near-zero
  wasted CPU, RAM, and battery; idle at almost nothing.
- **Local only** — everything stays on the home network. No cloud, no
  account, no telemetry.
- **Chat-style interface** — devices as contacts, transfers as messages,
  history synced between phone and PC.
- **Browse the PC from the phone** — any folder, read-only, download only
  (owner device only).
- **Built online for free** — GitHub Actions builds the Android APK and the
  portable Windows executable; nothing is installed on the development PC.

## Planned architecture

- Rust core engine (discovery, encryption, chunked resumable transfer,
  history sync, speed test)
- Android app: Kotlin + Jetpack Compose
- Windows app: Tauri tray app with a two-pane chat UI
- SQLite local history on each device

## Licence

No licence yet. This repository is public so builds can run on free
GitHub-hosted runners; the code is not currently offered for reuse.
