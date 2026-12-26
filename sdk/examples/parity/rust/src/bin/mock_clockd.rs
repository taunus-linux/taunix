//! A deterministic stand-in for taunus-clockd, so the three language apps print reproducible
//! output. `now` is fixed to 0 and alarm ids are handed out 1, 2, … in order. It serves one
//! connection, then exits. Protocol: JSON lines on a Unix socket. On connect and after every
//! request it sends the whole state.
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;

struct Clock {
    alarms: Vec<Value>,
    next_id: u64,
    timer: Value,
    stopwatch: Value,
}

impl Clock {
    fn new() -> Self {
        Clock {
            alarms: Vec::new(),
            next_id: 1,
            timer: Value::Null,
            stopwatch: json!({ "since_ms": null, "acc_ms": 0, "laps": [] }),
        }
    }

    fn state(&self) -> Value {
        json!({
            "clock": {
                "alarms": self.alarms,
                "timer": self.timer,
                "timer_ringtone": "",
                "stopwatch": self.stopwatch,
                "snoozed": [],
                "ringing": null,
            },
            "now": 0,
        })
    }

    fn apply(&mut self, req: &Value) {
        if let Some(alarm) = req.get("alarm") {
            let mut a = alarm.clone();
            let id = alarm.get("id").and_then(Value::as_u64).unwrap_or(0);
            let id = if id == 0 {
                let n = self.next_id;
                self.next_id += 1;
                n
            } else {
                id
            };
            a["id"] = json!(id);
            match self.alarms.iter().position(|x| x["id"] == json!(id)) {
                Some(i) => self.alarms[i] = a,
                None => self.alarms.push(a),
            }
        } else if let Some(id) = req.get("delete").and_then(Value::as_u64) {
            self.alarms.retain(|x| x["id"] != json!(id));
        } else if let Some(t) = req.get("timer").and_then(Value::as_str) {
            match t {
                "start" => {
                    let ms = req.get("ms").and_then(Value::as_i64).unwrap_or(0);
                    self.timer = json!({ "total_ms": ms, "end_ms": ms, "left_ms": 0 });
                }
                "pause" => {
                    let total = self.timer.get("total_ms").cloned().unwrap_or(json!(0));
                    self.timer = json!({ "total_ms": total, "end_ms": null, "left_ms": total });
                }
                "cancel" => self.timer = Value::Null,
                _ => {}
            }
        } else if let Some(s) = req.get("stopwatch").and_then(Value::as_str) {
            match s {
                "start" => self.stopwatch = json!({ "since_ms": 0, "acc_ms": 0, "laps": [] }),
                "reset" => self.stopwatch = json!({ "since_ms": null, "acc_ms": 0, "laps": [] }),
                _ => {}
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let sock = &args[1];
    let _ = std::fs::remove_file(sock);
    let listener = UnixListener::bind(sock).expect("bind");
    let wire = args.get(2).map(|p| std::fs::File::create(p).expect("wirelog"));
    let (stream, _) = listener.accept().expect("accept");
    let mut out = stream.try_clone().expect("clone");
    let mut wire = wire;
    let mut clock = Clock::new();
    writeln!(out, "{}", clock.state()).expect("write");
    out.flush().expect("flush");
    for line in BufReader::new(stream).lines() {
        let line = match line {
            Ok(l) if !l.trim().is_empty() => l,
            Ok(_) => continue,
            Err(e) => {
                eprintln!("mock-clockd: read: {e}");
                break;
            }
        };
        if let Some(w) = wire.as_mut() {
            writeln!(w, "{line}").expect("wirelog");
        }
        let req: Value = serde_json::from_str(&line).expect("json");
        clock.apply(&req);
        writeln!(out, "{}", clock.state()).expect("write");
        out.flush().expect("flush");
    }
}
