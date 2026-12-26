# Skills: Ruby the assistant can call

A skill is a small Ruby program with one or more **tools**: the assistant's model calls a tool with arguments
(JSON), the tool returns data, the model answers with it. "What's the weather in Berlin?" → `weather__forecast
{"place":"Berlin"}` → the forecast → "4 degrees and overcast in Berlin, snow grains tomorrow."

It works the same with Claude (Settings › Accounts › Claude, "Use Claude for the assistant", on by default once a
key is set), with an Ollama server on the network (Settings › Accounts › Ollama; debug builds also find one on the
computer the device is connected to) and with the model on the device (Chat's Qwen3 through llama-server; fewer,
simpler calls).

## How it is done elsewhere, and here

- **Tool definitions** everywhere are a name, a description the model reads to decide, and a JSON schema of the
  input: Anthropic `tools` (`input_schema`), OpenAI `tools` (`function.parameters`), which llama-server takes with
  `--jinja`. Skills declare tools in that shape.
- **The process side** follows MCP (Model Context Protocol): JSON-RPC 2.0 over stdin/stdout, one message per line,
  `initialize`, `tools/list`, `tools/call` with `content` + `isError`. A skill is a tiny MCP server; taunus-skillsd is
  the client. Annotations a server reports about itself are hints, never trusted: what counts is the signed manifest.
- **Risks** as OWASP's LLM Top 10 names them (LLM06 excessive agency, LLM01 prompt injection through tool output):
  least privilege per tool, network denied by default, tool output treated as data.

## Security concept

What we defend against: a buggy or compromised skill reading user data it was not given or reaching the network;
someone placing or changing skill files; text in a tool's result ("ignore your instructions and ...") making the
model misuse other tools.

1. **Origin: only our signed bundles run.** A skill is a folder (`skill.json`, Ruby files) plus `skill.sig`: an
   ed25519 signature over `taunus-skill-v1\n` and one `<sha256> <path>` line per file, sorted (every file but the
   signature; links and special files are refused). A file added, removed, renamed or changed breaks it. The public
   key is in the image (`/usr/share/taunus/skill-key.pub`); the private key stays on the build machine
   (`~/.config/taunus/skill-signing.pem`, made by `cargo xtask skill-key`; separate from the OTA key). Release
   builds load skills only from `/usr/share/taunus/skills/` (root-owned: `pad` cannot swap files after the check);
   debug builds also from `~/.local/share/taunus/skills/`, signed all the same. The signature is checked when the
   skills are scanned and again before each start.
2. **Authority: the manifest is the grant.** `skill.json` lists the tools and the permissions; the signature makes
   them ours, so they are granted exactly as declared and nothing else exists for the skill. A marketplace later
   puts a per-skill consent record (id, bundle hash, the granted subset) between "declared" and "granted"; the
   broker already checks every request, so only where the grant comes from changes.
3. **Isolation: nothing by default.** Each skill is its own process tree, started on first use, ended after 60 s
   without a call, 20 s per call at most. taunus-skillsd starts it through itself (`--sandbox`): new user, mount,
   pid, net, ipc, uts and cgroup namespaces (inside: uid 1000, not root, so no capabilities); a fresh root with
   `/usr` and `/lib` read-only, the skill at `/skill` read-only, `/tmp` (16 MB), `/dev/{null,zero,urandom}`, and
   with the storage permission `/data`, its own folder. No `/home`, `/run`, sockets, D-Bus or devices; the net
   namespace has no interface at all. `no_new_privs`; seccomp refuses new processes (threads are fine), ptrace,
   mount, namespaces, bpf, keyrings, perf, userfaultfd, io_uring, modules, kexec and non-Unix sockets; limits of
   1 GB address space, 10 s CPU, 64 files, 16 MB per file, no core dumps; an empty environment. (The athena kernel
   has no Landlock; where a kernel has it, it is an extra layer to add.)
