//! What the boot screen looks like: the wordmark, the loading bar and a job's two lines of text.

const BG: [u8; 3] = [15, 16, 20];
const ACCENT: [u8; 3] = [142, 177, 236];
const TEXT: [u8; 3] = [236, 238, 242];
const NOTE: [u8; 3] = [160, 165, 176];
pub const BAR_W: usize = 360;
pub const BAR_H: usize = 6;
/// Space between the wordmark and the bar, the bar and the title, the title and the note.
const WORDMARK_GAP: usize = 56;
const TITLE_GAP: usize = 48;
const NOTE_GAP: usize = 6;

/// Width, height, alpha bytes.
type Bitmap = (usize, usize, &'static [u8]);

/// An alpha bitmap: u16 width, u16 height, then the alpha bytes (assets/gen_labels.py makes the
/// labels).
fn bitmap(b: &'static [u8]) -> Bitmap {
    let w = u16::from_le_bytes([b[0], b[1]]) as usize;
    let h = u16::from_le_bytes([b[2], b[3]]) as usize;
    (w, h, &b[4..])
}

fn wordmark() -> Bitmap {
    bitmap(include_bytes!("../assets/wordmark.a8"))
}

/// The text under the bar while a job (not the plain boot) is running.
#[derive(Clone, Copy, PartialEq)]
pub enum Label {
    None,
    Update,
    Setup,
}

impl Label {
    fn lines(self) -> Option<[Bitmap; 2]> {
        match self {
            Label::None => None,
            Label::Update => Some([
                bitmap(include_bytes!("../assets/update_title.a8")),
                bitmap(include_bytes!("../assets/update_note.a8")),
            ]),
            Label::Setup => Some([
                bitmap(include_bytes!("../assets/setup_title.a8")),
                bitmap(include_bytes!("../assets/setup_note.a8")),
            ]),
        }
    }
}

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t.clamp(0.0, 1.0)).round() as u8;
    [m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2])]
}

/// Where the bar is on a (lw, lh) screen: (x, y).
pub fn bar_pos(lw: usize, lh: usize) -> (usize, usize) {
    let (_, wh, _) = wordmark();
    let top = lh.saturating_sub(wh + WORDMARK_GAP + BAR_H) / 2;
    (lw.saturating_sub(BAR_W) / 2, top + wh + WORDMARK_GAP)
}

/// The colour at (x, y) of `bitmap` drawn in `color`, centred on a `lw` wide screen with its top
/// edge at `top`; None outside of it.
fn centred(
    (x, y): (usize, usize),
    lw: usize,
    top: usize,
    (w, h, alpha): Bitmap,
    color: [u8; 3],
) -> Option<[u8; 3]> {
    let left = lw.saturating_sub(w) / 2;
    let inside = y >= top && y < top + h && x >= left && x < left + w;
    inside.then(|| mix(BG, color, alpha[(y - top) * w + (x - left)] as f32 / 255.0))
}

/// The pixel at (x, y) inside the bar, `fill` (0..1) full.
fn bar_pixel(x: usize, y: usize, (bx, by): (usize, usize), fill: f32) -> [u8; 3] {
    // rounded ends: distance to the capsule
    let r = BAR_H as f32 / 2.0;
    let cx = (x as f32 + 0.5 - bx as f32).clamp(r, BAR_W as f32 - r);
    let d = ((x as f32 + 0.5 - bx as f32 - cx).powi(2) + (y as f32 + 0.5 - by as f32 - r).powi(2))
        .sqrt();
    let cover = (r + 0.5 - d).clamp(0.0, 1.0);
    let on = (x - bx) as f32 + 0.5 <= fill * BAR_W as f32;
    let c = if on { ACCENT } else { mix(BG, [255, 255, 255], 0.13) };
    mix(BG, c, cover)
}

/// The pixel at (x, y) of the (lw, lh) screen as the user sees it, for a bar `fill` (0..1) full.
pub fn pixel(x: usize, y: usize, (lw, lh): (usize, usize), fill: f32, label: Label) -> [u8; 3] {
    let (bx, by) = bar_pos(lw, lh);
    if let Some([title, note]) = label.lines() {
        let title_top = by + BAR_H + TITLE_GAP;
        let note_top = title_top + title.1 + NOTE_GAP;
        let text = centred((x, y), lw, title_top, title, TEXT)
            .or_else(|| centred((x, y), lw, note_top, note, NOTE));
        if let Some(c) = text {
            return c;
        }
    }
    let mark = wordmark();
    if let Some(c) = centred((x, y), lw, by - WORDMARK_GAP - mark.1, mark, TEXT) {
        return c;
    }
    if y >= by && y < by + BAR_H && x >= bx && x < bx + BAR_W {
        return bar_pixel(x, y, (bx, by), fill);
    }
    BG
}
