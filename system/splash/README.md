# taunus-splash

The boot screen: wordmark and loading bar, drawn directly to `/dev/fb0` (as root) until the shell is
up. `/init` starts it first; the OpenRC service only makes sure one is running.

| Input | Effect |
|---|---|
| OpenRC services started | fill the first 80 % of the bar |
| `/run/taunus-progress` | shows this percentage instead (first-boot setup) |
| `--update BYTES` | follows a system image being written (used by `taunus-flash`) |
| `/tmp/taunus-ready` | written by the shell: the boot screen ends |

It leaves the bar's fill in `/run/taunus-splash.fill`, where the shell's copy of the screen
continues from.

    taunus-splash --shot FILE.ppm [PERCENT [update|setup]]    one frame to a file, for a PC preview

Failures (no framebuffer, console or file errors, bad arguments) go to stderr; `/init` keeps it in
`/run/taunus-splash.log`.

`assets/gen_labels.py` regenerates the text bitmaps and the shell's wordmark image.
