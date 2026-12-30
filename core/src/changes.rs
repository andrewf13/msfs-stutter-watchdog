//! What changed on the PC, and when.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub type Values = BTreeMap<String, String>;

/// Every setting that could be read. A group that couldn't be read is left out altogether, so a
/// failed read never looks like settings being removed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub at: i64,
    pub groups: BTreeMap<String, Values>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub group: String,
    pub key: String,
    /// None when it wasn't there before, or isn't there now.
    pub from: Option<String>,
    pub to: Option<String>,
}

/// Changes noticed together, or a note the pilot wrote.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub at: i64,
    #[serde(default)]
    pub changes: Vec<Change>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

pub fn diff(old: &Snapshot, new: &Snapshot) -> Vec<Change> {
    let mut out = Vec::new();
    for (group, now) in &new.groups {
        let Some(then) = old.groups.get(group) else { continue };
        for key in then.keys().chain(now.keys()).collect::<BTreeSet<_>>() {
            let (from, to) = (then.get(key), now.get(key));
            if from != to {
                out.push(Change { group: group.clone(), key: key.clone(), from: from.cloned(), to: to.cloned() });
            }
        }
    }
    out
}

/// The next snapshot to compare with: groups that couldn't be read this time keep their old values.
pub fn carry(old: &Snapshot, mut new: Snapshot) -> Snapshot {
    for (group, values) in &old.groups {
        new.groups.entry(group.clone()).or_insert_with(|| values.clone());
    }
    new
}

impl Change {
    /// A program updating itself. Worth listing, but it happens every few days, and if each one
    /// counted, no comparison would ever collect enough flying.
    pub fn routine(&self) -> bool {
        self.group == "programs" && self.from.is_some() && self.to.is_some()
    }
}

/// A setting the pilot has asked not to hear about, as (group, key).
pub type Ignored = BTreeSet<(String, String)>;

/// Takes out what's ignored, and any entry left with nothing in it.
pub fn without(entries: Vec<Entry>, ignored: &Ignored) -> Vec<Entry> {
    entries
        .into_iter()
        .filter_map(|mut e| {
            e.changes.retain(|c| !ignored.contains(&(c.group.clone(), c.key.clone())));
            (e.note.is_some() || !e.changes.is_empty()).then_some(e)
        })
        .collect()
}

/// Several rounds of changes as one. Something changed and put back again disappears.
pub fn net<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> Vec<Change> {
    let mut all: BTreeMap<(String, String), Change> = BTreeMap::new();
    for c in entries.into_iter().flat_map(|e| &e.changes) {
        all.entry((c.group.clone(), c.key.clone())).and_modify(|seen| seen.to = c.to.clone()).or_insert_with(|| c.clone());
    }
    all.into_values().filter(|c| c.from != c.to).collect()
}

/// The names the sim and Windows use on screen, for settings stored under something cryptic.
const NAMES: &[(&str, &str)] = &[
    ("Graphics/Terrain/LoDFactor", "Terrain level of detail"),
    ("Graphics/ObjectsLoD/LoDFactor", "Objects level of detail"),
    ("Graphics/Texture/Quality", "Texture resolution"),
    ("Graphics/Texture/MaxAnisotropy", "Anisotropic filtering"),
    ("Graphics/VolumetricClouds/Quality", "Volumetric clouds"),
    ("Graphics/Shadows/Size", "Shadow maps"),
    ("Graphics/RaytracedShadows/Enabled", "Raytraced shadows"),
    ("Video/FrameLimiter", "Frame rate limit"),
    ("Video/FrameGeneration", "Frame generation"),
    ("Video/VSync", "V-Sync"),
    ("Video/DLSS", "DLSS"),
    ("Video/AntiAliasing", "Anti-aliasing"),
    ("Video/PrimaryScaling", "Render scaling"),
];

/// Anything holding changes, as JSON for the window, with a readable `name` beside each key.
pub fn with_names(value: impl Serialize) -> serde_json::Value {
    fn walk(v: &mut serde_json::Value) {
        match v {
            serde_json::Value::Array(list) => list.iter_mut().for_each(walk),
            serde_json::Value::Object(o) => {
                if let (Some(key), true) = (o.get("key").and_then(|k| k.as_str()).map(label), o.contains_key("group")) {
                    o.insert("name".into(), key.into());
                }
                o.values_mut().for_each(walk);
            }
            _ => {}
        }
    }
    let mut v = serde_json::to_value(value).unwrap_or_default();
    walk(&mut v);
    v
}

