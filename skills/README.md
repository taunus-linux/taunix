# Skills

Ruby tools the assistant can call; how they work and how to write one:
[docs/SKILLS.md](../docs/SKILLS.md).

| Folder | Tools | Permissions |
|---|---|---|
| `org.taunus.weather/` | `forecast` (Open-Meteo) | `net`, `location` |
| `org.taunus.settings/` | `get`, `set` | `settings` |
| `org.taunus.power/` | `restart`, `off` (the user confirms on screen) | `power` |

Each `org.taunus.*` folder is a bundle: `cargo xtask ui` signs every file in it, so keep tests
and notes outside. Tests (fake host, no network), from the repo root:

    ruby -I sdk/ruby/lib skills/test/skills_test.rb
