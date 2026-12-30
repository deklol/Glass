//! Portable appearance is deliberately narrower than the private settings journal.
use super::{ISLANDS, Settings, storage::valid_setting, themes};
use glass_platform::files::{self, FileKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Read, Write},
    path::Path,
};

const LIMIT: usize = 16 * 1024;
const INVALID: &str = "This layout is invalid or was saved by an unsupported version of Glass.";

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PortableLayout {
    version: u8,
    theme: String,
    values: BTreeMap<String, Value>,
    opacity: BTreeMap<String, u8>,
    shortcuts: Option<Value>,
}

fn builtin(id: &str) -> bool {
    ISLANDS.iter().any(|&(name, _)| name == id)
}

// Never transfer accounts, paths, external data, permissions or executable actions.
// Keys must also pass the same range, enum and colour checks as the settings UI.
fn portable(key: &str) -> bool {
    if let Some(id) = key.strip_prefix("pillColor.") {
        return builtin(id);
    }
    (themes::appearance_key(key) && key != "reserve")
        || matches!(
            key,
            "scale"
                | "style"
                | "speed"
                | "animate"
                | "scrollTitle"
                | "scrollSpeed"
                | "switchBlur"
                | "switchTint"
                | "magnify"
                | "appMarker"
                | "mediaLine"
                | "networkUnit"
                | "memoryDetail"
                | "cpuDetail"
                | "diskDetail"
                | "networkDetail"
                | "separateWindows"
                | "previewMode"
                | "previewDelay"
                | "groupClick"
                | "wheelWindows"
                | "startView"
                | "startSize"
                | "startPlace"
                | "showPinned"
                | "stripWhen"
                | "taskbarDate"
                | "taskbarTime"
                | "clock"
                | "clockClick"
                | "battery"
                | "switchAtBar"
        )
}

impl PortableLayout {
    pub(crate) fn theme(&self) -> &str {
        &self.theme
    }

    pub(crate) fn read(path: &Path) -> Result<Self, String> {
        let (file, size) = files::open_file(path, FileKind::Layout)?;
        if size > LIMIT as u64 {
            return Err(INVALID.into());
        }
        let mut bytes = Vec::with_capacity(size as usize);
        file.take(LIMIT as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "Could not read this layout.")?;
        Self::decode(&bytes).map_err(String::from)
    }

    fn decode(bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.len() > LIMIT {
            return Err(INVALID);
        }
        let layout: Self = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
        if layout.version != 1
            || !themes::NAMES.contains(&layout.theme.as_str())
            || !layout
                .values
                .iter()
                .all(|(key, value)| portable(key) && valid_setting(key, value))
            || !layout
                .opacity
                .iter()
                .all(|(id, value)| builtin(id) && *value <= 100)
            || layout
                .shortcuts
                .as_ref()
                .is_some_and(|s| !crate::panels::quick::valid_shortcuts(s))
        {
            return Err(INVALID);
        }
        Ok(layout)
    }

