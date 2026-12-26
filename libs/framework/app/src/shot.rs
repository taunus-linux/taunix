//! The one-frame picture (`TAUNUS_SHOT`), a no-op without the `shot` feature.

/// `TAUNUS_SHOT`, when the framework is built with the `shot` feature (else never active).
#[doc(hidden)]
pub struct __Shot(#[cfg(feature = "shot")] Option<taunus_theme::shot::Shot>);

impl __Shot {
    pub fn begin() -> __Shot {
        __Shot(
            #[cfg(feature = "shot")]
            taunus_theme::shot::begin(),
        )
    }

    pub fn active(&self) -> bool {
        #[cfg(feature = "shot")]
        return self.0.is_some();
        #[cfg(not(feature = "shot"))]
        false
    }

    pub fn take(&self) -> Result<(), String> {
        #[cfg(feature = "shot")]
        if let Some(s) = &self.0 {
            return s.take();
        }
        Ok(())
    }
}
