//! Number formatting shared by the taskbar widget and the panel, matching the Mac app.

pub fn percent(fraction: f32) -> String {
    format!("{}%", (fraction * 100.0).round() as i32)
}

/// "13.41 GB", like macOS's memory-style byte formatter.
pub fn bytes(value: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    let mut x = value as f64;
    let mut i = 0;
    while x >= 1024.0 && i < UNITS.len() - 1 {
        x /= 1024.0;
        i += 1;
    }
    match i {
        0 if value == 0 => "Zero KB".into(),
        0 => format!("{value} bytes"),
        1 => format!("{x:.0} KB"),
        2 => format!("{x:.1} MB"),
        _ => format!("{x:.2} {}", UNITS[i]),
    }
}

/// Network rate in bits ("340Kb" / "340 Kbps") or, if chosen in Settings, bytes ("42KB" / "42 KB/s").
pub fn rate(bytes_per_second: f64, compact: bool, in_bytes: bool) -> String {
    let units: [&str; 4] = match (in_bytes, compact) {
        (false, true) => ["b", "Kb", "Mb", "Gb"],
        (false, false) => ["bps", "Kbps", "Mbps", "Gbps"],
        (true, true) => ["B", "KB", "MB", "GB"],
        (true, false) => ["B/s", "KB/s", "MB/s", "GB/s"],
    };
    let mut value = bytes_per_second.max(0.0) * if in_bytes { 1.0 } else { 8.0 };
    let mut i = 0;
    while value >= 1000.0 && i < units.len() - 1 {
        value /= 1000.0;
        i += 1;
    }
    let sep = if compact { "" } else { " " };
    if i > 0 && value < 10.0 {
        format!("{value:.1}{sep}{}", units[i])
    } else {
        format!("{}{sep}{}", value.round() as u64, units[i])
    }
}

/// Disk throughput: "12 MB/s".
pub fn throughput(bytes_per_second: f64) -> String {
    let units = ["B/s", "KB/s", "MB/s", "GB/s"];
    let mut value = bytes_per_second.max(0.0);
    let mut i = 0;
    while value >= 1000.0 && i < units.len() - 1 {
        value /= 1000.0;
        i += 1;
    }
    if i > 0 && value < 10.0 {
        format!("{value:.1} {}", units[i])
    } else {
        format!("{} {}", value.round() as u64, units[i])
    }
}

pub fn temperature(celsius: f32, fahrenheit: bool) -> String {
    if fahrenheit {
        format!("{}°F", (celsius * 9.0 / 5.0 + 32.0).round() as i32)
    } else {
        format!("{}°C", celsius.round() as i32)
    }
}

pub fn duration(seconds: u64) -> String {
    let minutes = seconds / 60;
    let days = minutes / 1440;
    let hours = (minutes % 1440) / 60;
    if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        format!("{hours}h {}m", minutes % 60)
    } else {
        format!("{minutes}m")
    }
}

/// "last year", "6 months ago", "3 weeks ago".
pub fn ago(days: u64) -> String {
    match days {
        0 => "today".into(),
        1 => "yesterday".into(),
        2..=13 => format!("{days} days ago"),
        14..=59 => format!("{} weeks ago", days / 7),
        60..=364 => format!("{} months ago", days / 30),
        365..=729 => "last year".into(),
        _ => format!("{} years ago", days / 365),
    }
}
