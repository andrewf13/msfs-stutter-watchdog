# Stutter Watchdog: context

Read this before changing anything, and update it in the same PR.

## Status

- First version, Dec 2026. Tested on GitHub's Windows machine with a pretend sim (`tools/smoke.ps1`). The Performance Log Users permission was tried there with an ordinary account: refused without it, works with it. **Not yet run with the real sim, or on an AMD or NVIDIA card.** Check these first on a real PC: `AMD` values under Changes, `CAMERA STATE` telling menus from flying, and the graphics memory reading.

## How it fits together

- `core/`: all the thinking, no Windows code. `cargo test` works anywhere.
  - `watch.rs` spots stutters, `diagnose.rs` picks the cause, `advice.rs` puts it in words, `changes.rs` and `compare.rs` handle the history.
- `app/`: the Windows half, a Tauri 2 tray app.
  - `engine.rs` is the main loop. `capture.rs` runs PresentMon, `meter.rs` reads the PC once a second, `simlink.rs` asks the sim if you're flying, `settings.rs` reads settings.
- `site/`: the getting started page. `tools/site.sh` puts it together with the app's own screens and made-up flights in `_site`.
- `ui/`: plain HTML and JavaScript, no build step. Follows the Flight Deck design system: https://claude.ai/artifact/HJ8yYaZ9JwxGEMm4JZ3jkf

## Decisions

- **Rust with Tauri.** The window is destroyed when closed, so only a small program runs during a flight.
- **PresentMon does the frame timing** (Intel, MIT licence, pinned by checksum in `tools/get-presentmon.sh`). Writing our own would be a lot of work for the same numbers.
- **No administrator rights.** Windows lets members of Performance Log Users time frames, so the app asks once to join that group. It takes effect at the next sign-in.
- **It never changes a setting.** It's a watchdog, not a tweaker.
- **A stutter** is a frame that takes more than twice as long as the slower frames just before it, and at least 15 ms longer. The slower frames, not the average, because frame generation makes every second frame almost instant.
- **The first 30 seconds of a flight don't count**, nor do menus or anything over 5 seconds, which is loading.
- **Better or worse** needs 20 minutes of flying each side, a 1.4 times difference, at least one stutter every ten minutes between them, and to be unlikely to be luck.
- **Programs updating themselves are "routine"**: listed, but they don't start a new comparison. Otherwise a browser updating every few days would mean nothing ever collects 20 minutes.
- **Compares one aircraft when it can.** A C152 and an airliner load the PC very differently.
- **AMD's per-game file (`gmdb.blb`) isn't watched.** It's likely to change every time a game runs, though nobody has checked.

## Gotchas

- Frames and PC readings use the same clock (`--qpc_time_ms`), so a late line from PresentMon still lands in the right second.
- PresentMon prints nothing at all if it can't follow frames to the screen, as on GitHub's machines, which have no graphics card. After 20 seconds of silence the engine tries `Depth::Basic`, which times the processor's side only.
- Killing PresentMon leaves Windows recording. `Capture` ends the session properly first.
- `processes.rs` reads a Windows structure by byte offset. `--check` proves it on each build.
- A settings group that can't be read is left out of the snapshot, so it's never mistaken for settings being removed.
- `stutter-watchdog.exe --check report.json [pid]` tries every part once. Ask for that file when something isn't working on someone's PC.

## Building

`build.yml` tests, builds the installer and flies the pretend flight on each PR, and publishes a release from main. `pages.yml` puts `site/` online. To check the Windows code compiles from Linux: `cargo check -p stutter-watchdog --target x86_64-pc-windows-gnu` (needs `mingw-w64`, and `tools/get-presentmon.sh` run once). To redraw the README's pictures: `tools/screens.js`.
