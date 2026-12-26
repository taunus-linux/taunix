//! The codes for raw Bayer formats and the ids of the sensor controls.

/// MEDIA_BUS_FMT_S????10_1X10 for each colour order
pub fn bus_code(bayer: &str) -> Option<u32> {
    Some(match bayer {
        "BGGR" => 0x3007,
        "GBRG" => 0x300e,
        "GRBG" => 0x300a,
        "RGGB" => 0x300f,
        _ => return None,
    })
}
/// 10-bit packed Bayer (4 pixels in 5 bytes) for each colour order: pBAA pGAA pgAA pRAA
pub fn packed_fourcc(bayer: &str) -> Option<u32> {
    let f = |s: &[u8; 4]| u32::from_le_bytes(*s);
    Some(match bayer {
        "BGGR" => f(b"pBAA"),
        "GBRG" => f(b"pGAA"),
        "GRBG" => f(b"pgAA"),
        "RGGB" => f(b"pRAA"),
        _ => return None,
    })
}

pub const CID_EXPOSURE: u32 = 0x0098_0911;
pub const CID_ANALOGUE_GAIN: u32 = 0x009e_0903;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fourccs() {
        assert_eq!(packed_fourcc("BGGR"), Some(u32::from_le_bytes(*b"pBAA")));
    }
}
