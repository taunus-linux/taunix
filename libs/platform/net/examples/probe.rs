//! Print Wi-Fi / Bluetooth state for a few seconds (passive: no agents). `probe scan` also scans.
fn main() {
    let net = taunus_net::start_with(false, |e| match e {
        taunus_net::Event::Wifi(w) => {
            println!(
                "wifi: available {} powered {} scanning {} connected {:?}",
                w.available, w.powered, w.scanning, w.connected
            );
            for n in w.networks.iter().take(6) {
                println!(
                    "  {:>6.1} dBm  {:5}  known {:5}  conn {:5}  {}",
                    n.dbm, n.kind, n.known, n.connected, n.name
                );
            }
        }
        taunus_net::Event::Bluetooth(b) => {
            println!(
                "bt: available {} powered {} discovering {} devices {}",
                b.available,
                b.powered,
                b.discovering,
                b.devices.len()
            );
            for d in b.devices.iter().take(6) {
                println!(
                    "  {:4} dBm  paired {:5} conn {:5}  {} ({})",
                    d.rssi, d.paired, d.connected, d.name, d.icon
                );
            }
        }
        e => println!("{e:?}"),
    });
    if std::env::args().any(|a| a == "scan") {
        net.wifi_scan();
    }
    std::thread::sleep(std::time::Duration::from_secs(6));
}
