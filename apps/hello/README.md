# Hello

The example app: one page, a counter and a button, written against `taunus-app` only. The counter is
kept when the shell ends the app. It is not installed on the device.

    cargo run --release -p taunus-hello
    TAUNUS_FORM_FACTOR=tv TAUNUS_LANG=de cargo run --release -p taunus-hello

The walk-through is `web/docs/docs/developer/apps/first-app.md`; the framework plan is `docs/APPS.md`.
