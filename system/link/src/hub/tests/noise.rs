//! Random input on what a stranger reaches: framing, parsing, the code exchange (docs/COMPANION.md 11, risk 1).
//! Seeded, so a failure repeats. Not coverage-guided fuzzing.
use super::*;
use taunus_companion_proto::frame::LineDecoder;
use taunus_companion_proto::ToDevice;

struct Rng(u64);

impl Rng {
    fn next(&mut self, below: usize) -> usize {
        // xorshift64
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % below as u64) as usize
    }
}

const PIECES: [&str; 24] = [
    "{",
    "}",
    "[",
    "]",
    "\"",
    ":",
    ",",
    "id",
    "m",
    "p",
    "hello",
    "name",
    "code.start",
    "code.pake",
    "code.confirm",
    "msg",
    "mac",
    "put",
    "get",
    "-1",
    "1e999",
    "null",
    "\\u0000",
    "AAAAAAAA",
];

fn junk(r: &mut Rng) -> String {
    (0..r.next(30)).map(|_| PIECES[r.next(PIECES.len())]).collect()
}

fn value(r: &mut Rng, depth: usize) -> Value {
    match r.next(if depth > 2 { 5 } else { 7 }) {
        0 => Value::Null,
        1 => json!(r.next(1 << 30) as i64 - (1 << 29)),
        2 => json!(junk(r)),
        3 => json!(B64.encode(junk(r))),
        4 => json!("A".repeat(r.next(5000))),
        5 => (0..r.next(4)).map(|_| value(r, depth + 1)).collect(),
        _ => {
            let keys = ["msg", "mac", "name", "key", "action", "text", "flow", "path", "id", "on"];
            Value::Object(
                (0..r.next(4))
                    .map(|_| (keys[r.next(keys.len())].to_string(), value(r, depth + 1)))
                    .collect(),
            )
        }
    }
}

#[test]
fn random_bytes_into_the_decoder_and_the_parser() {
    let mut r = Rng(0x7461756e);
    for _ in 0..2000 {
        let mut d = LineDecoder::default();
        for _ in 0..8 {
            let bytes: Vec<u8> = match r.next(3) {
                0 => (0..r.next(200)).map(|_| r.next(256) as u8).collect(),
                1 => junk(&mut r).into_bytes(),
                _ => b"\n".to_vec(),
            };
            d.push(&bytes);
            loop {
                match d.next_line() {
                    Ok(Some(l)) => {
                        let _ = ToDevice::parse(&l);
                        let _ = taunus_companion_proto::transfer::Header::parse(&l);
                    }
                    _ => break,
                }
            }
        }
    }
}

#[test]
fn a_stranger_sending_nonsense_stays_a_stranger() {
    let mut r = Rng(0x636f6d70);
    let mut e = Env::claimed();
    let methods: Vec<&str> = role::methods().collect();
    let mut p = e.connect(9, Link::Bluetooth);
    let start = Instant::now();
    for i in 0..20_000u64 {
        // past the rate limit now and then
        let now = start + Duration::from_millis(i * 50);
        let alive = if r.next(4) == 0 {
            let line = junk(&mut r);
            e.hub.line(p.conn, &line, now)
        } else {
            let m = if r.next(2) == 0 {
                ["code.start", "code.pake", "code.confirm"][r.next(3)]
            } else {
                methods[r.next(methods.len())]
            };
            let params = value(&mut r, 0);
            e.hub.request(p.conn, Some(i as u32), m, params, now);
            true
        };
        p.drain();
        // nothing of it reaches the session
        assert!(drain(&mut e.daemon).iter().all(|m| !matches!(m, FromLink::Request { .. })));
        assert!(drain(&mut e.shell)
            .iter()
            .all(|m| !matches!(m, FromLink::Request { .. } | FromLink::Pair(_))));
        if !alive {
            p = e.connect(9, Link::Bluetooth);
        }
    }
    // no phone was remembered
    assert!(e.hub.phones(None).is_empty());
}
