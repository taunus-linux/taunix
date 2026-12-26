//! The parity app in Rust. No Rust generator exists, so this speaks the clockd JSON-line protocol
//! directly. It runs the fixed sequence from spec.md and prints the canonical rendering of the
//! state after each step.
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Lines, Write};
use std::os::unix::net::UnixStream;

struct Client {
    out: UnixStream,
    lines: Lines<BufReader<UnixStream>>,
}

impl Client {
    fn connect(path: &str) -> Self {
        let out = UnixStream::connect(path).expect("connect");
        let lines = BufReader::new(out.try_clone().expect("clone")).lines();
        Client { out, lines }
    }

    fn send(&mut self, req: Value) {
        writeln!(self.out, "{req}").expect("write");
        self.out.flush().expect("flush");
    }

    fn state(&mut self) -> Value {
        loop {
            let line = self.lines.next().expect("eof").expect("read");
            if line.trim().is_empty() {
                continue;
            }
            return serde_json::from_str(&line).expect("json");
        }
    }
}

fn n(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        _ => v.to_string(),
    }
}

fn render(label: &str, state: &Value) -> String {
    let c = &state["clock"];
    let mut s = format!("== {label} ==\nalarms:\n");
    let mut alarms: Vec<&Value> = c["alarms"].as_array().unwrap().iter().collect();
    alarms.sort_by_key(|a| a["id"].as_u64().unwrap_or(0));
    if alarms.is_empty() {
        s.push_str("  (none)\n");
    }
    let letters = ["M", "T", "W", "T", "F", "S", "S"];
    for a in alarms {
        let days: String = a["days"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(i, d)| if d.as_bool().unwrap_or(false) { letters[i] } else { "." })
            .collect();
        s.push_str(&format!(
            "  id={} {:02}:{:02} on={} days={} label={}\n",
            a["id"].as_u64().unwrap_or(0),
            a["hour"].as_u64().unwrap_or(0),
            a["minute"].as_u64().unwrap_or(0),
            a["on"].as_bool().unwrap_or(false),
            days,
            a["label"].as_str().unwrap_or(""),
        ));
    }
    let t = &c["timer"];
    s.push_str(&if t.is_null() {
        "timer: none\n".into()
    } else {
        let (total, end) = (n(&t["total_ms"]), n(&t["end_ms"]));
        format!("timer: total={total} end={end} left={}\n", n(&t["left_ms"]))
    });
    let sw = &c["stopwatch"];
    s.push_str(&if sw.is_null() {
        "stopwatch: none\n".into()
    } else {
        format!(
            "stopwatch: since={} acc={} laps={}\n",
            n(&sw["since_ms"]),
            n(&sw["acc_ms"]),
            sw["laps"].as_array().map(|l| l.len()).unwrap_or(0)
        )
    });
    let r = &c["ringing"];
    s.push_str(&if r.is_null() {
        "ringing: none\n".into()
    } else {
        let kind = r["kind"].as_str().unwrap_or("");
        format!("ringing: {kind} {}\n", r["label"].as_str().unwrap_or(""))
    });
    s.push_str(&format!("now={}", n(&state["now"])));
    s
}

fn main() {
    let path = std::env::args().nth(1).expect("socket path");
    let mut c = Client::connect(&path);
    let mut blocks = Vec::new();

    let state = c.state();
    blocks.push(render("connect", &state));

    let weekdays = [true, true, true, true, true, false, false];
    c.send(json!({ "alarm": {
        "id": 0, "hour": 6, "minute": 30, "days": weekdays,
        "label": "Wake up", "ringtone": "", "on": true,
    } }));
    blocks.push(render("add wake", &c.state()));

    let weekend = [false, false, false, false, false, true, true];
    c.send(json!({ "alarm": {
        "id": 0, "hour": 7, "minute": 0, "days": weekend,
        "label": "Weekend", "ringtone": "", "on": true,
    } }));
    let state = c.state();
    blocks.push(render("add weekend", &state));

    c.send(json!({ "timer": "start", "ms": 60000 }));
    blocks.push(render("timer", &c.state()));

    c.send(json!({ "stopwatch": "start" }));
    blocks.push(render("stopwatch", &c.state()));

    c.send(json!({ "timer": "pause" }));
    blocks.push(render("pause timer", &c.state()));

    let alarms = state["clock"]["alarms"].as_array().unwrap();
    let first = alarms.iter().map(|a| a["id"].as_u64().unwrap_or(0)).min().unwrap_or(0);
    c.send(json!({ "delete": first }));
    blocks.push(render("delete wake", &c.state()));

    println!("{}", blocks.join("\n\n"));
}
