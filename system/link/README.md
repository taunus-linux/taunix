# taunus-linkd

The companion app's way into the device (docs/COMPANION.md 1): Bluetooth LE L2CAP and TCP 5790, TLS,
the code, the roles, pairing. Runs as `taunus-link`; state in `/data/link` (0700). Session programs
reach it on `/run/taunus-link/local.sock` (`libs/platform/companion-ipc`); log:
`/var/log/taunus-linkd.log`.

    cargo test --release -p taunus-link

## Bluetooth: the spike still to run (untested on hardware)

`src/l2cap.rs` opens the channel as an ordinary user and `src/discover.rs` advertises through BlueZ.
Neither has run against a radio. Do this on every device with Bluetooth (athena, rpi4; tabs6lite
when it builds):

1. Get the programs onto the device: a new image (`cargo xtask rootfs`, `cargo xtask deploy`), or
   after `cargo xtask sync` once, as root:
   `rc-update add taunus-linkd default && rc-service taunus-linkd start`.
2. `/var/log/taunus-linkd.log` should say `Bluetooth LE: listening on PSM 192` and
   `advertising on /org/bluez/hci0`. Note the device's address (`bluetoothctl show` on the device).
3. On a Linux PC with Bluetooth, in the repository:
   `cargo build --release -p taunus-link --bin taunus-link-client`, then
   `work/cargo-target/ui/release/taunus-link-client ble AA:BB:CC:DD:EE:FF 192` (add `random` if it
   cannot connect).
4. The device shows a code. Type it; then `tap down`, `tap right`, `tap ok`: the focus moves. The
   program prints the time the connection and TLS took.
5. Again while a phone plays music to the device (Casting > Bluetooth speaker) and while Wi-Fi is
   busy: listen for dropouts, and see that the connection stays.
6. Also check that the code is refused without a passcode (release builds), and that an Android
   phone sees the advertisement (nRF Connect: service data under
   9f1c7a52-3b0e-4d5a-9c41-6a7461756e75, 3 bytes).

If L2CAP does not work on a device, the fallback is a GATT write/notify byte stream (not written):
only `l2cap.rs` and `discover.rs` change, `conn::run` takes any byte stream.

On a kernel with Android's paranoid networking (tabs6lite's 4.14), `taunus-link` may also need the
groups `aid_net_bt`/`aid_inet` (3001-3003).

## On a PC (TCP only, for the phone app's client)

Runs both daemons against a throwaway home. The blocked system bus and the empty `PATH` keep them
away from the PC's radios and sound, and nothing is advertised. There is no shell, so `remote.*`,
`flow.*`, codes and pairing do not work: the phone is entered as a companion by hand. TCP listens on
port 5790 of every interface while it runs.

    cargo build --release -p taunus-link -p taunus-companion
    B=$PWD/<target dir>/release; S=$(mktemp -d); mkdir -p $S/link $S/run $S/home/Downloads
    # ID: SHA-256 (hex) of the client certificate in DER
    NOW=$(date +%s)
    echo "[{\"id\":\"$ID\",\"name\":\"pc\",\"added\":$NOW,\"last_seen\":$NOW}]" \
        > $S/link/phones.json
    export DBUS_SYSTEM_BUS_ADDRESS=unix:path=/nonexistent
    $B/taunus-linkd --dir $S/link --socket $S/run/link.sock --uid $(id -u) --name Host &
    env -i HOME=$S/home XDG_RUNTIME_DIR=$S/run PATH=/nonexistent \
        DBUS_SYSTEM_BUS_ADDRESS=unix:path=/nonexistent \
        $B/taunus-companiond --socket $S/run/link.sock &

