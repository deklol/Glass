//! Read Explorer's artwork only. Registry metadata never supplies live buttons,
//! commands or executable targets. Missing or ambiguous artwork stays unset.
use super::buttons::TrayButton;
use std::{path::Path, sync::Arc};
use windows::{
    Win32::{
        Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS},
        System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegEnumKeyW,
            RegGetValueW, RegOpenKeyExW,
        },
    },
    core::{Owned, PCWSTR, w},
};

fn normalized(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

// Explorer's cached USB eject glyph has no InitialTooltip on some Windows builds.
const EJECT: &str = "{7820AE78-23E3-4229-82C1-E41CB67D5B9C}";

fn application(path: &str, guid: impl FnOnce() -> String) -> String {
    let name = Path::new(path.trim_matches('"'))
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let stem = normalized(name);
    if stem == "explorer" && guid().eq_ignore_ascii_case(EJECT) {
        return "safelyremovehardware".into();
    }
    match stem.as_str() {
        "vgtray" => "riotvanguard".into(),
        "nvdisplaycontainer" | "nvcontainer" => "nvidiasettings".into(),
        // A single host can own several unrelated notification icons.
        "explorer" | "svchost" | "rundll32" | "dllhost" => String::new(),
        _ => stem,
    }
}

// A changing status can follow an app label. Require a word boundary so
// "Steam" cannot capture "SteamVR" or "Discord" capture "DiscordPTB".
fn prefix(text: &str, label: &str) -> bool {
    if label.len() < 4 {
        return false;
    }
    let mut label = label.chars();
    for c in text.chars().flat_map(char::to_lowercase) {
        if label.as_str().is_empty() {
            return !c.is_alphanumeric();
        }
        if c.is_alphanumeric() && label.next() != Some(c) {
            return false;
        }
    }
    false
}

fn rank(live: &str, name: &str, tooltip: &str, tip: &str, app: &str) -> u8 {
    if name.is_empty() {
        0
    } else if live.trim().eq_ignore_ascii_case(tooltip.trim()) {
        5
    } else if name == tip {
        4
    } else if name == app {
        3
    } else if prefix(live, app) || prefix(live, tip) {
        2
    } else {
        u8::from(prefix(tooltip, name))
    }
}

#[derive(Default)]
struct Choice {
    rank: u8,
    app: String,
    pixels: u32,
    image: Option<Arc<[u8]>>,
}

impl Choice {
    fn consider(&mut self, rank: u8, app: &str, pixels: u32, png: &[u8]) {
        if rank <= self.rank {
            let Some(current) = &self.image else { return };
            if rank < self.rank || current.as_ref() == png {
                return;
            }
            if app.is_empty() || self.app != app {
                // A tie between different owners stays ambiguous until a better match.
                self.image = None;
                return;
            }
            if pixels <= self.pixels {
                return;
            }
        }
        self.rank = rank;
        self.app = app.to_owned();
        self.pixels = pixels;
        self.image = Some(Arc::from(png));
    }
}

fn icon_pixels(png: &[u8]) -> Option<u32> {
    if png.len() < 45
        || !png.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
        || !png.ends_with(b"\0\0\0\0IEND\xaeB\x60\x82")
    {
        return None;
    }
    let width = u32::from_be_bytes(png[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(png[20..24].try_into().ok()?);
    if !(1..=256).contains(&width) || !(1..=256).contains(&height) {
        return None;
    }
    Some(width * height)
}

fn text(root: HKEY, child: PCWSTR, key: PCWSTR) -> String {
    let mut buf = [0u16; 1024];
    let mut size = size_of_val(&buf) as u32;
    // SAFETY: The enumerated child and static value name are NUL terminated.
    // RegGetValueW writes at most size bytes into the aligned UTF-16 buffer.
    let status = unsafe {
        RegGetValueW(
            root,
            child,
            key,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status != ERROR_SUCCESS || !size.is_multiple_of(2) {
        return String::new();
    }
    let value = &buf[..size as usize / 2];
    let value = value.strip_suffix(&[0]).unwrap_or(value);
    if value.contains(&0) {
        return String::new();
    }
    String::from_utf16(value).unwrap_or_default()
}

pub(super) fn assign(items: &mut [TrayButton]) {
    let mut targets: Vec<_> = items
        .iter_mut()
        .filter(|item| item.image.is_none() && !item.name.is_empty())
        .map(|item| (normalized(&item.name), Choice::default(), item))
        .collect();
    if targets.is_empty() {
        return;
    }
    let mut key = HKEY::default();
    // SAFETY: This read-only handle is owned only on successful open.
    let root = unsafe {
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!(r"Control Panel\NotifyIconSettings"),
            None,
            KEY_READ,
            &mut key,
        ) != ERROR_SUCCESS
        {
            return;
        }
        Owned::new(key)
    };
    let mut bytes = vec![0u8; 64 * 1024];
    for index in 0..512 {
        let mut child = [0u16; 256];
        // SAFETY: A successful enumeration returns a terminated name in child.
        match unsafe { RegEnumKeyW(*root, index, Some(&mut child)) } {
            ERROR_SUCCESS => {}
            ERROR_MORE_DATA => continue,
            _ => break,
        }
        let child = PCWSTR(child.as_ptr());
        let tooltip = text(*root, child, w!("InitialTooltip"));
        let tip = normalized(&tooltip);
        let app = application(&text(*root, child, w!("ExecutablePath")), || {
            text(*root, child, w!("IconGuid"))
        });
        let mut matches = targets
            .iter_mut()
            .filter_map(|(name, best, item)| {
                let score = rank(&item.name, name, &tooltip, &tip, &app);
                (score > 0 && score >= best.rank).then_some((best, score))
            })
            .peekable();
        if matches.peek().is_none() {
            continue;
        }
        let mut size = bytes.len() as u32;
        // SAFETY: The child stays live for this synchronous typed read. Larger
        // values fail without a retry or a registry-controlled allocation.
        let status = unsafe {
            RegGetValueW(
                *root,
                child,
                w!("IconSnapshot"),
                RRF_RT_REG_BINARY,
                None,
                Some(bytes.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        if status != ERROR_SUCCESS {
            continue;
        }
        let png = &bytes[..size as usize];
        if let Some(pixels) = icon_pixels(png) {
            for (best, rank) in matches {
                best.consider(rank, &app, pixels, png);
            }
        }
    }
    for (_, best, item) in targets {
        item.image = best.image;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn score(live: &str, tip: &str, path: &str) -> u8 {
        rank(
            live,
            &normalized(live),
            tip,
            &normalized(tip),
            &application(path, String::new),
        )
    }

    #[test]
    fn live_names_use_stems_and_bounded_status_prefixes() {
        for (name, exe) in [
            ("Epic Games Launcher", "EpicGamesLauncher"),
            ("NVIDIA Settings", "NVDisplay.Container"),
            ("ChatGPT", "ChatGPT"),
            ("ShareX - Ready", "ShareX"),
            ("vibranceGUI", "vibranceGUI"),
            ("Discord\nOnline", "Discord"),
            ("Riot Vanguard", "vgtray"),
            ("Battle.net", "Battle.net"),
            ("Steam", "steam"),
            ("X-Mouse Button Control", "XMouseButtonControl"),
        ] {
            assert!(score(name, "", &format!(r"C:\Apps\{exe}.exe")) > 0);
        }
        assert!(score("NVIDIA", "NVIDIA Settings", "nvcontainer.exe") > 0);
        assert!(
            score(
                "Safely Remove Hardware and Eject Media",
                "Safely Remove Hardware",
                "explorer.exe"
            ) > 0
        );
        assert_eq!(score("Safely Remove Hardware", "", "explorer.exe"), 0);
        assert_eq!(score("", "", ""), 0);
        assert_eq!(score("SteamVR", "Steam", "Steam.exe"), 0);
        assert_eq!(score("Discord", "DiscordPTB", "DiscordPTB.exe"), 0);
    }

    #[test]
    fn eject_fallback_needs_both_explorer_and_the_matching_icon_guid() {
        let live = "Safely Remove Hardware and Eject Media";
        let score = |path, guid: &str| {
            rank(
                live,
                &normalized(live),
                "",
                "",
                &application(path, || guid.into()),
            )
        };
        assert!(score("Explorer.exe", EJECT) > 0);
        assert_eq!(score("Explorer.exe", ""), 0);
        assert_eq!(score("Explorer.exe", "{other}"), 0);
        assert_eq!(score("other.exe", EJECT), 0);
    }

    #[test]
    fn unrelated_equal_matches_stay_unset_until_stronger_evidence() {
        let exact = score("ChatGPT", "ChatGPT", "client.exe");
        let stem = score("ChatGPT", "", "ChatGPT.exe");
        let weak = score("ChatGPT", "ChatGPT - Ready", "client.exe");
        assert!(exact > stem && stem > weak && weak > 0);
        let mut best = Choice::default();
        best.consider(weak, "left", 256, &[1]);
        best.consider(weak, "right", 256, &[2]);
        best.consider(weak, "left", 256, &[1]);
        assert!(best.image.is_none());
        best.consider(exact, "app", 256, &[3]);
        best.consider(exact, "app", 1024, &[4]);
        best.consider(stem, "other", 4096, &[5]);
        assert_eq!(best.image.as_deref(), Some([4].as_slice()));
    }

    #[test]
    fn snapshot_header_rejects_truncation_wrong_types_and_oversized_dimensions() {
        let mut png = [0u8; 45];
        png[..16].copy_from_slice(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR");
        png[19] = 32;
        png[23] = 32;
        png[33..].copy_from_slice(b"\0\0\0\0IEND\xaeB\x60\x82");
        assert_eq!(icon_pixels(&png), Some(1024));
        assert_eq!(icon_pixels(&png[..44]), None);
        png[18] = 1;
        assert_eq!(icon_pixels(&png), None);
        png[18] = 0;
        png[23] = 0;
        assert_eq!(icon_pixels(&png), None);
        png[23] = 32;
        png[0] = 0;
        assert_eq!(icon_pixels(&png), None);
    }
}
