//! A size in words.

/// "999 B", "1.2 MB", "250 MB": decimal units.
pub fn size(bytes: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut n = bytes as f64;
    let mut u = 0;
    while n >= 999.5 && u + 1 < units.len() {
        n /= 1000.0;
        u += 1;
    }
    if u == 0 || n >= 99.95 {
        format!("{n:.0} {}", units[u])
    } else {
        format!("{n:.1} {}", units[u])
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn sizes() {
        for (n, s) in [
            (0, "0 B"),
            (999, "999 B"),
            (1000, "1.0 KB"),
            (1_234_000, "1.2 MB"),
            (250_000_000, "250 MB"),
            (999_999, "1.0 MB"),
        ] {
            assert_eq!(super::size(n), s);
        }
    }
}
