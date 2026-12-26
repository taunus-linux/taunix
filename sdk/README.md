# SDK: the Taunus services from other languages

Bindings for the services that apps may use ([`apis.txt`](apis.txt)): the clock (`clockd`), the online accounts
(`accountsd`), the voice assistant (`voice`), the shell's app commands (`shell`) and the passcode proof (`auth`).
The system's own sockets (keyd, authd, tdtd, devtools, the compositor) are not part of it. The bindings use the services'
JSON-line sockets, generated from each service's `api.toml` by `tools/apigen`.
The clients are generated, and the runtime they share is copied from `tools/apigen/runtime/`. Written by hand
here: the Ruby windows (`ruby/lib/taunus/ui.rb`, `ui/`), the Ruby skill library (`ruby/lib/taunus/skill.rb`), the
tests and the examples.

    cargo xtask sdk      # same, only when an input changed; `cargo xtask test` and `rootfs` run it first

    cargo run --manifest-path tools/apigen/Cargo.toml -- csharp sdk/csharp/src @sdk/apis.txt
    cargo run --manifest-path tools/apigen/Cargo.toml -- ruby sdk/ruby/lib @sdk/apis.txt

`cargo xtask test` fails when `sdk/` does not match the `api.toml` files, and when an `api.toml` no longer matches the
service's Rust types (`session/*/tests/api.rs`).

## C# (`csharp/`, .NET 10, Native AOT)

```csharp
using Taunus.Clockd;

using var clock = new ClockdClient();                 // connects to $XDG_RUNTIME_DIR/taunus-clockd.sock
clock.StateReceived += s => Console.WriteLine($"{s.Clock.Alarms.Count} alarms");
clock.Start();
clock.SaveAlarm(new Alarm { Hour = 6, Minute = 30, Label = "Wake up", On = true });
clock.StartTimer(60_000);

using var accounts = new AccountsdClient();           // requests that get an answer are async and throw ApiException
accounts.Start();
var events = await accounts.ListEvents(new TimeRange { From = from, To = to });
new ShellClient().OpenApp("org.taunus.Settings");     // the shell and the passcode proof: one text command each
```

No reflection: System.Text.Json source generation, so `PublishAot` works (`tests/Smoke` is the check: it talks to a
running `taunus-clockd` and `taunus-accountsd` (`Smoke clockd|accountsd`) and stand-in servers for the rest (`Smoke services`);
`dotnet publish -r linux-x64 -p:PublishAot=true` gives a 3.5 MB native program that passes all three).
On the device use `-r linux-musl-arm64`.

## Ruby (`ruby/`, 3.0+, standard library only)

```ruby
require "taunus"

clock = Taunus::Clockd::Client.new                    # connects to $XDG_RUNTIME_DIR/taunus-clockd.sock
clock.on_state { |s| puts "#{s.clock.alarms.size} alarms" }
clock.start
clock.save_alarm(Taunus::Clockd::Alarm.new(hour: 6, minute: 30, label: "Wake up", on: true))
clock.start_timer(60_000)
```

Requests that get an answer block (`timeout:` seconds) and raise `Taunus::ApiError` when the service says no. Handlers run
on the reader thread. The checks are in `test/`: `clockd_smoke.rb` and `accountsd_smoke.rb` against the running services,
`services_smoke.rb` and `skill_smoke.rb` against stand-ins, `ui_smoke.rb` and `ui_loop.rb` against `libtaunus_ui`.

### Windows (`require "taunus/ui"`)

`Taunus::UI.load(path, app_id:, component: nil, lang: nil)` returns the window of a `.slint` file; `app.run` shows it
until it closes (example: [`ruby/examples/hello/app.rb`](ruby/examples/hello/app.rb)). Properties, callbacks and
functions of the window and of `app.global(:Name)` are Ruby methods; `-` in a Slint name is `_`. Lists that change
while shown are `Taunus::UI::ListModel`s (row indexes count from 0; negative ones are refused). `Taunus::UI.every`,
`after` and `later` run a block on the UI thread.

It needs `libtaunus_ui.so`: installed on the device; in a checkout `cargo build --release -p taunus-ui`, or set
`TAUNUS_UI_LIB`. Failures of the library (no such file, unknown name, wrong type) raise `Taunus::UI::Error`. An
exception inside a callback is printed to stderr and the UI gets no result.

### Skills (`require "taunus/skill"`)

`Taunus::Skill.tool(name) { |args, host| ... }` declares a tool, `Taunus::Skill.run` answers `taunus-skillsd` on
stdin/stdout until it closes. The tool returns a Hash, Array or String; raising tells the model the message. `host`
(fetch, calendar, timer, location, settings, power, storage) raises `Taunus::Skill::HostError` when skillsd refuses.
Manifest, permissions and signing: [`docs/SKILLS.md`](../docs/SKILLS.md).

## Adding a service

Write its `api.toml` next to it (format: `tools/apigen/README.md`), add a conformance test like
`session/clockd/tests/api.rs`, and add the file to the commands above.
