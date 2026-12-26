# taunus-servicesd

Runs the services of apps for the logged-in user. It is started (and restarted) by labwc's
autostart.

It looks every few seconds into `~/.local/share/taunus/services/<id>/` and
`/usr/share/taunus/services/<id>/` (the user's copy of an id wins) and runs what each `service.json`
names. The format and an example are in [Services](../../web/docs/docs/developer/sdk/services.mdx).

- A new folder starts its service, a removed one stops it, a changed `service.json` or program
  restarts it.
- A service that ends is restarted after 1, 2, 4 … 60 s, unless `"restart": false`. A run of 60 s or
  more resets the pause.
- Stopping sends SIGTERM to the service's process group, SIGKILL after 3 s.
- A folder or manifest that cannot be read is logged and skipped.

Logs: `/tmp/taunus-servicesd.log` (the supervisor), `/tmp/taunus-service-<id>.log` (each service's
output, started over once it passes 1 MiB, when the service next starts).

    cargo test -p taunus-services
