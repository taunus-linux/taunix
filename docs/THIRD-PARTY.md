# Third-party material

Taunus is GPL-3.0-or-later (`LICENSE`). These parts come from others and keep their own licenses.

## In this repository

| What | Where | License |
|---|---|---|
| Inter font; the boot screen's text bitmaps and wordmark are rendered with it | `libs/ui/theme/slint/fonts/`, `system/splash/assets/` | SIL Open Font License 1.1 (`libs/ui/theme/slint/fonts/OFL-Inter.txt`) |
| Poppins font (the default UI font) | `libs/ui/theme/slint/fonts/` | SIL Open Font License 1.1 (`libs/ui/theme/slint/fonts/OFL-Poppins.txt`) |
| Material Symbols Rounded icons | `libs/ui/theme/slint/icons/` | Apache-2.0 (`libs/ui/theme/slint/icons/LICENSE`) |
| Wayland protocol descriptions (wayland-protocols, wlr-protocols) | `image/rootfs/usr/local/share/taunus/*.xml` | their authors' permissive licenses, see the notices in the files and the upstream projects |

## Used by builds, not in this repository

- **ldrop** (Quick Share, git submodule `third_party/ldrop`, copied into images): GPL-3.0-or-later.
- **Slint** (UI toolkit) is used under its GPL-3.0-only option, so built programs that include it are conveyed
  under GPL version 3. The other Rust dependencies are listed in the `Cargo.lock` files, each under its own license.
- **openWakeWord models** (downloaded by `cargo xtask ui`, copied into images): CC BY-NC-SA 4.0. Non-commercial:
  images that contain them must not be sold or used commercially.
- **Vosk** (speech recognition, Alpine's `vosk-api`, linked by taunus-voice): Apache-2.0. Its small models
  (alphacephei.com, downloaded on the device from Settings › Display › Speech): Apache-2.0.
- **espeak-ng** (phonemes for spoken answers, Alpine's `espeak-ng`, linked by taunus-voice): GPL-3.0-or-later.
  **ONNX Runtime** (Alpine's `onnxruntime`, opened at run time through the `ort` crate, MIT/Apache-2.0): MIT.
  **Piper voices** (huggingface.co/rhasspy/piper-voices, one per language, downloaded on the device with its
  speech model): the license in each voice's MODEL_CARD (mostly MIT, CC0 or CC BY 4.0).
- **Language models** (downloaded on the device), **Alpine Linux packages** and the **Linux kernel**
  (built from a TECHO5 checkout): their own licenses.

## Fetched at run time

- **OpenStreetMap** map tiles (tile.openstreetmap.org) and place search (Nominatim), in the map component
  (`libs/ui/map`, Settings › Location): data © OpenStreetMap contributors, ODbL; the map shows the credit. Requests
  follow the OSMF tile and Nominatim usage policies (own User-Agent, disk cache, no search while typing).
