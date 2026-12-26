//! Text size: the steps, the scaling rule and the files other programs read it from.
use super::Settings;
use crate::form::FormFactor;
use serde_json::Value;

/// Text size steps (Settings > Display): name and scale factor.
pub const TEXT_STEPS: [(&str, f32); 5] =
    [("Small", 1.0), ("Default", 1.2), ("Large", 1.4), ("Larger", 1.65), ("Largest", 1.9)];
pub const DEFAULT_TEXT_STEP: usize = 1;
/// Large: a TV is seen from afar.
pub const TV_TEXT_STEP: usize = 2;
impl Settings {
    pub fn text_step(&self) -> usize {
        self.text_step_for(crate::form::form_factor())
    }
    /// The chosen step, else the form factor's default.
    pub fn text_step_for(&self, form: FormFactor) -> usize {
        match self.int("text_step") {
            Some(s) if (0..TEXT_STEPS.len() as i64).contains(&s) => s as usize,
            _ if form == FormFactor::Tv => TV_TEXT_STEP,
            _ => DEFAULT_TEXT_STEP,
        }
    }
    pub fn text_scale(&self) -> f32 {
        TEXT_STEPS[self.text_step()].1
    }
}

/// Body text follows the factor fully; large display text (clock) only half as much.
pub fn scaled(px: f32, scale: f32) -> f32 {
    if px <= 24.0 {
        px * scale
    } else {
        px * (1.0 + (scale - 1.0) * 0.5)
    }
}

/// Persist a text-size step and the files other programs read it from (foot, GTK 3/4).
pub fn write_text_files(step: usize) -> std::io::Result<()> {
    let step = step.min(TEXT_STEPS.len() - 1);
    let scale = TEXT_STEPS[step].1;
    let font = Settings::save([
        ("text_step".to_string(), Value::from(step)),
        ("text_scale".to_string(), Value::from(scale as f64)),
    ])?
    .font();
    let size = (14.0 * scale).round() as i32;
    let cfg = crate::paths::config_dir();
    crate::paths::write_atomic(
        &cfg.join("foot-font.ini"),
        format!("font=DejaVu Sans Mono:size={size}\n").as_bytes(),
        None,
    )?;
    let gtk = format!("[Settings]\ngtk-font-name={font} {size}\ngtk-decoration-layout=\n");
    let xdg = crate::paths::xdg_config();
    crate::paths::write_atomic(&xdg.join("gtk-3.0/settings.ini"), gtk.as_bytes(), None)?;
    crate::paths::write_atomic(&xdg.join("gtk-4.0/settings.ini"), gtk.as_bytes(), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaling() {
        assert_eq!(scaled(20.0, 1.4), 28.0);
        assert_eq!(scaled(72.0, 1.4), 72.0 * 1.2);
    }
}
