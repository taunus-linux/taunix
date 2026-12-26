# Resources

Files of the project that are neither programs nor configuration.

## brand/

The "Taunus Linux" wordmark as PNGs, W pixels wide (128 to 4096):
`taunus-linux-wordmark-W.png` (light text, transparent) and
`taunus-linux-wordmark-dark-bg-W.png` (on the dark background). They are not copied into the image.

`brand/gen_wordmark.py` writes them, overwriting the files here. Run it from the repository root
with Python 3 and Pillow: `python3 res/brand/gen_wordmark.py`. It reads
`libs/ui/theme/slint/fonts/InterVariable.ttf`.

## ringtones/

Sounds for alarms, timers and other apps, copied into the image. Put `.flac`, `.mp3`, `.oga`,
`.ogg`, `.opus` or `.wav` files here; the next `cargo xtask rootfs` (then `deploy`) or
`cargo xtask sync` brings them to the device, as `/usr/share/taunus/ringtones/`. A removed file also
leaves the device.

Name and artist come from the file's tags (without a title: the file name). Apps read them through
the `taunus-ringtones` crate (`libs/media/ringtones`). The built-in "Chime" is always there.

The folder's content is ignored by git: music is usually not yours to publish.
