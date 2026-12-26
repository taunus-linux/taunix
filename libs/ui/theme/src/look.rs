//! The data behind the theme: what the wallpaper and the settings say.
use taunus_core::settings::Settings;
use taunus_wallpaper as wp;

/// Colours, wallpaper, text size and font. Plain data (Send): compute it on a worker thread, then
/// [`apply!`](crate::apply) it on the UI thread.
pub struct Look {
    pub scheme: wp::Scheme,
    /// factor from `settings::TEXT_STEPS`
    pub text_scale: f32,
    /// global transition animations
    pub animations: bool,
    /// UI font family (`settings::FONTS`)
    pub font: &'static str,
    /// sharp and blurred wallpaper, when they were rendered
    pub wallpaper: Option<(wp::Image, wp::Image)>,
    /// how much the sharp one is darkened under white text
    pub text_dim: f32,
}

impl Look {
    /// Wallpaper of `seed` at `size` (rendered, or taken from the cache), text size from
    /// settings.json.
    pub fn for_seed(seed: u64, size: (usize, usize)) -> std::io::Result<Look> {
        let (w, sharp, blur) = wp::images(seed, size.0, size.1)?;
        let s = Settings::load();
        Ok(Look {
            scheme: w.scheme,
            text_scale: s.text_scale(),
            animations: s.animations(),
            font: s.font(),
            text_dim: wp::text_dim(&blur),
            wallpaper: Some((sharp, blur)),
        })
    }

    /// Only the colours of `seed` (no rendering, instant), text size from settings.json.
    pub fn colours(seed: u64) -> Look {
        let s = Settings::load();
        Look {
            scheme: wp::scheme_of(seed),
            text_scale: s.text_scale(),
            animations: s.animations(),
            font: s.font(),
            text_dim: wp::TEXT_DIM,
            wallpaper: None,
        }
    }

    /// The wallpaper in use now (`wp::current_seed()`).
    pub fn current(size: (usize, usize)) -> std::io::Result<Look> {
        Look::for_seed(wp::current_seed(), size)
    }

    /// A wallpaper colour (0..=1 per channel) as a Slint colour.
    pub fn color(c: wp::Rgb) -> slint::Color {
        slint::Color::from_rgb_f32(c[0], c[1], c[2])
    }

    /// Wallpaper as Slint images (UI thread).
    pub fn images(&self) -> Option<(slint::Image, slint::Image)> {
        let image = |i: &wp::Image| {
            slint::Image::from_rgb8(slint::SharedPixelBuffer::clone_from_slice(
                &i.rgb, i.w as u32, i.h as u32,
            ))
        };
        self.wallpaper.as_ref().map(|(a, b)| (image(a), image(b)))
    }
}
