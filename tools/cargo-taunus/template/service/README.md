# {title}

A Taunus service ({app_id}): a program that runs in the background of the device's session, without
a window, and that other programs talk to over a Unix socket, `$XDG_RUNTIME_DIR/{socket}`, one JSON
object per line — the way the system's own services (clock, accounts, voice) work.

    {"hello": "Ada"}                 → {"greeting": "Hello, Ada!"}
    (to every client, on connect and when it changes) {"state": {"greeted": 1}}

## Try it on this computer

    {run_pc}
    echo '{"hello": "Ada"}' | socat - UNIX-CONNECT:$XDG_RUNTIME_DIR/{socket}

## On the device

`taunus-servicesd` starts every service in `~/.local/share/taunus/services/<id>/` (and restarts it
when it ends), as described by its `service.json`.
{device_build}
Then copy the folder over and the service starts within a few seconds:

    tdt push <folder> /home/pad/.local/share/taunus/services/{app_id}

Its output goes to `/tmp/taunus-service-{app_id}.log` (`tdt shell cat …`). Remove the folder to stop
it.
