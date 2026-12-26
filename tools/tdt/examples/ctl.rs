//! Dev tool: feed control lines from stdin to a device (`printf 'm 0.5 0.5\n' | cargo run --example
//! ctl`), and save frames: `frame <file>` writes the next JPEG there. Lines starting with `sleep N`
//! wait N ms.
use std::io::{BufRead, Read};
use std::net::TcpStream;
use tdt::proto::{read_frame, write_frame, Kind};

fn main() {
    let host = std::env::var("TDT_HOST").unwrap_or_else(|_| "172.16.42.1".into());
    let mut s = TcpStream::connect(format!("{host}:5788")).unwrap();
    let (_, hello) = read_frame(&mut s).unwrap();
    let key = tdt::keys::host_key().unwrap();
    let sig = tdt::keys::sign(&key, &hello[1..]);
    write_frame(&mut s, Kind::Auth, &[&key.verifying_key().to_bytes()[..], &sig[..]].concat())
        .unwrap();
    assert_eq!(read_frame(&mut s).unwrap().0, Kind::Ok);
    write_frame(&mut s, Kind::Req, b"control\n").unwrap();
    for line in std::io::stdin().lock().lines().map(|l| l.unwrap()) {
        if let Some(ms) = line.strip_prefix("sleep ") {
            std::thread::sleep(std::time::Duration::from_millis(ms.parse().unwrap()));
        } else if let Some(file) = line.strip_prefix("frame ") {
            write_frame(&mut s, Kind::Stdin, b"frame\n").unwrap();
            loop {
                match read_frame(&mut s).unwrap() {
                    (Kind::Data, jpeg) => {
                        std::fs::write(file, jpeg).unwrap();
                        break;
                    }
                    (k, p) => eprintln!("{k:?} {}", String::from_utf8_lossy(&p)),
                }
            }
        } else {
            write_frame(&mut s, Kind::Stdin, format!("{line}\n").as_bytes()).unwrap();
        }
    }
    write_frame(&mut s, Kind::Eof, b"").unwrap();
    let _ = s.read(&mut [0u8; 1]);
}
