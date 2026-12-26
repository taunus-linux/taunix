# taunus-settings

The Settings app, and the first-boot Setup (the same binary started as `taunus-setup`, or with `--setup`).
A normal window (Slint, winit backend).

    taunus-settings [page]       open Settings, optionally on a page (wifi, bt, display, sound, keyboard,
                                 security, power, about, developer, accounts, casting, location,
                                 assistant, phones)
    taunus-setup --if-needed     only the Setup steps this user has not seen; exits at once if none
    taunus-setup --all           every step again (Settings > About > Set up again)

Only one window runs: a second start hands its page to the first.

## How it is built

The files in `ui/` describe the look and talk to the system only through the `Backend` global, which
`src/pages/*.rs` implement (a module or a few per page). Failures no page can show are logged to stderr
(`src/report.rs`). `src/setup.rs` holds the Setup steps and their revisions:
raise a step's revision to show it again after an update. Slow work runs off the UI thread (`src/worker.rs`).

Talks to: `../../libs/platform/net` (Wi-Fi through iwd, Bluetooth through BlueZ), `taunus-accountsd` (accounts), `taunus-authd`
(passcode), `taunus-voice` (speech languages), `taunus-linkd` (phones), `taunus-updated` (software update), the
shell's control socket, and `../browser` (Google sign-in page).

Cargo features: `no-google` (set by xtask when `build.conf` has no OAuth client), `shot` (headless screenshots and
UI tests):

    cargo test --release -p taunus-settings --features shot uitest
    cargo run --release -p taunus-settings --features shot -- --shot-setup DIR
