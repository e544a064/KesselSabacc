# Kessel Sabacc

A pure-Rust board/card game of Kessel Sabacc for 2-4 players: solo against bots or
online peer-to-peer over [iroh](https://iroh.computer), rendered with wgpu and egui.
Runs on desktop (Windows verified locally) and Android (portrait phones/tablets, tested
on an API 35 x86_64 emulator).

- **Rules:** all 16 shift tokens from the v4 rules, with the v3 Markdown reading. The full
  implemented ruleset and precedence tables are in [RULES.md](RULES.md).
- **Modes:** Solo vs bots (2-4 seats) and online tables where the host is the referee;
  human and bot seats can be mixed at one table.
- **Networking:** direct QUIC connections via iroh 1.7. The host validates every action
  and sends each player only their own redacted view. Invites carry the host's relay and
  direct addresses so joining works without waiting for DNS discovery.
- **Identity:** each install has a persistent Ed25519 key (its iroh node id). Reconnecting
  with the same install returns to the same seat while the host keeps the table open.
- **Visuals:** custom wgpu 2D vector renderer (signed-distance rounded rects, ellipses,
  capsules and polygons) for the table, cards, chips, dice and token badges; egui for
  menus, HUD, dialogs and text. Everything is drawn in code; no external art assets.
- **Card styles:** the reference card design is the default; a local-only **More legible**
  option enlarges the rank numeral into the left two thirds of each number card and keeps
  the suit symbol in the right third. Toggle it in the main menu or the table top bar; the
  choice persists in `prefs.txt` as `cards=reference` or `cards=legible`. Imposter and
  Sylop cards stay centred. Other players never see your card-style preference.
- **Portrait Android UI:** opponent seats at the top, action banner and four piles in the
  middle, your hand and discard choices near the bottom, and Shift Tokens / Stand plus the
  status hint in a thumb-reachable bottom bar. Dialogs are scrollable, constrained to the
  safe area, and keep their footer buttons visible.

## Run on desktop

Requires a Rust toolchain with edition 2024 support (developed on 1.101 nightly, x86_64
Windows). The first build downloads and compiles iroh, wgpu, egui and winit.

```powershell
cargo run --release -p kessel-app
```

Debug build: `cargo run -p kessel-app`.

Environment variables:

| Variable | Effect |
| --- | --- |
| `KESSEL_DATA_DIR` | Override the data directory (identity key + saved display name and card style). Handy for running two instances on one PC during testing. |
| `KESSEL_FPS_LOG` | When set, prints average FPS and frame-time breakdown once per second to stderr. On Android, creating a `fpslog` file in the app data directory enables the same log in logcat. |
| `KESSEL_TOUCH_UI` | Desktop testing switch: forces the touch/portrait UI rules (44 dp targets, tap wording, touch key hint minimums). |

## Build and run on Android

Prerequisites:

- Rust Android targets: `rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android`
- [`cargo-ndk`](https://github.com/bbqsrc/cargo-ndk) 4.x on `PATH`
- JDK 17
- Android SDK with platform 35 and build-tools 35.0.0, plus NDK r27 (`27.0.12077973`)
- `ANDROID_HOME` (and optionally `ANDROID_NDK_HOME`) pointing at the SDK/NDK

Build the debug APK:

```powershell
cd android
./gradlew assembleDebug
# Faster emulator-only build:
./gradlew assembleDebug -PrustTargets=x86_64
adb install -r app/build/outputs/apk/debug/app-debug.apk
adb shell am start -n com.kesselsabacc.game/.KesselActivity
```

`assembleDebug` runs `cargo ndk` for `arm64-v8a`, `armeabi-v7a` and `x86_64` by default
and copies `libkessel_sabacc_android.so` into `app/src/main/jniLibs`. Pass `-PrustTargets=...` to
build a subset. The debug APK is signed with the debug key. Release signing is configured
through the `KESSEL_*` environment variables described under [Releases](#releases); without
them `assembleRelease` produces an unsigned APK.

On Android:

- The activity is locked to `sensorPortrait` and uses `KesselActivity`, a thin subclass of
  AndroidX `GameActivity` (via `android-activity`/`winit`'s `game-activity` backend), with a
  small `PlatformBridge` Java helper for window insets, clipboard access, predictive back
  callbacks, moving the task to the back, and fatal-error dialogs. `GameActivity` keeps
  input on the normal view path, so Android feeds back-gesture motion events into the
  predictive-back dispatcher and delivers continuous `onBackProgressed` progress.
- `identity.key` and `prefs.txt` live in the app's internal files directory
  (`AndroidApp::internal_data_path()`), not in shared storage.
- Safe-area insets from status/navigation bars, display cutouts and the soft keyboard are
  applied to menus, table controls and every modal.
- Pause/resume drops and recreates the wgpu surface while keeping the match in memory.
- Back follows a consistent stack with slide/fade animations: the token sheet and rules
  close first; on the table back opens the Leave table? confirmation; from setup, join and
  lobby screens the foreground slides and zooms away while the menu foreground slides and
  zooms in over the shared backdrop. On Android 14+ the predictive back gesture scrubs
  these transitions interactively; on the main menu the standard system back gesture is
  used. On older Android versions the back button plays the same transitions when released,
  and on the main menu moves the task to the background.
- The join screen has a **Paste invite from clipboard** button, and the host lobby copies
  invites to the Android system clipboard.
- The host lobby can show the invite as a QR code behind a **Show QR code** button. On
  Android, **Share invite** sends the QR image and invite text through the system share
  sheet. The Android join screen has a camera scanner button that scans the host's QR code
  (CameraX + ZXing, with runtime camera permission) and fills in the invite field.

### Data directory and portable mode (desktop)

`identity.key` and `prefs.txt` live in one data folder, resolved in this order:

1. `--data-dir <path>` or `--data-dir=<path>` on the command line (relative paths resolve
   against the current working directory). This wins over everything else.
2. `KESSEL_DATA_DIR` environment variable, when non-empty.
3. **Portable mode:** if a file named `portable` or `portable.txt` sits next to the
   executable, the folder is `<exe dir>\data` (created on first run). Folders with those
   names do not trigger portable mode.
4. Default OS app-data folder from `directories::ProjectDirs("com", "kesselsabacc",
   "KesselSabacc")` (`%APPDATA%\kesselsabacc\KesselSabacc\data` on Windows).

```powershell
# Portable: drop an empty "portable" (or "portable.txt") file next to kessel-sabacc.exe.
# Or pick a folder explicitly:
.\kessel-sabacc.exe --data-dir D:\games\kessel-data
```

A missing or empty `--data-dir` value prints usage and exits with code 2.

## How to play online

1. Host: **Host Online Game**, choose players / chips / variant, **Create Table**.
2. In the lobby, switch seats to **Open seat** for friends (keep others as bots), then
   **Copy invite** and send the code to your friend.
3. Friend: **Join Game**, paste the invite (or tap **Paste invite from clipboard** on
   Android), **Join**. The host sees a join request and clicks **Admit to seat N** (or
   **Decline**).
4. Host clicks **Start Game**. Everyone drafts 3 shift tokens in secret, then play begins.
5. If a guest's connection drops, the app reconnects to the same seat automatically. The
   host can also click **Let a bot play for them** on an offline guest.

## Project layout

| Path | Purpose |
| --- | --- |
| `crates/kessel-core` | Pure rules engine: cards, RNG, hand ranking, tokens, rounds, payouts, redacted `PlayerView`. No I/O or async. |
| `crates/kessel-bot` | Heuristic bot that only ever sees a `PlayerView` (the same information a human gets). |
| `crates/kessel-proto` | Wire messages (postcard/serde): hello, lobby, seat updates, redacted views, actions. |
| `crates/kessel-net` | iroh host/client tasks, invite encoding, lobby approval, reconnect, per-seat views. |
| `crates/kessel-render` | wgpu 2D instanced vector shape renderer. |
| `crates/kessel-app` | winit 0.30 + egui 0.38 app: desktop binary, Android `cdylib` entry, screens, portrait/landscape table layouts, art, session glue, solo bot driver. |
| `android/` | Gradle project, manifest, launcher icon, Java `PlatformBridge`, and `cargo-ndk` build task. |
| `tools/xtask` | Read-only style checker implementing `rust-style-differences.md`. |
| `RULES.md` | The implemented rules, including all interpretation choices. |

## Icons

Icons are generated from the same sand Sylop symbol geometry and palette as the in-game
card glyph:

- Desktop: round black disc with transparent corners and the sand Sylop emblem, generated
  as multi-size PNGs, a Windows `.ico`, and a macOS `.icns` under
  `assets/icons/desktop/`. The diamond tips touch the top and bottom of the disc, matching
  Android's circular mask. Windows builds embed the `.ico` and version info through
  `crates/kessel-app/build.rs`; other desktop builds set a PNG window icon at runtime.
- Android: adaptive icon with a solid black background, sand Sylop foreground sized to
  the 72 dp visible viewport (diamond tips at the top/bottom mask edges), and a monochrome
  layer, plus legacy launcher PNGs for API 24-25.
- Regenerate after changing the icon geometry with `cargo run -p xtask -- icons`; use
  `--check` in CI to verify the checked-in assets are current.

## Releases

`.github/workflows/release.yml` builds and publishes packages when a version tag matching
`vX.Y.Z` is pushed. The tag is the single version source for archive names, macOS bundle
metadata, Windows version fields, and Android `versionName`; Android `versionCode` comes
from the workflow run number. No Cargo or Android version bump is needed to cut a release.
It can also be run manually from **Actions -> Release -> Run workflow** with an existing tag
and an optional dry run that uploads workflow artifacts without creating a GitHub Release.

Each platform archive contains the app plus `LICENSE`, `THIRD_PARTY_NOTICES.md`,
`README.md` and `RULES.md`:

- `kessel-sabacc-<version>-windows-x86_64.zip`: `kessel-sabacc.exe`.
- `kessel-sabacc-<version>-linux-x86_64.zip`: `kessel-sabacc`.
- `kessel-sabacc-<version>-macos-universal.zip`: universal `Kessel Sabacc.app`
  (x86_64 + arm64), unsigned and not notarized; on first launch, right-click -> Open.
- `kessel-sabacc-<version>-android.zip`: signed APK for `arm64-v8a`, `armeabi-v7a` and
  `x86_64`. The same APK is also attached directly, and `SHA256SUMS.txt` lists checksums
  for all uploaded files.

Android release signing reads four repository secrets:

- `ANDROID_KEYSTORE_BASE64`: base64 of the release keystore file.
- `ANDROID_KEYSTORE_PASSWORD`: keystore password.
- `ANDROID_KEY_ALIAS`: key alias.
- `ANDROID_KEY_PASSWORD`: key password.

Create a keystore once and keep it backed up (`.gitignore` excludes `*.keystore`):

```sh
keytool -genkeypair -v -keystore kessel-release.keystore -alias kessel-sabacc \
  -keyalg RSA -keysize 4096 -validity 10000
base64 -w0 kessel-release.keystore
```

PowerShell equivalent for the base64 value:

```powershell
[Convert]::ToBase64String([IO.File]::ReadAllBytes("kessel-release.keystore"))
```

The workflow fails the Android job before publishing if any signing secret is missing.
It also verifies the keystore password, alias and key password before starting the Android
build so a bad signing configuration fails quickly. For a local signed release build, set
`KESSEL_KEYSTORE_PATH`,
`KESSEL_KEYSTORE_PASSWORD`, `KESSEL_KEY_ALIAS` and `KESSEL_KEY_PASSWORD`, then run
`./android/gradlew -p android assembleRelease`.

## Tests and checks

```powershell
cargo test --workspace
# Read-only style gate implementing rust-style-differences.md:
cargo run -p xtask -- style-check
# Verify checked-in desktop/Android icons match the generator:
cargo run -p xtask -- icons --check
# Build the Android debug APK (requires the Android prerequisites above):
cd android && ./gradlew assembleDebug -PrustTargets=x86_64 --no-daemon
# Real-network checks (need internet access to the public n0 relays):
cargo test -p kessel-net online_invite_join_works_over_n0_discovery -- --ignored --nocapture
```

GitHub Actions (`.github/workflows/ci.yml`) runs `style-check`, `cargo test --workspace`
and a release build on Windows, Linux and macOS, plus an Android debug compile job. The
release workflow (`.github/workflows/release.yml`) validates tagged releases and publishes
the packaged desktop and Android builds.

Covered automatically:

- **kessel-core (50 tests):** 44-card deck composition, deterministic shuffle, hand ranking
  (pairs, Pure, Sylop, Markdown, Cook the Books, Prime Sabacc and combinations), Imposter
  and Major Fraud, all 16 tokens including Immunity / Embargo / refund edge cases, chip
  floors, ties, eliminations, rotation, the early-reveal variant, game-over rules, and
  redaction tests (opponent hands/tokens/draw cards absent from views and their JSON).
- **kessel-bot (3 tests):** bots complete 120 seeded games across 2-4 seats, two chip
  ranges and both variants, always choosing actions present in `view.legal`; bots never act
  for other seats.
- **kessel-net (7 local + 2 ignored online tests):** invite round trip, framing, full
  three-seat game (host + bot + human over real iroh QUIC on loopback) including token
  draft, a client drop and reconnect to the same seat, round summaries reaching the client;
  lobby approval/decline; table-full and late-join rejection; the ignored tests exercise
  the public n0 relay + invite `kessel2:` path end to end.
- **kessel-app (27 tests):** data-directory precedence and portable mode, prefs
  parsing/backward compatibility, action banner wording, game-over winner grammar,
  animation deadlines, presentation pacing, safe-area/modal fitting math, landscape and
  portrait layout invariants, back-button overlay/leave-confirm ordering, animated
  overlay/confirm predictive-back transitions, back-context indices, discard-flight
  previous-top/empty-pile holding, ink-field family-colored card-back placeholder rendering
  only for empty piles, round-first-player badge placement, visible-token tooltip hit
  regions and tap toggling, portrait chip-flight tile-centre geometry, scaled render-target
  sizing, and first-frame logical-size handling across Android surface recreation.
- **xtask (14 tests):** style-gate fixture coverage plus Sylop icon geometry, edge-tip
  placement and legacy-mask checks.

Manual/visual checks performed:

- **Windows desktop:** menu, solo setup, token draft modal, table with 2 and 3 seats, pile
  click -> discard dialog, playing a shift token, Stand, bot turns, reveal, round summary,
  Next round, the Imposter dice dialog, game over -> back to the main menu; plus an online
  table across two processes (host lobby invite copy, guest join by pasted invite, host
  approval, client lobby, start, simultaneous token draft, Stands and bot actions staying
  in sync). Legible card mode checked in a live solo game.
- **Phone-sized desktop windows:** `640x360`, `800x360` landscape and `400x800` portrait
  for menus, token draft, rules, token sheet, table, discard selection and leave modal.
- **Android emulator (`Pixel_3a_API_35`, 960x2220, API 35, x86_64, SwiftShader GLES):**
  APK install/launch, portrait menu and setup, token draft single-column modal, portrait
  table, Shift Tokens bottom sheet, round summary modal, leave-table confirmation, hardware
  Back button behaviour at menu/setup/table, soft keyboard showing/resizing the layout,
  system clipboard copy/paste invite, Home/resume preserving the match, and safe-area
  insets around status and gesture bars.

## Performance (measured on the Windows dev machine)

- Release build at a 1904x1041 client area on the solo table: redraws are paced at 60 Hz
  and the `KESSEL_FPS_LOG` counter reads ~57 fps / 17.5 ms per frame including the pacing
  wait. Uncapped (before pacing was added) the same frame took ~0.45 ms of CPU/GPU work
  (about 2200 fps), so the game is far below the frame budget at 1080p.
- Debug build, 1000x640 window, solo game: interactions are responsive; bot turns pause
  ~0.6 s by design so their moves can be followed.
- Android uses FIFO presentation with continuous redraw instead of the desktop timer, an
  adaptive internal render scale (0.5x-1.0x), and a cached static felt/ring background.
  Before those changes the software-rendered emulator (`swiftshader_indirect`, 960x2220)
  measured ~34 fps on the menu and ~42 fps on the solo table; after them it holds ~60 fps
  on both at 0.5x internal scale (480x1110), with UI/command work around 2 ms and the
  rest of the 16.7 ms frame spent waiting on the software GPU. Hardware GPUs start at
  full resolution and step down only if frames stay slower than ~56 fps.
- The Android emulator uses software graphics, so frame rate on real phones will differ.

## Android status and limitations

- Portrait Android is implemented and emulator-tested on API 35 x86_64 (GLES via
  SwiftShader); the same renderer runs Vulkan-capable devices when available. A physical
  ARM64 device has not been tested in this workspace.
- Android backgrounding pauses rendering and can interrupt online play. A hosted table is
  not a foreground service and may lose clients while backgrounded; the client reconnect
  window is short (about 11 seconds). There is no saved/resumable match.
- Release signing is wired to GitHub secrets for tagged builds; Play Store packaging
  assets and real-device performance testing remain release work.
- Emulator testing covers layout, input, lifecycle, clipboard and safe areas. Wi-Fi/mobile
  handoff and long online sessions still need physical-device verification.

## Known limitations (v1)

- No audio, no saved/resumable matches, no spectator mode, no in-game chat.
- Online play trusts the host (the host machine runs the engine and deals the cards).
- Invite codes are long (about 180-260 characters) because they embed relay and LAN
  addresses; QR codes would be the natural phone-era replacement.
- Bots use one heuristic difficulty.
- `cargo fmt` is intentionally not used (see `rust-style-differences.md`). The read-only
  gate in `tools/xtask` (`cargo run -p xtask -- style-check`, built with `syn` spans)
  enforces tabs, width >110, imports-before-`mod`, chain layout, signature layout,
  multi-line condition parentheses and attribute rules; it has 11 fixture tests and
  currently reports **0 errors, 0 warnings**. Clippy still reports style-level
  suggestions (collapsible `if`s, `too_many_arguments` on draw helpers, etc.).

## Fan project and trademark notice

Kessel Sabacc is an unofficial, non-commercial fan project. It is not affiliated with,
endorsed by, sponsored by, or approved by Lucasfilm Ltd., The Walt Disney Company, or
any of their subsidiaries or affiliates.

Star Wars, Kessel Sabacc, and all related names, characters, logos, and marks are the
trademarks or other intellectual property of Lucasfilm Ltd. and/or The Walt Disney
Company. All rights in those marks remain with their respective owners. Official project
releases are non-commercial: they are distributed free of charge for personal fan use
and are not sold or licensed for commercial use.

The GPL-3.0-only license below covers the original source code and other original
contributions in this repository; it does not grant any rights to Star Wars, Disney, or
other third-party intellectual property.

## Credits

- Kessel Sabaac v3 card designs by [u/Gold-Ad-4525](https://www.reddit.com/r/StarWarsSabacc/comments/1exatgi/kessel_sabaac_v3/), redrawn in code as vector shapes.

## License

Copyright (C) 2026 Kessel Sabacc contributors.

This project is licensed under the GNU General Public License v3.0 only
(`GPL-3.0-only`). See [`LICENSE`](LICENSE) for the full license text.

Third-party dependencies remain under their own licenses; see
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md). Regenerate that file after
dependency changes with:

```sh
cargo about generate about.hbs --locked --fail -o THIRD_PARTY_NOTICES.md
```
