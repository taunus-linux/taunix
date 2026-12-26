//! The software ISP for a raw sensor: one RGB pixel per 2x2 Bayer cell (half resolution, no
//! interpolation needed), black level, grey-world white balance, sRGB gamma, and the statistics
//! auto exposure needs.
//! Input is 10-bit packed Bayer (4 samples in 5 bytes); only the upper 8 bits of each sample are
//! used (the viewfinder needs no more). Each pair of lines is first unpacked into ordinary memory:
//! capture buffers are uncached.

/// How 4 samples share 5 bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Packing {
    /// MIPI CSI-2 RAW10 (what V4L2's p?AA formats mean): 4 high bytes, then one byte of the low
    /// bits
    #[default]
    Mipi,
    /// one little-endian bit stream, 10 bits per sample (MediaTek's receivers)
    Lsb,
}

impl Packing {
    pub fn parse(s: &str) -> Option<Packing> {
        match s {
            "mipi" => Some(Packing::Mipi),
            "lsb" => Some(Packing::Lsb),
            _ => None,
        }
    }

    /// The upper 8 bits of every sample of one line.
    pub fn unpack(self, line: &[u8], out: &mut [u8]) {
        for (g, o) in line.chunks_exact(5).zip(out.chunks_exact_mut(4)) {
            match self {
                Packing::Mipi => o.copy_from_slice(&g[..4]),
                Packing::Lsb => {
                    o[0] = (g[0] >> 2) | (g[1] << 6);
                    o[1] = (g[1] >> 4) | (g[2] << 4);
                    o[2] = (g[2] >> 6) | (g[3] << 2);
                    o[3] = g[4];
                }
            }
        }
    }
}

/// Where R, the two Gs and B sit in a 2x2 cell (index = row * 2 + column).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Order {
    r: usize,
    g: [usize; 2],
    b: usize,
}

impl Order {
    pub fn parse(s: &str) -> Option<Order> {
        let c: Vec<char> = s.chars().collect();
        if c.len() != 4 || c.iter().filter(|&&x| x == 'G').count() != 2 {
            return None;
        }
        let at = |x| c.iter().position(|&y| y == x);
        let g0 = at('G')?;
        let g1 = g0 + 1 + c[g0 + 1..].iter().position(|&y| y == 'G')?;
        Some(Order { r: at('R')?, g: [g0, g1], b: at('B')? })
    }
}

/// How the picture is turned for the screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Turn {
    /// clockwise, 0/90/180/270
    pub rotation: u16,
    /// mirrored left-right after turning (front cameras)
    pub mirror: bool,
}

/// Averages of the last frame, linear 0..1 after the black level.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Stats {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    /// share of cells with a clipped channel
    pub clipped: f32,
}

/// Where cell (x, y) of `cw`x`ch` lands in the turned picture, `ow` pixels wide:
/// pixel `start + x * dx + y * dy`. Returns (start, dx, dy).
fn placement(cw: usize, ch: usize, ow: usize, turn: Turn) -> (isize, isize, isize) {
    let (mut start, mut dx, mut dy): (isize, isize, isize) = match turn.rotation % 360 {
        90 => ((ch - 1) as isize, ow as isize, -1),
        180 => ((ch * cw - 1) as isize, -1, -(ow as isize)),
        270 => (((cw - 1) * ow) as isize, -(ow as isize), 1),
        _ => (0, 1, ow as isize),
    };
    if turn.mirror {
        // flip the output columns: x' = ow - 1 - x
        let (sx, sy) = (start % ow as isize, start / ow as isize);
        start = sy * ow as isize + (ow as isize - 1 - sx);
        let flip = |d: isize| if d.abs() == 1 { -d } else { d };
        dx = flip(dx);
        dy = flip(dy);
    }
    (start, dx, dy)
}

/// White balance gains and the output curves made from them.
pub struct Isp {
    pub order: Order,
    pub packing: Packing,
    pub turn: Turn,
    /// black level in 8-bit units
    black: u8,
    pub gains: [f32; 3],
    lut: [[u8; 256]; 3],
}

