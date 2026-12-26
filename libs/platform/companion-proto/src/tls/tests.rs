use super::*;
use rustls::{ClientConnection, ServerConnection};
use std::io::{Read, Write};

type Pair = (ClientConnection, ServerConnection);

fn handshake(
    phone: &Identity,
    device: &Identity,
    pin: Option<Fingerprint>,
) -> Result<Pair, rustls::Error> {
    let name = ServerName::try_from(SERVER_NAME).unwrap();
    let mut c = ClientConnection::new(client_config(phone, pin)?, name)?;
    let mut s = ServerConnection::new(server_config(device)?)?;
    for _ in 0..8 {
        pump(&mut c, &mut s)?;
    }
    assert!(!c.is_handshaking() && !s.is_handshaking());
    Ok((c, s))
}

fn pump(c: &mut ClientConnection, s: &mut ServerConnection) -> Result<(), rustls::Error> {
    let mut buf = Vec::new();
    while c.wants_write() {
        c.write_tls(&mut buf).unwrap();
    }
    let mut r = &buf[..];
    while !r.is_empty() {
        s.read_tls(&mut r).unwrap();
        s.process_new_packets()?;
    }
    let mut buf = Vec::new();
    while s.wants_write() {
        s.write_tls(&mut buf).unwrap();
    }
    let mut r = &buf[..];
    while !r.is_empty() {
        c.read_tls(&mut r).unwrap();
        c.process_new_packets()?;
    }
    Ok(())
}

#[test]
fn both_sides_know_who_they_talk_to() {
    let (phone, device) = (Identity::generate().unwrap(), Identity::generate().unwrap());
    let (mut c, mut s) = handshake(&phone, &device, Some(device.fingerprint())).unwrap();
    assert_eq!(peer(&c), Some(device.fingerprint()));
    assert_eq!(peer(&s), Some(phone.fingerprint()));
    assert_eq!(exporter(&c).unwrap(), exporter(&s).unwrap());
    c.writer().write_all(b"hi").unwrap();
    pump(&mut c, &mut s).unwrap();
    let mut got = [0; 2];
    s.reader().read_exact(&mut got).unwrap();
    assert_eq!(&got, b"hi");
    // two connections never share an exporter
    let (c2, _) = handshake(&phone, &device, None).unwrap();
    assert_ne!(exporter(&c).unwrap(), exporter(&c2).unwrap());
}

#[test]
fn another_device_is_refused() {
    let (phone, device) = (Identity::generate().unwrap(), Identity::generate().unwrap());
    let other = Identity::generate().unwrap().fingerprint();
    assert!(handshake(&phone, &device, Some(other)).is_err());
}