    fn encode(settings: &Settings) -> Result<Vec<u8>, &'static str> {
        let layout = Self {
            version: 1,
            theme: settings.text("theme").to_owned(),
            values: settings
                .values
                .iter()
                .filter(|(key, _)| portable(key))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            opacity: settings
                .pill_opacity
                .iter()
                .filter(|(key, _)| builtin(key))
                .map(|(k, v)| (k.clone(), *v))
                .collect(),
            shortcuts: settings.extra("quickTiles").cloned(),
        };
        let bytes = serde_json::to_vec_pretty(&layout).map_err(|_| INVALID)?;
        Self::decode(&bytes)?;
        Ok(bytes)
    }

    pub(crate) fn export(settings: &Settings, folder: &Path) -> Result<String, String> {
        let bytes = Self::encode(settings)?;
        files::local_directory(folder)?;
        for n in 1..=1000 {
            let name = format!("Glass layout {n}.glasslayout");
            let mut file = match File::create_new(folder.join(&name)) {
                Ok(file) => file,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("Could not create a layout file. {e}")),
            };
            file.write_all(&bytes)
                .and_then(|_| file.sync_all())
                .map_err(|e| format!("Incomplete layout file. {e}"))?;
            return Ok(name);
        }
        Err("Choose another folder for your layout.".into())
    }

    pub(crate) fn apply(self, settings: &mut Settings) -> Result<(), &'static str> {
        // Validate the entire candidate before exposing any part to the renderer.
        let mut candidate = settings.snapshot();
        candidate.set_text("theme", &self.theme);
        candidate.values.retain(|k, _| !portable(k));
        candidate.values.extend(self.values);
        candidate.pill_opacity.retain(|id, _| !builtin(id));
        candidate.pill_opacity.extend(self.opacity);
        if let Some(tiles) = self.shortcuts {
            candidate.set_extra("quickTiles", tiles);
        } else {
            candidate.extra.remove("quickTiles");
        }
        candidate.validate().map_err(|_| INVALID)?;
        if !candidate.fits_next_save() {
            return Err("This layout would exceed the local settings limit.");
        }
        *settings = candidate;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn transfer_preserves_local_data_and_never_accepts_permission_changes() {
        let mut source = Settings::default();
        source.set_text("theme", "Linux");
        source.set_text("name", "Private");
        source.set_text("position", "Left");
        source.set_text("appMarker", "Lines");
        source.set_number("opacity:apps", 60);
        source.set_extra("home", json!({"todo":[{"text":"Private","done":false}]}));
        source.set_extra(
            "quickTiles",
            json!([
                "night", "focus", "hardware", "mixer", "airplane", "snip", "timer", "power"
            ]),
        );
        let bytes = PortableLayout::encode(&source).unwrap();
        assert!(!std::str::from_utf8(&bytes).unwrap().contains("Private"));
        let mut local = Settings::default();
        local.set_text("name", "Local");
        let access = local.enabled("mediaBands");
        PortableLayout::decode(&bytes)
            .unwrap()
            .apply(&mut local)
            .unwrap();
        assert_eq!(local.text("theme"), "Linux");
        assert_eq!(local.text("name"), "Local");
        assert_eq!(local.text("position"), "Left");
        assert_eq!(local.text("appMarker"), "Lines");
        assert_eq!(local.pill_opacity.get("apps"), Some(&60));
        assert_eq!(local.extra("quickTiles"), source.extra("quickTiles"));
        for (key, value) in [
            ("mediaBands", json!(true)),
            ("name", json!("Private")),
            ("size", json!(-9)),
            ("feed.custom1", json!("key")),
            ("rotateLive", json!(true)),
            ("accent", json!("bad")),
        ] {
            let mut data: Value = serde_json::from_slice(&bytes).unwrap();
            data["values"][key] = value;
            assert!(
                PortableLayout::decode(&serde_json::to_vec(&data).unwrap()).is_err(),
                "{key}"
            );
        }
        assert!(PortableLayout::decode(&vec![0; LIMIT + 1]).is_err());
        let mut invalid = PortableLayout::decode(&bytes).unwrap();
        invalid.values.insert("size".into(), json!(1));
        assert!(invalid.apply(&mut local).is_err());
        assert_eq!(local.text("name"), "Local");
        assert_eq!(local.enabled("mediaBands"), access);
        assert_ne!(local.number("size"), 1);
    }

    #[test]
    #[ignore = "offscreen layout review, no file picker"]
    fn trial_layout_review_rejects_stale_apply_after_cancel() {
        use crate::desktop::Desktop;
        use glass_ui::view::{Application, Event, Key, View};
        let mut d = Desktop::new();
        d.cfg = Settings::default();
        let mut source = Settings::default();
        source.set_text("theme", "Linux");
        let bytes = PortableLayout::encode(&source).unwrap();
        let stage = || Some(Box::new(PortableLayout::decode(&bytes).unwrap()));
        d.command("settings:General");
        d.layout_review = stage();
        d.draw(&mut View::new(1366., 768., (-1., -1.), true));
        for key in ["cancelLayout", "applyLayout"] {
            assert!(d.actions.iter().any(|hit| hit.action == key));
        }
        d.event(Event::Key(Key::Escape, false, false));
        assert!(d.layout_review.is_none());
        d.command("applyLayout");
        assert_ne!(d.cfg.text("theme"), "Linux");
        d.layout_review = stage();
        d.command("applyLayout");
        assert_eq!(d.cfg.text("theme"), "Linux");
        assert!(d.layout_review.is_none() && d.changed);
    }

    #[test]
    fn layout_files_do_not_overwrite_each_other() {
        let folder = std::env::temp_dir().join(format!("glass-layout-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        let mut cfg = Settings::default();
        let first = folder.join(PortableLayout::export(&cfg, &folder).unwrap());
        cfg.set_text("theme", "Linux");
        let second = folder.join(PortableLayout::export(&cfg, &folder).unwrap());
        assert_ne!(first, second);
        assert_eq!(
            PortableLayout::read(&first).unwrap().theme(),
            Settings::default().text("theme")
        );
        assert_eq!(PortableLayout::read(&second).unwrap().theme(), "Linux");
        std::fs::remove_file(first).unwrap();
        std::fs::remove_file(second).unwrap();
        std::fs::remove_dir(folder).unwrap();
    }
}
