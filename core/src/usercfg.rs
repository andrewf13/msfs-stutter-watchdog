//! Reads the sim's UserCfg.opt: nested `{Section` blocks of `Key value` lines.

use std::collections::BTreeMap;

/// Things the sim rewrites on its own, which would drown out real changes.
const NOISE: &[&str] = &["Version", "InstalledPackagesPath", "WindowX", "WindowY", "PosX", "PosY", "FirstTime", "LastUsed"];

pub fn parse(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut path: Vec<String> = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(name) = line.strip_prefix('{') {
            path.push(name.trim().to_string());
        } else if line.starts_with('}') {
            path.pop();
        } else {
            let (key, value) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            if NOISE.contains(&key) {
                continue;
            }
            let mut full = path.clone();
            full.push(key.to_string());
            out.insert(full.join("/"), tidy(value.trim()));
        }
    }
    out
}

/// Where the sim keeps its packages, and so the Community folder.
pub fn packages_path(text: &str) -> Option<String> {
    text.lines().find_map(|l| l.trim().strip_prefix("InstalledPackagesPath")).map(|v| v.trim().trim_matches('"').to_string()).filter(|v| !v.is_empty())
}

/// "2.000000" and "2" are the same setting.
fn tidy(value: &str) -> String {
    let value = value.trim_matches('"');
    match value.parse::<f64>() {
        Ok(n) if value.contains('.') => format!("{}", (n * 1000.0).round() / 1000.0),
        _ => value.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "Version 80\n{Video\n\tWindowed 0\n\tFrameLimiter 30\n\tFrameGeneration FSRFG\n}\n{Graphics\n\tVersion 1.1.0\n\t{Terrain\n\t\tLoDFactor 2.000000\n\t}\n}\nInstalledPackagesPath \"T:\\MSFS 2024\"\n";

    #[test]
    fn reads_nested_sections() {
        let s = parse(SAMPLE);
        assert_eq!(s["Graphics/Terrain/LoDFactor"], "2");
        assert_eq!(s["Video/FrameGeneration"], "FSRFG");
        assert!(!s.keys().any(|k| k.contains("Version") || k.contains("Installed")));
    }

    #[test]
    fn finds_the_packages_folder() {
        assert_eq!(packages_path(SAMPLE).unwrap(), "T:\\MSFS 2024");
        assert_eq!(packages_path("Version 1"), None);
    }
}
