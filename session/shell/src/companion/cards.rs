//! What a phone puts on the screen: the code (with its QR code), and "Pair NAME?" before the
//! passcode.
use crate::*;
use taunus_companion_ipc::{CodeCard, PairCard, ToLink};

pub fn setup(sh: &mut Shell) {
    sh.w.code.on_dismiss(|| {
        later(|sh| {
            sh.companion.send(ToLink::CodeDismissed);
            sh.code_card(None);
        })
    });
}

/// The QR code of `text`, one pixel a module, with the quiet zone.
fn qr(text: &str) -> Option<slint::Image> {
    let code = qrcode::QrCode::new(text.as_bytes()).ok()?;
    let n = code.width();
    let side = n + 4;
    let mut px = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(side as u32, side as u32);
    let colors = code.to_colors();
    for (i, p) in px.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = ((i % side) as isize - 2, (i / side) as isize - 2);
        let inside = (0..n as isize).contains(&x) && (0..n as isize).contains(&y);
        let dark = inside && colors[y as usize * n + x as usize] == qrcode::Color::Dark;
        let v = if dark { 0 } else { 255 };
        *p = slint::Rgb8Pixel { r: v, g: v, b: v };
    }
    Some(slint::Image::from_rgb8(px))
}

/// "482913" as "482 913".
fn spaced(code: &str) -> String {
    let (a, b) = code.split_at(code.len() / 2);
    format!("{a} {b}")
}

/// A phone's name as it may be shown.
fn shown_name(name: &str) -> String {
    let n: String = name.chars().filter(|c| !c.is_control()).take(40).collect();
    if n.trim().is_empty() {
        t!("phone.unnamed")
    } else {
        n
    }
}

impl Shell {
    pub fn code_card(&mut self, card: Option<CodeCard>) {
        let Some(card) = card.filter(|c| c.code.len() >= 2 && c.code.is_ascii()) else {
            let _ = self.w.code.hide();
            return;
        };
        if self.nav.state == State::Off {
            self.screen_on();
        }
        let ui = &self.w.code;
        ui.set_code(spaced(&card.code).into());
        ui.set_qr(qr(&card.uri).unwrap_or_default());
        let _ = ui.show();
        // above the lock screen: a replacement phone is paired on a locked device
        crate::raise(ui.window());
        self.raise_privacy_soon();
    }

    pub fn pair_card(&mut self, card: Option<PairCard>) {
        use crate::overlays::Ask;
        // whatever was asked before is over
        self.drop_dialogs(|a| matches!(a, Ask::PairPhone { .. }));
        self.applock_drop_pair();
        if let Some(c) = card {
            if self.nav.state == State::Off {
                self.screen_on();
            }
            self.ask(Ask::PairPhone { conn: c.conn, name: shown_name(&c.name), nonce: c.nonce });
        }
    }

    /// The answer to "Pair NAME?".
    pub fn pair_answered(&mut self, conn: u64, name: String, nonce: String, yes: bool) {
        let fail = |sh: &mut Shell, why: &str| {
            sh.companion.send(ToLink::PairFailed { conn, reason: why.into() })
        };
        if !yes {
            fail(self, "declined");
        } else if !self.pc.none() {
            if !self.pair_passcode(conn, name, nonce) {
                fail(self, "busy");
            }
        } else if taunus_core::DEBUG_BUILD {
            self.companion.send(ToLink::PairTap { conn });
        } else {
            fail(self, "failed");
        }
    }
}
