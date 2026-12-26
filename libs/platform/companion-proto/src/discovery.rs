//! How a phone finds a device. Identity never comes from here, only from the pinned certificate.

/// Wi-Fi: avahi publishes this type, TXT `v=<protocol version>`.
pub const MDNS_TYPE: &str = "_taunus._tcp";
pub const TCP_PORT: u16 = 5790;

/// Bluetooth LE: the device advertises service data under this UUID ([`advert`]); its name is the
/// advertised local name (scan response).
pub const BLE_SERVICE_UUID: &str = "9f1c7a52-3b0e-4d5a-9c41-6a7461756e75";

/// The service data: protocol version (1 byte), then the L2CAP PSM to connect to (2 bytes, little
/// endian).
pub fn advert(version: u8, psm: u16) -> [u8; 3] {
    let p = psm.to_le_bytes();
    [version, p[0], p[1]]
}

/// (version, psm); extra bytes of a later version are ignored.
pub fn read_advert(data: &[u8]) -> Option<(u8, u16)> {
    match data {
        [v, a, b, ..] => Some((*v, u16::from_le_bytes([*a, *b]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advert_round_trip() {
        assert_eq!(read_advert(&advert(1, 0x0083)), Some((1, 0x83)));
        assert_eq!(read_advert(&[1, 2]), None);
    }
}
