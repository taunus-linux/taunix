//! The experimental refresh rate (the profile's display.refresh): the session reads the control file and asks
//! taunus-hwd (root) to change it. Not stored: a restart brings the normal rate back.
use crate::hwd::Request;
use taunus_device::Refresh;

/// The rates offered between the profile's limits.
pub const STEPS: [u32; 10] = [1, 2, 5, 10, 15, 20, 30, 40, 50, 60];

/// The choices for this device, its limits included.
pub fn choices(r: &Refresh) -> Vec<u32> {
    let mut v: Vec<u32> =
        STEPS.into_iter().filter(|hz| (r.min..=r.max).contains(hz)).chain([r.min, r.max]).collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// The rate now. None: the running kernel cannot change it.
pub fn current(r: &Refresh) -> Option<u32> {
    std::fs::read_to_string(&r.control).ok()?.trim().parse().ok()
}

/// Ask taunus-hwd. Returns once the kernel took it (seconds at the lowest rates).
pub fn ask(hz: u32) -> Result<(), String> {
    crate::power::ask(Request::Refresh(hz))
}

/// Set it (root).
pub fn set(r: Option<&Refresh>, hz: u32) -> Result<(), String> {
    let r = r.ok_or("the device cannot change its refresh rate")?;
    if !(r.min..=r.max).contains(&hz) {
        return Err(format!("{}..{} Hz", r.min, r.max));
    }
    // no create: a kernel without the attribute is an error
    let file = std::fs::OpenOptions::new().write(true).truncate(true).open(&r.control);
    file.and_then(|mut f| std::io::Write::write_all(&mut f, hz.to_string().as_bytes()))
        .map_err(|e| format!("{}: {e}", r.control))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(control: &std::path::Path, min: u32, max: u32) -> Refresh {
        Refresh { control: control.to_string_lossy().into_owned(), min, max }
    }

    #[test]
    fn choices_stay_inside_the_limits() {
        let p = std::path::Path::new("/x");
        assert_eq!(choices(&profile(p, 1, 60)), STEPS);
        assert_eq!(choices(&profile(p, 24, 48)), [24, 30, 40, 48]);
    }

    #[test]
    fn set_checks_range_and_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("refresh_rate");
        let r = profile(&file, 1, 60);
        assert_eq!(current(&r), None);
        assert!(set(Some(&r), 30).is_err(), "must not create the file");
        std::fs::write(&file, "60\n").unwrap();
        set(Some(&r), 5).unwrap();
        assert_eq!(current(&r), Some(5));
        assert!(set(Some(&r), 0).is_err());
        assert!(set(Some(&r), 61).is_err());
        assert!(set(None, 30).is_err());
        assert_eq!(current(&r), Some(5));
    }
}