/// `Graphics/VolumetricClouds/Quality` becomes "Volumetric clouds: quality".
pub fn label(key: &str) -> String {
    if let Some((_, name)) = NAMES.iter().find(|(k, _)| *k == key) {
        return name.to_string();
    }
    if !key.contains('/') {
        return key.to_string();
    }
    let parts: Vec<String> = key.split('/').skip_while(|p| *p == "Graphics" || *p == "Video").map(words).collect();
    match parts.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{}: {}", rest.join(", "), last.to_lowercase()),
        Some((last, _)) => last.clone(),
        None => key.to_string(),
    }
}

/// "TerrainQuality" becomes "Terrain quality"; runs of capitals such as DLSS stay whole.
fn words(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        let after_small = i > 0 && chars[i - 1].is_lowercase();
        let next_small = chars.get(i + 1).is_some_and(|n| n.is_lowercase());
        if i > 0 && c.is_uppercase() && (after_small || (next_small && chars[i - 1].is_uppercase())) {
            out.push(' ');
            out.push(if next_small { c.to_ascii_lowercase() } else { c });
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(groups: &[(&str, &[(&str, &str)])]) -> Snapshot {
        Snapshot { at: 0, groups: groups.iter().map(|(g, v)| (g.to_string(), v.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect())).collect() }
    }

    fn entry(changes: Vec<Change>) -> Entry {
        Entry { changes, ..Default::default() }
    }

    #[test]
    fn finds_changed_added_and_removed() {
        let a = snap(&[("msfs", &[("TLOD", "2"), ("Old", "1")])]);
        let b = snap(&[("msfs", &[("TLOD", "3"), ("New", "1")])]);
        let d = diff(&a, &b);
        assert_eq!(d.len(), 3);
        assert_eq!(d[2], Change { group: "msfs".into(), key: "TLOD".into(), from: Some("2".into()), to: Some("3".into()) });
    }

    #[test]
    fn a_failed_read_is_not_a_change() {
        let a = snap(&[("msfs", &[("TLOD", "2")]), ("windows", &[("Game Mode", "On")])]);
        let b = snap(&[("windows", &[("Game Mode", "On")])]);
        assert!(diff(&a, &b).is_empty());
        let kept = carry(&a, b);
        assert_eq!(diff(&kept, &snap(&[("msfs", &[("TLOD", "3")])])).len(), 1);
        // And a group seen for the first time isn't a hundred changes.
        assert!(diff(&snap(&[]), &a).is_empty());
    }

    #[test]
    fn changing_it_back_cancels_out() {
        let (a, b, c) = (snap(&[("m", &[("x", "1"), ("y", "1")])]), snap(&[("m", &[("x", "2"), ("y", "2")])]), snap(&[("m", &[("x", "1"), ("y", "3")])]));
        let n = net(&[entry(diff(&a, &b)), entry(diff(&b, &c))]);
        assert_eq!(n.len(), 1);
        assert_eq!((n[0].from.as_deref(), n[0].to.as_deref()), (Some("1"), Some("3")));
    }

    #[test]
    fn ignored_settings_disappear() {
        let c = |key: &str| Change { group: "amd".into(), key: key.into(), from: None, to: None };
        let left = without(vec![entry(vec![c("a"), c("b")]), entry(vec![c("a")])], &[("amd".to_string(), "a".to_string())].into());
        assert_eq!(left, [entry(vec![c("b")])]);
    }

    #[test]
    fn labels_read_like_english() {
        assert_eq!(label("Graphics/Terrain/LoDFactor"), "Terrain level of detail");
        assert_eq!(label("Graphics/WindshieldEffects/Quality"), "Windshield effects: quality");
        assert_eq!(label("Video/DLSSMode"), "DLSS mode");
        assert_eq!(label("Memory speed"), "Memory speed");
        let c = Change { group: "msfs".into(), key: "Graphics/Terrain/LoDFactor".into(), from: None, to: None };
        assert_eq!(with_names([entry(vec![c])])[0]["changes"][0]["name"], "Terrain level of detail");
    }
}