fn srgb(v: f32) -> f32 {
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

impl Isp {
    pub fn new(order: Order, packing: Packing, turn: Turn, black_level_10bit: u16) -> Isp {
        let mut isp = Isp {
            order,
            packing,
            turn,
            black: (black_level_10bit / 4).min(250) as u8,
            gains: [1.6, 1.0, 1.6],
            lut: [[0; 256]; 3],
        };
        isp.make_curves();
        isp
    }

    fn make_curves(&mut self) {
        let span = 255.0 - self.black as f32;
        for c in 0..3 {
            for v in 0..256 {
                let lin = ((v as f32 - self.black as f32) / span * self.gains[c]).clamp(0.0, 1.0);
                self.lut[c][v] = (srgb(lin) * 255.0 + 0.5) as u8;
            }
        }
    }

    /// Grey world: move the gains a step towards making the averages neutral.
    pub fn balance(&mut self, s: &Stats) {
        if s.g < 0.01 || s.r < 0.002 || s.b < 0.002 {
            return; // too dark to tell
        }
        let want = [(s.g / s.r).clamp(0.8, 4.0), 1.0, (s.g / s.b).clamp(0.8, 4.0)];
        for c in [0, 2] {
            self.gains[c] += (want[c] - self.gains[c]) * 0.2;
        }
        self.make_curves();
    }

    /// Output size for a sensor frame of `w`x`h`.
    pub fn out_size(&self, w: u32, h: u32) -> (u32, u32) {
        let (w, h) = (w / 2, h / 2);
        if self.turn.rotation % 180 == 90 {
            (h, w)
        } else {
            (w, h)
        }
    }

    /// Demosaic one packed frame (`stride` bytes per line, `w`x`h` samples) into `out` (RGB,
    /// out_size) and measure it.
    pub fn process(&self, raw: &[u8], stride: usize, w: u32, h: u32, out: &mut [u8]) -> Stats {
        let (cw, ch) = ((w / 2) as usize, (h / 2) as usize);
        let (ow, _) = self.out_size(w, h);
        let ow = ow as usize;
        assert!(out.len() >= cw * ch * 3 && raw.len() >= stride * h as usize);
        let (start, dx, dy) = placement(cw, ch, ow, self.turn);
        let black = self.black as u32;
        let (mut sr, mut sg, mut sb, mut clip) = (0u64, 0u64, 0u64, 0u32);
        let o = self.order;
        let mut rows = vec![0u8; 2 * w as usize];
        let (line, mut buf) = (stride.min(w as usize * 5 / 4), vec![0u8; 2 * stride]);
        for y in 0..ch {
            // one copy out of the uncached buffer (wide loads), then work in cached memory
            buf.copy_from_slice(&raw[2 * y * stride..(2 * y + 2) * stride]);
            let (r0, r1) = rows.split_at_mut(w as usize);
            self.packing.unpack(&buf[..line], r0);
            self.packing.unpack(&buf[stride..stride + line], r1);
            let mut at = start + y as isize * dy;
            for (x, (a, b)) in r0.chunks_exact(2).zip(r1.chunks_exact(2)).enumerate() {
                let cell = [a[0], a[1], b[0], b[1]];
                let (r, b) = (cell[o.r], cell[o.b]);
                let g = ((cell[o.g[0]] as u16 + cell[o.g[1]] as u16) / 2) as u8;
                if (x | y) & 3 == 0 {
                    sr += r as u64;
                    sg += g as u64;
                    sb += b as u64;
                    clip += (r.max(g).max(b) >= 250) as u32;
                }
                let p = at as usize * 3;
                out[p] = self.lut[0][r as usize];
                out[p + 1] = self.lut[1][g as usize];
                out[p + 2] = self.lut[2][b as usize];
                at += dx;
            }
        }
        let n = (cw.div_ceil(4) * ch.div_ceil(4)) as f32;
        let span = 255.0 - black as f32;
        let lin = |s: u64| ((s as f32 / n - black as f32) / span).max(0.0);
        Stats { r: lin(sr), g: lin(sg), b: lin(sb), clipped: clip as f32 / n }
    }
}

#[cfg(test)]
mod tests;
