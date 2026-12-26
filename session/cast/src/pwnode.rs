//! The phone's stream in PipeWire (`bluez_input.*`) at full volume, so that the speaker's level is the only one.
use std::process::Command;

/// The ids of the Bluetooth input streams in `pw-dump`'s output.
fn inputs(dump: &str) -> Vec<u64> {
    let Ok(serde_json::Value::Array(objects)) = serde_json::from_str(dump) else {
        return Vec::new();
    };
    objects
        .iter()
        .filter(|o| o["type"] == "PipeWire:Interface:Node")
        .filter(|o| {
            o["info"]["props"]["node.name"].as_str().is_some_and(|n| n.starts_with("bluez_input."))
        })
        .filter_map(|o| o["id"].as_u64())
        .collect()
}

/// True when there was a stream to set.
pub fn bluetooth_input_full() -> bool {
    let Ok(out) = Command::new("pw-dump").output() else { return false };
    let ids = inputs(&String::from_utf8_lossy(&out.stdout));
    for id in &ids {
        let id = id.to_string();
        let now = Command::new("wpctl")
            .args(["get-volume", &id])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string());
        if now.ok().and_then(|o| taunus_core::hw::parse_wpctl_volume(&o)).is_some_and(|v| v < 0.999)
        {
            eprintln!("taunus-castd: phone stream {id} to full volume");
            let _ = Command::new("wpctl").args(["set-volume", &id, "1.0"]).status();
            let _ = Command::new("wpctl").args(["set-mute", &id, "0"]).status();
        }
    }
    !ids.is_empty()
}

#[cfg(test)]
mod tests {
    #[test]
    fn finds_the_phone_stream() {
        let dump = r#"[
            {"id": 50, "type": "PipeWire:Interface:Node", "info": {"props": {"node.name": "alsa_output.speaker"}}},
            {"id": 71, "type": "PipeWire:Interface:Node", "info": {"props": {"node.name": "bluez_input.BC_27_7A_0A_27_D1.2"}}},
            {"id": 72, "type": "PipeWire:Interface:Device", "info": {"props": {"node.name": "bluez_input.x"}}}
        ]"#;
        assert_eq!(super::inputs(dump), vec![71]);
        assert!(super::inputs("not json").is_empty());
    }
}
