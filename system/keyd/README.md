# Key and auth services (root)

Two root daemons. Root has no password; these decide what the session may get. Both accept a caller
only after `src/verify.rs` shows it is the expected program: right binary, not traced, non-dumpable,
only trusted code mapped.

## taunus-keyd

Hands out per-user encryption keys, each only to the one program it belongs to (`browser` →
`/usr/local/bin/taunus-webview`). Socket `/run/taunus-keyd.sock`; keys in `/data/keys/UID/NAME`.

## taunus-authd

The only holder of the passcode. It checks codes for the shell and Settings, slows down repeated
wrong codes (also across restarts), signs proofs that the passcode was entered, and turns rooted
debugging on and off (it starts and stops `tdtd --root`). Socket `/run/taunus-authd.sock`; state in
`/data/keys/authd`.

    taunus-authd pubkey                        the public key (hex)
    taunus-authd request PURPOSE               ask the user, print the signed token
    taunus-authd verify TOKEN PURPOSE NONCE    check a token (exit 0 = valid)

The full request list is at the top of `src/bin/authd.rs`.

Nothing the session user can write may ever grant root.

Source: `main.rs` (keyd) · `bin/authd.rs` (authd, with `bin/authd/`: configuration, requests, their
effects) · `guard.rs` (authd's state) · `window.rs` (the passcode window, `window/input.rs` its
devices) · `verify.rs` · `lib.rs`. OpenRC: `image/rootfs/etc/init.d/taunus-keyd`, `taunus-authd`.
