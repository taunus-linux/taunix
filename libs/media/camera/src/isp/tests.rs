use super::*;

/// A packed BGGR frame of w x h whose every cell is (b, g, r) in 8-bit values
/// (10-bit: value * 4 + 1).
fn packed(
    w: usize,
    h: usize,
    packing: Packing,
    f: impl Fn(usize, usize) -> (u8, u8, u8),
) -> (Vec<u8>, usize) {
    let stride = w * 5 / 4;
    let mut raw = vec![0u8; stride * h];
    for y in 0..h {
        for x in 0..w {
            let (b, g, r) = f(x / 2, y / 2);
            let v = match (y % 2, x % 2) {
                (0, 0) => b,
                (1, 1) => r,
                _ => g,
            } as u16
                * 4
                + 1;
            let line = &mut raw[y * stride..];
            match packing {
                Packing::Mipi => {
                    line[(x / 4) * 5 + x % 4] = (v >> 2) as u8;
                    line[(x / 4) * 5 + 4] |= ((v & 3) << ((x % 4) * 2)) as u8;
                }
                Packing::Lsb => {
                    let bit = x * 10;
                    let both = (v as u32) << (bit % 8);
                    for k in 0..3 {
                        if let Some(byte) = line.get_mut(bit / 8 + k) {
                            *byte |= (both >> (8 * k)) as u8;
                        }
                    }
                }
            }
        }
    }
    (raw, stride)
}

fn frame(w: usize, h: usize, f: impl Fn(usize, usize) -> (u8, u8, u8)) -> (Vec<u8>, usize) {
    packed(w, h, Packing::Mipi, f)
}

#[test]
fn packings() {
    for p in [Packing::Mipi, Packing::Lsb] {
        let (raw, _) = packed(8, 2, p, |x, _| (10 + x as u8, 100 + x as u8, 200 + x as u8));
        let mut out = [0u8; 8];
        p.unpack(&raw[..10], &mut out);
        assert_eq!(out, [10, 100, 11, 101, 12, 102, 13, 103], "{p:?}");
    }
    // the device's black frame: four samples of 64 (10-bit) per group
    let mut out = [0u8; 4];
    Packing::Lsb.unpack(&[64, 0, 1, 4, 16], &mut out);
    assert_eq!(out, [16; 4]);
    assert_eq!(Packing::parse("lsb"), Some(Packing::Lsb));
}

#[test]
fn orders() {
    assert_eq!(Order::parse("BGGR"), Some(Order { r: 3, g: [1, 2], b: 0 }));
    assert_eq!(Order::parse("GRBG"), Some(Order { r: 1, g: [0, 3], b: 2 }));
    assert_eq!(Order::parse("RGB"), None);
    assert_eq!(Order::parse("RRGB"), None);
}

#[test]
fn colours_land_in_the_right_channels() {
    let (raw, stride) = frame(8, 4, |_, _| (40, 120, 250));
    let mut isp = Isp::new(Order::parse("BGGR").unwrap(), Packing::Mipi, Turn::default(), 0);
    isp.gains = [1.0; 3];
    isp.make_curves();
    let mut out = vec![0; 4 * 2 * 3];
    let s = isp.process(&raw, stride, 8, 4, &mut out);
    assert!(out[0] > out[1] && out[1] > out[2], "{:?}", &out[..3]);
    assert!((s.r - 250.0 / 255.0).abs() < 0.01 && (s.b - 40.0 / 255.0).abs() < 0.01);
    assert_eq!(s.clipped, 1.0);
}

#[test]
fn turning_and_mirroring() {
    // 4x2 cells, value = cell number, read back through the green channel
    let (raw, stride) = frame(8, 4, |x, y| (0, (y * 4 + x) as u8 * 20 + 10, 0));
    let mut isp = Isp::new(Order::parse("BGGR").unwrap(), Packing::Mipi, Turn::default(), 0);
    isp.gains = [1.0; 3];
    let grid = |isp: &Isp| {
        let (w, h) = isp.out_size(8, 4);
        let mut out = vec![0; (w * h * 3) as usize];
        isp.process(&raw, stride, 8, 4, &mut out);
        let ids: Vec<u8> = out.chunks(3).map(|p| p[1]).collect();
        (w, ids)
    };
    let id = |isp: &mut Isp, rotation, mirror| {
        isp.turn = Turn { rotation, mirror };
        isp.make_curves();
        let (w, g) = grid(isp);
        // map the curve back to cell numbers by order of brightness
        let mut sorted = g.clone();
        sorted.sort();
        (w, g.iter().map(|v| sorted.iter().position(|s| s == v).unwrap()).collect::<Vec<_>>())
    };
    // cells: 0 1 2 3 / 4 5 6 7
    assert_eq!(id(&mut isp, 0, false), (4, vec![0, 1, 2, 3, 4, 5, 6, 7]));
    assert_eq!(id(&mut isp, 0, true), (4, vec![3, 2, 1, 0, 7, 6, 5, 4]));
    assert_eq!(id(&mut isp, 180, false), (4, vec![7, 6, 5, 4, 3, 2, 1, 0]));
    assert_eq!(id(&mut isp, 90, false), (2, vec![4, 0, 5, 1, 6, 2, 7, 3]));
    assert_eq!(id(&mut isp, 270, false), (2, vec![3, 7, 2, 6, 1, 5, 0, 4]));
    assert_eq!(id(&mut isp, 90, true), (2, vec![0, 4, 1, 5, 2, 6, 3, 7]));
}

#[test]
fn grey_world_moves_towards_neutral() {
    let mut isp = Isp::new(Order::parse("BGGR").unwrap(), Packing::Mipi, Turn::default(), 0);
    let s = Stats { r: 0.1, g: 0.2, b: 0.05, clipped: 0.0 };
    for _ in 0..60 {
        isp.balance(&s);
    }
    assert!(
        (isp.gains[0] - 2.0).abs() < 0.01 && (isp.gains[2] - 4.0).abs() < 0.01,
        "{:?}",
        isp.gains
    );
}
