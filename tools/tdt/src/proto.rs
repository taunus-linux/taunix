//! Wire protocol. Everything is a frame: `kind: u8, len: u32 (big endian), payload`.
//!
//! ```text
//! server -> Hello   [version, role (`u` user / `r` root), device key(32), device nonce(32)]
//! client -> Auth    [public key(32), client nonce(32), signature(64) over keys::client_message]
//! server -> Proof   [signature(64) by the device key over keys::device_message]
//! server -> Ok | Deny | Wait (key unknown: the user is being asked on the device; Ok/Deny follows)
//! client -> Req     "<verb> <args>\n<body>"
//!                   verbs: exec, shell, screenshot, input, type, info, push, pull, control,
//!                   layout, reboot, shutdown
//! server -> Data (stdout / PNG / text) | Err (stderr) ... Exit [code: i32 BE]
//! client -> Stdin | Resize "<cols> <rows>" | Eof     while a shell or exec runs
//! ```
//! The computer remembers each device's daemon keys (keys::pin) and goes on only when the Proof
//! checks out. The root daemon has a port below 1024: no program of the session user can listen
//! there instead.
use std::io::{self, Read, Write};

pub const PORT: u16 = 5788;
pub const ROOT_PORT: u16 = 578;
pub const VERSION: u8 = 2;
pub const AUTH_TAG: &[u8] = b"tdt-auth-v2";
pub const HOST_TAG: &[u8] = b"tdt-host-v2";
pub const ROLE_USER: u8 = b'u';
pub const ROLE_ROOT: u8 = b'r';
const MAX_FRAME: usize = 64 << 20;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Kind {
    Hello = 1,
    Auth = 2,
    Wait = 3,
    Ok = 4,
    Deny = 5,
    Req = 6,
    Data = 7,
    Err = 8,
    Exit = 9,
    Stdin = 10,
    Resize = 11,
    Eof = 12,
    Proof = 13,
}

impl Kind {
    pub fn from_u8(b: u8) -> Option<Kind> {
        use Kind::*;
        Some(match b {
            1 => Hello,
            2 => Auth,
            3 => Wait,
            4 => Ok,
            5 => Deny,
            6 => Req,
            7 => Data,
            8 => Err,
            9 => Exit,
            10 => Stdin,
            11 => Resize,
            12 => Eof,
            13 => Proof,
            _ => return None,
        })
    }
}

pub fn write_frame<W: Write>(w: &mut W, kind: Kind, payload: &[u8]) -> io::Result<()> {
    let mut buf = Vec::with_capacity(5 + payload.len());
    buf.push(kind as u8);
    buf.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    buf.extend_from_slice(payload);
    w.write_all(&buf)?;
    w.flush()
}

pub fn read_frame<R: Read>(r: &mut R) -> io::Result<(Kind, Vec<u8>)> {
    let mut head = [0u8; 5];
    r.read_exact(&mut head)?;
    let kind = Kind::from_u8(head[0])
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "unknown frame"))?;
    let len = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if len > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "frame too large"));
    }
    let mut payload = vec![0u8; len];
    r.read_exact(&mut payload)?;
    Ok((kind, payload))
}

pub fn exit_payload(code: i32) -> [u8; 4] {
    code.to_be_bytes()
}

pub fn exit_code(payload: &[u8]) -> i32 {
    payload.get(..4).map(|b| i32::from_be_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip() {
        let mut buf = Vec::new();
        write_frame(&mut buf, Kind::Data, b"hello").unwrap();
        write_frame(&mut buf, Kind::Exit, &exit_payload(-3)).unwrap();
        let mut r = &buf[..];
        assert_eq!(read_frame(&mut r).unwrap(), (Kind::Data, b"hello".to_vec()));
        let (k, p) = read_frame(&mut r).unwrap();
        assert_eq!((k, exit_code(&p)), (Kind::Exit, -3));
    }

    #[test]
    fn rejects_garbage() {
        assert!(read_frame(&mut &[99u8, 0, 0, 0, 0][..]).is_err());
        assert!(read_frame(&mut &[7u8, 0xff, 0xff, 0xff, 0xff][..]).is_err());
    }
}
