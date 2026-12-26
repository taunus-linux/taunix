# System services (root)

Small root programs, one binary each in `src/bin/` (the larger ones have their modules in a directory
of the same name); testable logic in `src/`. Hardware facts come from the device profile
(`../../libs/platform/device`).

| Program | Job | Run by |
|---|---|---|
| `taunus-usb` | USB gadget: serial console and network (172.16.42.1, DHCP for the PC) | `/init` |
| `taunus-datamount` | mounts the user partition at `/data`; `/home`, `/root`, `/var/lib/iwd`, `/var/lib/bluetooth`, `/var/log` come from it | `/init` |
| `taunus-firstboot` | one-time setup that package scripts could not do while building the image | `/init` |
| `taunus-hwd` | buttons and switches on `/run/taunus-hwd.sock`; power off / reboot and the experimental display refresh rate for the session | OpenRC |
| `taunus-updated` | over-the-air updates on `/run/taunus-updated.sock` ([OTA](../../docs/OTA.md)) | OpenRC |
| `taunus-flash` | installs a new system image from the running system (static binary, finishes from RAM) | `cargo xtask deploy`, `taunus-updated` |
| `resolvconf` | DNS settings for iwd | iwd |
| `poweroff`, `reboot` | root runs the real command, the session user asks `taunus-hwd` | anyone |

`taunus-datamount` formats `/data` only on a new image without a filesystem there, after a factory
reset, or after `cargo xtask deploy --wipe-data`.

`taunus-flash` writes nothing to the system partition unless everything verified first. Log:
`/var/log/taunus-flash.log`. Details at the top of `src/bin/taunus-flash.rs`.
