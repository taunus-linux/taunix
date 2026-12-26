//! Which element a direction key moves to: Android's FocusFinder rule. Pure geometry, so it is
//! tested here and reused by Rust-drawn surfaces (the TV keyboard).
//!
//! A candidate must lie in the direction. Candidates overlapping the source's beam (its extent
//! across the direction) win (going up or down, always over one in another column); then the
//! smallest 13·major² + minor²; ties go to the earlier candidate (reading order).
use crate::Dir;

/// A rectangle in window coordinates (logical pixels).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    fn l(&self) -> f32 {
        self.x
    }
    fn r(&self) -> f32 {
        self.x + self.w
    }
    fn t(&self) -> f32 {
        self.y
    }
    fn b(&self) -> f32 {
        self.y + self.h
    }
    pub fn cx(&self) -> f32 {
        self.x + self.w / 2.0
    }
    pub fn cy(&self) -> f32 {
        self.y + self.h / 2.0
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.l() && x < self.r() && y >= self.t() && y < self.b()
    }
    /// They share some area (touching edges do not count).
    pub fn overlaps(&self, o: &Rect) -> bool {
        self.l() < o.r() && o.l() < self.r() && self.t() < o.b() && o.t() < self.b()
    }
    pub fn intersect(&self, o: &Rect) -> Rect {
        let (l, t) = (self.l().max(o.l()), self.t().max(o.t()));
        let (r, b) = (self.r().min(o.r()), self.b().min(o.b()));
        Rect::new(l, t, (r - l).max(0.0), (b - t).max(0.0))
    }
}

fn is_candidate(d: Dir, s: &Rect, c: &Rect) -> bool {
    match d {
        Dir::Left => (s.r() > c.r() || s.l() >= c.r()) && s.l() > c.l(),
        Dir::Right => (s.l() < c.l() || s.r() <= c.l()) && s.r() < c.r(),
        Dir::Up => (s.b() > c.b() || s.t() >= c.b()) && s.t() > c.t(),
        Dir::Down => (s.t() < c.t() || s.b() <= c.t()) && s.b() < c.b(),
    }
}

fn beams_overlap(d: Dir, s: &Rect, c: &Rect) -> bool {
    match d {
        Dir::Left | Dir::Right => c.b() > s.t() && c.t() < s.b(),
        Dir::Up | Dir::Down => c.r() > s.l() && c.l() < s.r(),
    }
}

fn to_direction_of(d: Dir, s: &Rect, c: &Rect) -> bool {
    match d {
        Dir::Left => s.l() >= c.r(),
        Dir::Right => s.r() <= c.l(),
        Dir::Up => s.t() >= c.b(),
        Dir::Down => s.b() <= c.t(),
    }
}

fn major(d: Dir, s: &Rect, c: &Rect) -> f32 {
    match d {
        Dir::Left => s.l() - c.r(),
        Dir::Right => c.l() - s.r(),
        Dir::Up => s.t() - c.b(),
        Dir::Down => c.t() - s.b(),
    }
    .max(0.0)
}

fn major_far(d: Dir, s: &Rect, c: &Rect) -> f32 {
    match d {
        Dir::Left => s.l() - c.l(),
        Dir::Right => c.r() - s.r(),
        Dir::Up => s.t() - c.t(),
        Dir::Down => c.b() - s.b(),
    }
    .max(1.0)
}

fn minor(d: Dir, s: &Rect, c: &Rect) -> f32 {
    match d {
        Dir::Left | Dir::Right => (s.cy() - c.cy()).abs(),
        Dir::Up | Dir::Down => (s.cx() - c.cx()).abs(),
    }
}

fn weighted(d: Dir, s: &Rect, c: &Rect) -> f32 {
    let (a, b) = (major(d, s, c), minor(d, s, c));
    13.0 * a * a + b * b
}

/// `a` beats `b` because only `a` is in the source's beam.
fn beam_beats(d: Dir, s: &Rect, a: &Rect, b: &Rect) -> bool {
    let (a_in, b_in) = (beams_overlap(d, s, a), beams_overlap(d, s, b));
    if b_in || !a_in {
        return false;
    }
    if !to_direction_of(d, s, b) || matches!(d, Dir::Left | Dir::Right) {
        return true;
    }
    // up/down: `b` in another column (a sidebar next to a page whose rows start far below its
    // header)
    if b.r() <= a.l() || b.l() >= a.r() {
        return true;
    }
    major(d, s, a) < major_far(d, s, b)
}

fn better(d: Dir, s: &Rect, a: &Rect, b: &Rect) -> bool {
    if beam_beats(d, s, a, b) {
        return true;
    }
    if beam_beats(d, s, b, a) {
        return false;
    }
    weighted(d, s, a) < weighted(d, s, b)
}

