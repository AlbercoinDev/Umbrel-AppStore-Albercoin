use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// A path in `dir` for `file_name` that does not exist yet.
///
/// `file_name` comes from a peer and is untrusted: collapse it to its final
/// path component and remove separators/control characters so it cannot
/// escape the destination directory.
pub fn unique_path(dir: &Path, file_name: &str) -> PathBuf {
    let raw = file_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("file")
        .trim();
    let mut name: String = raw
        .chars()
        .filter(|c| !c.is_control() && *c != '\0')
        .collect();
    name = name.replace(':', "_");
    if name.is_empty() || name == "." || name == ".." {
        name = "file".to_string();
    }
    // Keep the name reasonably short for the filesystem.
    if name.len() > 180 {
        name.truncate(180);
    }

    let candidate = dir.join(&name);
    if !candidate.exists() {
        return candidate;
    }

    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem.to_string(), format!(".{extension}")),
        _ => (name, String::new()),
    };
    (1..)
        .map(|i| dir.join(format!("{stem} ({i}){extension}")))
        .find(|candidate| !candidate.exists())
        .unwrap()
}

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    match unit {
        0 => format!("{bytes} B"),
        _ => format!("{value:.1} {}", UNITS[unit]),
    }
}
