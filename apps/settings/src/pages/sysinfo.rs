//! What About and Developer show about the device. Parsers are separate functions so they can be
//! tested.
use taunus_i18n::t;

pub fn pretty_name(os_release: &str) -> Option<String> {
    os_release
        .lines()
        .find_map(|l| l.strip_prefix("PRETTY_NAME="))
        .map(|v| v.trim().trim_matches('"').to_string())
}

pub fn memory_gb(meminfo: &str) -> Option<String> {
    let kb: f64 = meminfo
        .lines()
        .find_map(|l| l.strip_prefix("MemTotal:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    Some(t!("sysinfo.gb", format!("{:.1}", kb / 1_048_576.0)))
}

pub fn uptime_text(proc_uptime: &str) -> Option<String> {
    let up = proc_uptime.split_whitespace().next()?.parse::<f64>().ok()? as u64;
    Some(if up >= 86_400 {
        t!("sysinfo.days-hours", up / 86_400, up % 86_400 / 3600)
    } else {
        t!("sysinfo.hours-minutes", up / 3600, up % 3600 / 60)
    })
}

fn read(path: &str) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn uname() -> (String, String) {
    let mut u: libc::utsname = unsafe { std::mem::zeroed() };
    unsafe { libc::uname(&mut u) };
    let s = |a: &[libc::c_char]| {
        unsafe { std::ffi::CStr::from_ptr(a.as_ptr()) }.to_string_lossy().into_owned()
    };
    (s(&u.nodename), s(&u.release))
}

pub fn storage() -> Option<String> {
    let path =
        std::ffi::CString::new(if std::path::Path::new("/data").is_dir() { "/data" } else { "/" })
            .ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statvfs(path.as_ptr(), &mut st) } == 0).then(|| {
        let (free, total) =
            (st.f_bavail as f64 * st.f_frsize as f64, st.f_blocks as f64 * st.f_frsize as f64);
        t!("sysinfo.storage", format!("{:.1}", free / 1e9), format!("{:.1}", total / 1e9))
    })
}

/// Address of the interface that reaches the outside (no packet is sent).
pub fn local_ip() -> Option<String> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("10.255.255.255:1").ok()?;
    Some(s.local_addr().ok()?.ip().to_string())
}

pub struct Info {
    pub device: String,
    pub name: String,
    pub system: String,
    pub kernel: String,
    pub memory: String,
    pub storage: String,
    pub ip: String,
    pub uptime: String,
}

pub fn gather() -> Info {
    let (name, kernel) = uname();
    Info {
        device: taunus_device::get()
            .map(|p| p.name.clone())
            .unwrap_or_else(|_| t!("sysinfo.unknown-device")),
        name,
        system: pretty_name(&read("/etc/os-release")).unwrap_or_else(|| "Linux".into()),
        kernel,
        memory: memory_gb(&read("/proc/meminfo")).unwrap_or_default(),
        storage: storage().unwrap_or_default(),
        ip: local_ip().unwrap_or_else(|| t!("network.not-connected")),
        uptime: uptime_text(&read("/proc/uptime")).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsers() {
        assert_eq!(
            pretty_name("NAME=Alpine\nPRETTY_NAME=\"Taunus 3.22\"\n").as_deref(),
            Some("Taunus 3.22")
        );
        assert_eq!(memory_gb("MemTotal:        1992392 kB\n").as_deref(), Some("1.9 GB"));
        assert_eq!(uptime_text("3725.12 100.0").as_deref(), Some("1h 2m"));
        assert_eq!(uptime_text("90061.0 1.0").as_deref(), Some("1d 1h"));
        assert_eq!(uptime_text("x"), None);
    }
}
