# web

- `www/`: the website (taunus-linux.org), static files. `wallpaper.wasm` is the device's wallpaper
  renderer, built by `../tools/wallpaper-web/build.sh` and committed.
- `docs/`: the documentation (docs.taunus-linux.org), Docusaurus.
  `docs/docs/developer/design/guidelines.md` is generated from `../docs/DESIGN.md`.

```sh
python3 -m http.server -d www               # preview the website
node --test test/*.test.mjs                 # website tests
cd docs && npm ci && npm run build          # the docs; broken links fail the build
```
