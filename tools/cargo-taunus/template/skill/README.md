# {title}

A skill ({app_id}) for the Taunus assistant: Ruby the model can call when a question needs it, with
Claude or with the model on the device. `skill.json` names its tools, what they do and which
arguments they take (a JSON schema), and the permissions it needs; `main.rb` answers the calls. See
docs/SKILLS.md in taunix for the whole format.

## Try it

    {run_pc}

That sends one call the way taunus-skillsd does (MCP: JSON-RPC 2.0, one message per line) and prints
the answer.

## Permissions

A skill runs in a sandbox without network, files or devices. What it needs is listed in `skill.json`
`permissions` and goes through `host`:

- `"net": ["api.example.com"]`: `host.fetch(url)` / `host.fetch_json(url)`, https only, these hosts
  only
- `"calendar": "read"`: `host.calendar_events(from:, to:)`
- `"clock": ["timer"]`: `host.start_timer(seconds)`
- `"storage": true`: `host.storage`, a folder of its own

## On the device

The device runs only skills signed by the Taunus project: put the folder into `skills/` of a taunix
checkout, **named like its id** (`skills/{app_id}/`), and the build signs it into the image.
