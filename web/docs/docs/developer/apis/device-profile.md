---
sidebar_position: 9
title: Device profile
langs: [rust]
sidebar_class_name: lang-item lang-rust
---

# Device profile: `taunus-device`

Every fact about the hardware lives in one TOML file per device: `devices/<id>/device.toml`, shipped as
`/usr/share/taunus/device.toml`. Programs never hard-code panel names, rotations, input devices, partitions or
mixer controls: apps, services and tools are the same on every device.

```rust
let profile = taunus_device::get()?;        // read once per process
profile.display.rotation;
profile.audio.as_ref().map(|a| &a.card);    // no [audio]: no sound card
```

`TAUNUS_DEVICE_PROFILE=FILE` points elsewhere (PC runs, tests).

## Sections

| Section | Keys |
|---|---|
| top level | `id` (lower case letters, digits, `-`), `name`, `form_factor` (`tab`, the default, or `tv`) |
| `[display]` | `output` (DRM connector), `rotation` (0/90/180/270), `backlight` |
| `[display.refresh]` | a panel with a changeable refresh rate: `control` (file with the rate in Hz), `min`, `max` |
| `[touch]` | `name` (input device), `calibration` (libinput matrix) |
| `[keys]` | `device`, `volume_up`, `volume_down`, `power`, `mute_switch`, `camera_cover`, `ignore` |
| `[storage]` | `disk`, partition names `system`, `boot`, `userdata`; `root_label`, `data_label` |
| `[usb]` | `manufacturer`, `product`, `serial_cmdline`, `net_function` (`ncm`, the default, or `rndis`) |
| `[audio]` | `card` (ALSA id), `volume_control`, `initial_volume` (percent) |
| `[camera]` | `sensor_drivers` |
| `[camera.capture]` | the V4L2 pipeline, below |

`[display]`, `[storage]` and `[usb]` are required. A device without a touch screen or sound card leaves out
`[touch]` or `[audio]`. An unknown key is an error.

`keys.device` is the input device of the buttons and switches; `keys.ignore` lists input devices whose events
`taunus-hwd` takes and drops.

`[camera.capture]` describes a raw Bayer pipeline for the viewfinder:

| Key | |
|---|---|
| `video` | name of the video node |
| `pads` | `"<entity>:<pad>"` from the sensor on; the first one is the sensor |
| `width`, `height` | the sensor mode |
| `bayer` | `BGGR`, `RGGB`, `GBRG` or `GRBG` |
| `packing` | `mipi` (default) or `lsb` |
| `black_level` | in 10-bit units (default 64) |
| `rotation` | clockwise turn to upright: 0, 90, 180 or 270 |
| `front` | faces the user: shown mirrored |

Files that must stay files (udev rules, ALSA UCM, fstab) go in `devices/<id>/overlay/`, copied over the image. See
[Porting to a new device](../system/porting).