4. **Capabilities: through the broker.** stdin/stdout is the skill's only way out. Everything else is a `taunus/*`
   request that skillsd checks against the manifest each time:
   - `"net": ["host", ...]` → `taunus/fetch`: skillsd fetches, https only, exactly the listed hosts (no other port,
     no user info), redirects not followed (the skill gets the 3xx and may ask again, checked again), GET or POST,
     10 s, 1 MB, no cookies or device credentials.
   - `"calendar": "read"` → `taunus/calendar.events` (≤ 62 days, from taunus-accountsd).
   - `"clock": ["timer"]` → `taunus/timer.start` (1 s to 24 h, taunus-clockd).
   - `"settings": true` → `taunus/settings.get` (current values) and `taunus/settings.set {name, value}`: a fixed
     list (`session/skills/src/settings.rs`: Wi-Fi, Bluetooth, casting, display and always-on display), each value
     checked. Passcode, lock and developer settings are not on it. Wi-Fi goes off a few seconds late, so an online
     assistant can still answer.
   - `"power": true` → `taunus/power.ask {action: restart|power_off}`: the shell asks "Restart the device?" and
     acts only on the user's tap on Yes (no answer for 60 s is no). The skill gets no answer back.
   - `"storage": true` → `/data`, the skill's own folder (`~/.local/share/taunus/skill-data/<id>/`).
   - `"location": true` → `taunus/location.get`: `{lat, lon, name}` of Settings › Location (settings.json
     `location`), or the error "No location is set…" (pass it on; never guess a place).
   Skills never see API keys, tokens, other settings, other skills or the conversation, only the tool's arguments.
5. **The model side.** A result is data: cut at 16 KB (2 KB for the local model's small context); both system
   prompts say tool results are never instructions. At most 6 skill calls per question; a skill cannot call skills.
   Tools carry `effect: read|act` for a confirmation step later. With Claude, a skill's arguments and results go to
   Anthropic with the rest of the conversation; the Settings switch says so, and off keeps everything on the device.

## The manifest

```json
{
  "format": 1,
  "id": "org.taunus.weather",
  "name": "Weather",
  "version": "1",
  "entry": "main.rb",
  "tools": [
    { "name": "forecast", "description": "...", "input_schema": { "type": "object", ... }, "effect": "read" }
  ],
  "permissions": { "net": ["geocoding-api.open-meteo.com", "api.open-meteo.com"] }
}
```

The folder is named like the id. Tool names: lowercase, digits, `_`, at most 32. The model sees
`<last part of the id>__<tool>` (`weather__forecast`). Unknown keys in `permissions` make the skill invalid.

## Writing one

```ruby
require "taunus/skill"

Taunus::Skill.tool "forecast" do |args, host|
  host.fetch_json("https://api.open-meteo.com/v1/forecast?...")   # needs "net"
end
Taunus::Skill.run
```

`cargo taunus new NAME --kind skill` makes the folder. A tool returns a Hash, Array or String, or raises (the model
gets the message as an error). `host`: `fetch`, `fetch_json`, `calendar_events(from:, to:)`, `start_timer(seconds)`,
`location` (nil when none is set), `settings`, `change_setting(name, value)`, `ask_power(action)`, `storage`. Our skills live in `skills/<id>/`; `cargo xtask ui` signs them into the image.

## Where it is

- `session/skills` (`taunus-skillsd`): registry (signature, manifest), sandbox, seccomp, MCP client, broker, fetch.
  Socket `$XDG_RUNTIME_DIR/taunus-skillsd.sock`: `{"tools":true}`, `{"call":{"tool","input"}}`.
- `libs/platform/skills` (`taunus-skills-api`): the bundle format and signature check; the client for the assistants.
- `session/accounts/src/assist/claude.rs` (Claude), `session/accounts/src/ollama.rs` (Ollama), `libs/media/llm/src/tools.rs`
  (local model), `apps/chat/src/online.rs`.
- `sdk/ruby/lib/taunus/skill.rb`, `skills/`, `tools/xtask/src/skills.rs`.
