# taunus-accountsd

User daemon for the online services: it keeps the accounts, syncs calendars every 15 minutes into a local cache and
answers assistant questions.

| Kind | Service | Sign-in |
|---|---|---|
| `icloud` | iCloud calendars (CalDAV) | Apple ID and app-specific password |
| `caldav` | any CalDAV server | URL, user, password |
| `google` | Google Calendar, read-only | OAuth in the browser widget |
| `ics` | calendar link | URL |
| `microsoft` | Outlook / Exchange Online | device code (Microsoft Graph) |
| `homeassistant` | Home Assistant | URL and long-lived token |
| `claude` | Claude (Anthropic API) | API key |
| `ollama` | an Ollama model server | address (debug builds: also found on the computer) |

The assistant (voice, Chat) is the account settings.json `assistant_backend` names (`auto`: Claude, else Ollama, else
Home Assistant; `local`: the model on the device); the state's `assistant` says which one it is.

Ollama: release builds talk only to the address the user typed. Debug builds also look every 30 s for a server on
port 11434 of the computer that connected with tdt last (`$XDG_RUNTIME_DIR/tdt-peer`, written by `tdtd`) or of the
USB network's neighbour, and add it as "This computer" (`url` `auto`, resolved on each question). The computer's
Ollama must listen on the network: `OLLAMA_HOST=0.0.0.0 ollama serve`.

Accounts are stored in `~/.config/taunus/accounts.json` (mode 600). Secrets never leave the daemon; clients get a
public view only.

Socket: `$XDG_RUNTIME_DIR/taunus-accountsd.sock`, JSON lines. The protocol is described at the top of `src/main.rs`.

Google sign-in needs an OAuth client in `build.conf` at build time (see `build.conf.example`). Without it, Google is
greyed out in Settings.

Source: `lib.rs` (account model) · `dav.rs` · `google.rs` · `graph.rs` · `ics.rs` · `assist.rs` (Home Assistant and
Claude) · `ollama.rs` · `ask.rs` (which assistant, asking it) · `main.rs` (daemon).