/// The best candidate in direction `d` from `from`.
pub fn pick(from: Rect, d: Dir, cands: &[Rect]) -> Option<usize> {
    let mut best: Option<usize> = None;
    for (i, c) in cands.iter().enumerate() {
        if c.w <= 0.0 || c.h <= 0.0 || *c == from || !is_candidate(d, &from, c) {
            continue;
        }
        if best.is_none_or(|b| better(d, &from, c, &cands[b])) {
            best = Some(i);
        }
    }
    best
}

/// Like `pick`, but Left/Right at the end of a row continue at the other end of it (keyboards).
pub fn pick_wrap(from: Rect, d: Dir, cands: &[Rect]) -> Option<usize> {
    pick(from, d, cands).or_else(|| {
        if !matches!(d, Dir::Left | Dir::Right) {
            return None;
        }
        let row =
            cands.iter().enumerate().filter(|(_, c)| **c != from && beams_overlap(d, &from, c));
        match d {
            Dir::Right => row.min_by(|a, b| a.1.x.total_cmp(&b.1.x)).map(|(i, _)| i),
            _ => row.max_by(|a, b| a.1.r().total_cmp(&b.1.r())).map(|(i, _)| i),
        }
    })
}

/// The candidate closest to `r` (centre to centre).
pub fn nearest(r: Rect, cands: &[Rect]) -> Option<usize> {
    let d = |c: &Rect| (c.cx() - r.cx()).powi(2) + (c.cy() - r.cy()).powi(2);
    (0..cands.len()).min_by(|&a, &b| d(&cands[a]).total_cmp(&d(&cands[b])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use Dir::*;

    /// 3×3 grid of 100×100 cells, 20 apart, reading order
    fn grid() -> Vec<Rect> {
        (0..9)
            .map(|i| Rect::new((i % 3) as f32 * 120.0, (i / 3) as f32 * 120.0, 100.0, 100.0))
            .collect()
    }

    #[test]
    fn grid_moves_and_edges() {
        let g = grid();
        assert_eq!(pick(g[4], Up, &g), Some(1));
        assert_eq!(pick(g[4], Down, &g), Some(7));
        assert_eq!(pick(g[4], Left, &g), Some(3));
        assert_eq!(pick(g[4], Right, &g), Some(5));
        assert_eq!(pick(g[0], Up, &g), None);
        assert_eq!(pick(g[2], Right, &g), None);
        assert_eq!(pick(g[8], Down, &g), None);
    }

    #[test]
    fn down_stays_in_the_column() {
        // a sub-page's Back button: its first row is far below, the sidebar's rows are near but to
        // the left
        let back = Rect::new(428.0, 49.0, 48.0, 48.0);
        let side = Rect::new(24.0, 108.0, 380.0, 56.0);
        let row = Rect::new(428.0, 222.0, 820.0, 58.0);
        assert_eq!(pick(back, Down, &[side, row]), Some(1));
    }

    #[test]
    fn beam_beats_a_nearer_off_beam_candidate() {
        let s = Rect::new(0.0, 0.0, 100.0, 40.0);
        let far_in_beam = Rect::new(400.0, 10.0, 100.0, 40.0);
        let near_off_beam = Rect::new(120.0, 60.0, 100.0, 40.0);
        assert_eq!(pick(s, Right, &[near_off_beam, far_in_beam]), Some(1));
    }

    #[test]
    fn two_panes_sidebar_to_content() {
        // sidebar rows on the left, content rows on the right; from the third sidebar row, Right
        // goes to the content row level with it
        let mut r: Vec<Rect> =
            (0..5).map(|i| Rect::new(0.0, i as f32 * 60.0, 300.0, 56.0)).collect();
        r.extend((0..5).map(|i| Rect::new(340.0, i as f32 * 60.0 + 10.0, 800.0, 56.0)));
        assert_eq!(pick(r[2], Right, &r), Some(7));
        assert_eq!(pick(r[7], Left, &r), Some(2));
        assert_eq!(pick(r[7], Down, &r), Some(8));
    }

    #[test]
    fn ties_go_to_reading_order() {
        let s = Rect::new(100.0, 0.0, 100.0, 50.0);
        let a = Rect::new(0.0, 100.0, 100.0, 50.0);
        let b = Rect::new(200.0, 100.0, 100.0, 50.0);
        assert_eq!(pick(s, Down, &[a, b]), Some(0));
        assert_eq!(pick(s, Down, &[b, a]), Some(0));
    }

    #[test]
    fn wrap_only_sideways() {
        let g = grid();
        assert_eq!(pick_wrap(g[5], Right, &g), Some(3));
        assert_eq!(pick_wrap(g[3], Left, &g), Some(5));
        assert_eq!(pick_wrap(g[7], Down, &g), None);
        assert_eq!(nearest(Rect::new(250.0, 250.0, 10.0, 10.0), &g), Some(8));
    }
}
