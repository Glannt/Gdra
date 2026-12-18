pub fn bytes(value: u64) -> String {
    const KB: f64 = 1024.0; const MB: f64 = KB * 1024.0; const GB: f64 = MB * 1024.0;
    let n = value as f64;
    if n >= GB { format!("{:.2} GB", n / GB) }
    else if n >= MB { format!("{:.2} MB", n / MB) }
    else if n >= KB { format!("{:.1} KB", n / KB) }
    else { format!("{value} B") }
}
#[cfg(test)] mod tests { use super::*; #[test] fn formats_sizes() { assert_eq!(bytes(512), "512 B"); assert_eq!(bytes(1024), "1.0 KB"); } }
