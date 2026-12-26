//! Bring up the profile's capture path: every pad to the sensor mode, then the stream.
use crate::v4l2::{self, Stream, Subdev};
use std::path::Path;
use taunus_device::Capture;

const SYS: &str = "/sys/class/video4linux";
const BUFFERS: u32 = 4;

pub struct Pipeline {
    pub stream: Stream,
    /// exposure and gain live here
    pub sensor: Subdev,
}

/// "<entity name>:<pad>"
fn pad(spec: &str) -> Result<(&str, u32), String> {
    let (name, pad) = spec.rsplit_once(':').ok_or_else(|| format!("{spec}: no pad"))?;
    Ok((name, pad.parse().map_err(|_| format!("{spec}: bad pad"))?))
}

pub fn open(c: &Capture) -> Result<Pipeline, String> {
    let code =
        v4l2::bus_code(&c.bayer).ok_or_else(|| format!("unknown Bayer order {}", c.bayer))?;
    let fourcc = v4l2::packed_fourcc(&c.bayer).unwrap_or_default();
    let mut sensor = None;
    for spec in &c.pads {
        let (name, n) = pad(spec)?;
        let node = v4l2::node_named(Path::new(SYS), "v4l-subdev", name)
            .ok_or_else(|| format!("{name}: not found"))?;
        let sd = Subdev::open(&node)?;
        sd.set_format(n, c.width, c.height, code).map_err(|e| format!("{name}: {e}"))?;
        sensor.get_or_insert(sd);
    }
    let sensor = sensor.ok_or("no pads in the profile")?;
    let video = v4l2::node_named(Path::new(SYS), "video", &c.video)
        .ok_or_else(|| format!("{}: not found", c.video))?;
    let stream = Stream::open(&video, c.width, c.height, fourcc, BUFFERS)?;
    Ok(Pipeline { stream, sensor })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pads() {
        assert_eq!(pad("ov13855 2-0036:0"), Ok(("ov13855 2-0036", 0)));
        assert_eq!(pad("1a040000.seninf:4"), Ok(("1a040000.seninf", 4)));
        assert!(pad("seninf").is_err() && pad("seninf:x").is_err());
    }
}
