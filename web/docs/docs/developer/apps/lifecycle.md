---
sidebar_position: 6
title: App lifecycle
langs: [rust]
sidebar_class_name: lang-item lang-rust
---

# App lifecycle

Memory is small, so the shell **ends apps**. It stays in Recents; opening it there starts it again with
`TAUNUS_RESTORE=1`.

| When | Signal | Killed (`SIGKILL`) if still running after |
|---|---|---|
| Out of sight for 10 s (and not playing sound) | `SIGTERM` | 3 s (`lifecycle::GRACE`) |
| The voice assistant opens (wake word): every app | `SIGTERM` | **500 ms** (`lifecycle::ASSISTANT_GRACE`) |

`SIGTERM` means *save your state now and exit*. The assistant needs the memory for its speech and language
models at once, so an app has half a second: save something small, don't flush caches or talk to the network.

So an app:

1. keeps what matters on disk as it goes (it can be killed at any time);
2. on `SIGTERM` saves its state and exits;
3. when restored, comes back as it was.

## With `taunus_app` (recommended)

Implement two methods of [`App`](first-app); the framework does the rest: it saves on `SIGTERM` (then exits),
also every 2 s when the state changed (a kill then loses little), and gives it back after `create` when the app
is started from Recents. The file is `~/.local/state/taunus/<app-id>.json`.

```rust
impl taunus_app::App for Hello {
    type Window = HelloWindow;
    fn create(ui: &HelloWindow, _cx: &taunus_app::Context) -> Self { Hello }

    fn save_state(&self, ui: &HelloWindow) -> Option<taunus_app::serde_json::Value> {
        Some(taunus_app::json!({ "page": ui.get_page(), "draft": ui.get_draft() }))
    }

    fn restore_state(&mut self, ui: &HelloWindow, state: taunus_app::serde_json::Value) {
        ui.set_page(state["page"].as_i64().unwrap_or(0) as i32);
        ui.set_draft(state["draft"].as_str().unwrap_or("").into());
    }
}
```

`taunus_app::state::save_now()` saves at once (after a big change). A struct with `#[derive(Serialize,
Deserialize)]` works too: `serde_json::to_value(&s).ok()` / `serde_json::from_value(state)`.

## By hand (`taunus_core::lifecycle`)

For programs with their own `main`:

```rust
use taunus_core::lifecycle;

// first thing in main, before any thread exists
lifecycle::on_terminate(|| {
    // runs on its own thread: hop to the UI thread to read the UI
    let _ = slint::invoke_from_event_loop(|| {
        lifecycle::save("hello", &MyState { page: current_page() });
        lifecycle::exit();
    });
});

if lifecycle::restoring() {
    if let Some(s) = lifecycle::load::<MyState>("hello") { /* open that page */ }
}
```

| Function | Does |
|---|---|
| `restoring()` | Started again from Recents (`TAUNUS_RESTORE=1`) |
| `save(app, &T)` / `load::<T>(app)` | Typed state (serde), `~/.local/state/taunus/<app>.json`, written atomically |
| `save_state(app, &json)` / `load_state(app)` | The same as JSON values |
| `on_terminate(f)` | Calls `f` once on SIGTERM |
| `block_terminate()` | Hold SIGTERM off during a critical write |
| `exit()` | Exit now (after saving) |
| `GRACE`, `ASSISTANT_GRACE` | How long the shell waits before `SIGKILL` |

Apps that must keep running (an alarm, a download) don't: they hand the work to a **service** (`taunus-clockd`
rings alarms with the Clock app closed). See [Platform APIs](../apis/overview).

//2bi: apps declare in their manifest whether they may be ended in the background, and the shell sends them a
"trim memory" notice before it ends them.

## Files

Use `taunus_core::paths`:

| Function | Path |
|---|---|
| `config_dir()` | `~/.config/taunus` (settings and accounts) |
| `data_dir()` | `~/.local/share/taunus` |
| `cache_dir()` | `~/.cache/taunus` |
| `runtime_dir()` | `$XDG_RUNTIME_DIR` (sockets; gone after a restart) |
| `pictures_dir()` | `~/Pictures` |
| `write_atomic(path, bytes, mode)` | Write via a temp file and rename |
| `only_instance(name)` | Make this the only running instance |

`/home` lives on the user-data partition: it survives system updates, and a reset clears it.
