//! The phone's stream in PipeWire (`bluez_input.*`) at full volume, so that the speaker's level is
//! the only one.
use std::process::Command;

/// The ids of the Bluetooth input streams in `pw-dump`'s output.
fn inputs(dump: &str) -> serde_json::Result<Vec<u64>> {
    let objects: Vec<serde_json::Value> = serde_json::from_str(dump)?;
    Ok(objects
        .iter()
        .filter(|o| o["type"] == "PipeWire:Interface:Node")
        .filter(|o| {
            o["info"]["props"]["node.name"].as_str().is_some_and(|n| n.starts_with("bluez_input."))
        })
        .filter_map(|o| o["id"].as_u64())
        .collect())
}

/// What `program` printed; a failure to run it or a failed exit is an error.
fn output(program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(program).args(args).output().map_err(|e| format!("{program}: {e}"))?;
    if !out.status.success() {
        return Err(format!("{program} {}: {}", args.join(" "), out.status));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn set_full(id: &str) -> Result<(), String> {
    let volume = output("wpctl", &["get-volume", id])?;
    if taunus_core::hw::parse_wpctl_volume(&volume).is_some_and(|v| v < 0.999) {
        eprintln!("taunus-castd: phone stream {id} to full volume");
        output("wpctl", &["set-volume", id, "1.0"])?;
        output("wpctl", &["set-mute", id, "0"])?;
    }
    Ok(())
}

/// True when there was a stream to set.
pub fn bluetooth_input_full() -> bool {
    let ids =
        output("pw-dump", &[]).and_then(|dump| inputs(&dump).map_err(|e| format!("pw-dump: {e}")));
    let ids = match ids {
        Ok(ids) => ids,
        Err(e) => {
            eprintln!("taunus-castd: {e}");
            return false;
        }
    };
    for id in &ids {
        if let Err(e) = set_full(&id.to_string()) {
            eprintln!("taunus-castd: {e}");
        }
    }
    !ids.is_empty()
}

#[cfg(test)]
mod tests {
    #[test]
    fn finds_the_phone_stream() {
        let dump = r#"[
            {"id": 50, "type": "PipeWire:Interface:Node", 
             "info": {"props": {"node.name": "alsa_output.speaker"}}},
            {"id": 71, "type": "PipeWire:Interface:Node", 
             "info": {"props": {"node.name": "bluez_input.BC_27_7A_0A_27_D1.2"}}},
            {"id": 72, "type": "PipeWire:Interface:Device", 
             "info": {"props": {"node.name": "bluez_input.x"}}}
        ]"#;
        assert_eq!(super::inputs(dump).unwrap(), vec![71]);
        assert!(super::inputs("not json").is_err());
    }
}
