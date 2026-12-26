//! Sizes, dates and errors in words.
use taunus_app::{t, tn};
use taunus_fs::{size, Entry, Error};

/// "3:07", "1:02:45"
pub fn clock(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

pub fn detail(e: &Entry) -> String {
    let date = taunus_core::time::strftime_at("%Y-%m-%d %H:%M", e.modified);
    let what = if e.link {
        t!("files.link")
    } else if e.dir {
        t!("files.folder")
    } else {
        size(e.size)
    };
    format!("{what} · {date}")
}

pub fn error(e: &Error) -> String {
    match e {
        Error::BadName => t!("files.bad-name"),
        Error::Exists(n) => t!("files.taken", n),
        Error::IntoItself => t!("files.into-itself"),
        Error::Outside => t!("files.outside"),
        Error::Special(n) => t!("files.special", n),
        Error::Cancelled => t!("files.cancel"),
        Error::Io(s) => s.clone(),
    }
}

pub fn selected(n: usize) -> String {
    tn!("files.selected", n)
}
