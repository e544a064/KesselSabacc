# Kessel Sabacc

A pure-Rust board/card game of Kessel Sabacc for 2-4 players: solo against bots or
online peer-to-peer over [iroh](https://iroh.computer), rendered with wgpu and egui.

- **Rules:** all 16 shift tokens from the v4 rules, with the v3 Markdown reading. The full
  implemented ruleset and precedence tables are in [RULES.md](RULES.md).
- **Modes:** Solo vs bots (2-4 seats) and online tables where the host is the referee;
  human and bot seats can be mixed at one table.
- **Networking:** direct QUIC connections via iroh 1.7. The host validates every action
  and sends each player only their own redacted view. Invites carry the host's relay and
  direct addresses so joining works without waiting for DNS discovery.
- **Identity:** each install has a persistent Ed25519 key (its iroh node id). Reconnecting
  with the same install returns to the same seat while the host keeps the table open.
- **Visuals:** custom wgpu 2D vector renderer (signed-distance rounded rects, ellipses and
  capsule strokes) for the table, cards, chips, dice and token badges; egui for menus,
  HUD, dialogs and text. Everything is drawn in code; no external art assets.

## Run

Requires a Rust toolchain with edition 2024 support (developed on 1.101 nightly, x86_64
Windows). The first build downloads and compiles iroh, wgpu, egui and winit.

```powershell
cargo run --release -p kessel-app
```

Debug build: `cargo run -p kessel-app`.

Environment variables:

| Variable | Effect |
| --- | --- |
| `KESSEL_DATA_DIR` | Override the data directory (identity key + saved display name). Handy for running two instances on one PC during testing. |
| `KESSEL_FPS_LOG` | When set, prints average FPS and frame time to stderr every 120 frames. |

### Data directory and portable mode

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
3. Friend: **Join Game**, paste the invite, **Join**. The host sees a join request and
   clicks **Admit to seat N** (or **Decline**).
4. Host clicks **Start Game**. Everyone drafts 3 shift tokens in secret, then play begins.
5. If a guest's connection drops, the app reconnects to the same seat automatically. The
   host can also click **Let a bot play for them** on an offline guest.

## Project layout

| Crate | Purpose |
| --- | --- |
| `crates/kessel-core` | Pure rules engine: cards, RNG, hand ranking, tokens, rounds, payouts, redacted `PlayerView`. No I/O or async. |
| `crates/kessel-bot` | Heuristic bot that only ever sees a `PlayerView` (the same information a human gets). |
| `crates/kessel-proto` | Wire messages (postcard/serde): hello, lobby, seat updates, redacted views, actions. |
| `crates/kessel-net` | iroh host/client tasks, invite encoding, lobby approval, reconnect, per-seat views. |
| `crates/kessel-render` | wgpu 2D instanced vector shape renderer. |
| `crates/kessel-app` | winit 0.30 + egui 0.38 app: screens, table UI, art, session glue, solo bot driver. |
| `RULES.md` | The implemented rules, including all interpretation choices. |

## Tests and checks

```powershell
cargo test --workspace
# Read-only style gate implementing rust-style-differences.md:
cargo run -p xtask -- style-check
# The gate's own fixture tests:
cargo test -p xtask
# Real-network checks (need internet access to the public n0 relays):
cargo test -p kessel-net online_invite_join_works_over_n0_discovery -- --ignored --nocapture
```

Covered automatically:

- **kessel-core (46 tests):** 44-card deck composition, deterministic shuffle, hand ranking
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

Manual/visual checks performed on Windows (screenshots taken against the real window):
menu, solo setup, token draft modal, table with 2 and 3 seats, pile click → discard
dialog, playing a shift token, Stand, bot turns, reveal, round summary, Next round, the
Imposter dice dialog, game over → back to the main menu; plus an online table across two
processes (host lobby invite copy, guest join by pasted invite, host approval, client
lobby, start, simultaneous token draft, Stands and bot actions staying in sync).

## Performance (measured on the Windows dev machine)

- Release build at a 1904x1041 client area on the solo table: redraws are paced at 60 Hz
  and the `KESSEL_FPS_LOG` counter reads ~58 fps / 17.1 ms per frame including the pacing
  wait. Uncapped (before pacing was added) the same frame took ~0.45 ms of CPU/GPU work
  (about 2200 fps), so the game is far below the frame budget at 1080p.
- Debug build, 1000x640 window, solo game: interactions are responsive; bot turns pause
  ~0.6 s by design so their moves can be followed.

## Android readiness

Android is not built in this preview, but the design keeps it in mind:

- Input is tap/click driven only; there are no hover-only actions, and scene hit areas are
  logical-point rectangles independent of DPI. egui handles touch as pointer input.
- The table and all menus lay out from the logical viewport size; a portrait/narrow window
  shows a "rotate your device" prompt instead of squeezing the table.
- No external asset files: cards, chips, dice and token badges are vector shapes; fonts are
  compiled into egui.
- Platform-neutral crates: `winit` + `wgpu` + `egui` + `iroh` all support Android. The
  remaining work is the standard `cargo-mobile2`/`android_main` entry point, lifecycle and
  safe-area plumbing (`egui::Context::content_rect` is already the layout origin), and
  packaging. Touch input for scrolling dialogs should be re-verified on a device.

## Known limitations (v1)

- Only Windows has been built and run so far.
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
