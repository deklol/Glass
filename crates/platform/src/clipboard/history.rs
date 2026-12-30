//! One explicit WinRT operation on a short-lived application worker.
use windows::{
    ApplicationModel::DataTransfer::{
        Clipboard, ClipboardHistoryItem, ClipboardHistoryItemsResultStatus as HistoryStatus,
        SetHistoryItemAsContentStatus as SelectStatus, StandardDataFormats as Format,
    },
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
};

#[derive(Clone, Debug)]
pub struct Entry {
    pub id: String,
    pub label: String,
    pub has_text: bool,
}

const UNAVAILABLE: &str = "Windows clipboard history is unavailable. Check Win + V.";
const DENIED: &str = "Windows denied clipboard access. Focus Glass and try again.";
const STALE: &str = "Clipboard item no longer available. Refresh the list.";

fn ready(status: HistoryStatus) -> Result<(), String> {
    match status {
        HistoryStatus::Success => Ok(()),
        HistoryStatus::ClipboardHistoryDisabled => {
            Err("Clipboard history is off. Check Win + V.".into())
        }
        HistoryStatus::AccessDenied => Err(DENIED.into()),
        _ => Err(UNAVAILABLE.into()),
    }
}

fn selected(status: SelectStatus) -> Result<(), String> {
    match status {
        SelectStatus::Success => Ok(()),
        SelectStatus::ItemDeleted => Err(STALE.into()),
        SelectStatus::AccessDenied => Err(DENIED.into()),
        _ => Err(UNAVAILABLE.into()),
    }
}

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: Created only after RoInitialize succeeded on this worker.
        unsafe { RoUninitialize() }
    }
}

fn with_items<T>(
    action: impl FnOnce(Vec<ClipboardHistoryItem>) -> Result<T, String>,
) -> Result<T, String> {
    // SAFETY: The caller supplies a worker, never the desktop STA. Release
    // all WinRT references before uninitialising this worker's apartment.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map_err(|_| UNAVAILABLE)?;
    let _apartment = Apartment;
    let result = Clipboard::GetHistoryItemsAsync()
        .and_then(|request| request.join())
        .map_err(|_| UNAVAILABLE)?;
    ready(result.Status().map_err(|_| UNAVAILABLE)?)?;
    let items = result.Items().map_err(|_| UNAVAILABLE)?;
    let mut snapshot = Vec::new();
    for index in 0..items.Size().map_err(|_| UNAVAILABLE)? {
        snapshot.push(items.GetAt(index).map_err(|_| STALE)?);
    }
    action(snapshot)
}

// Listing is metadata-only. Rich text and links may also offer plain text.
fn kind(item: &ClipboardHistoryItem) -> (&'static str, bool) {
    if let Ok(view) = item.Content() {
        type Getter = fn() -> windows::core::Result<windows::core::HSTRING>;
        let available =
            |format: Getter| format().and_then(|id| view.Contains(&id)).unwrap_or(false);
        let text = available(Format::Text);
        let types: [(Getter, &str); 5] = [
            (Format::StorageItems, "Files"),
            (Format::Bitmap, "Image"),
            (Format::WebLink, "Link"),
            (Format::Html, "Formatted text"),
            (Format::Rtf, "Formatted text"),
        ];
        for (format, label) in types {
            if available(format) {
                return (label, text);
            }
        }
        if text {
            return ("Text", true);
        }
    }
    ("Clipboard item", false)
}

fn label(kind: &str, ticks: i64) -> String {
    let seconds = ticks / 10_000_000 - 11_644_473_600;
    let Some(time) = u64::try_from(seconds)
        .ok()
        .and_then(crate::sources::at_local_time)
    else {
        return kind.into();
    };
    format!(
        "{kind} · {:02}/{:02} {:02}:{:02}:{:02}",
        time.day, time.month, time.hour, time.minute, time.second
    )
}

pub fn history() -> Result<Vec<Entry>, String> {
    with_items(|items| {
        items
            .into_iter()
            .map(|item| {
                let id = item.Id().map_err(|_| STALE)?;
                let id = String::from_utf16(&id).map_err(|_| STALE)?;
                if id.is_empty() {
                    return Err(STALE.into());
                }
                let ticks = item.Timestamp().map_err(|_| STALE)?.UniversalTime;
                let (kind, has_text) = kind(&item);
                Ok(Entry {
                    id,
                    label: label(kind, ticks),
                    has_text,
                })
            })
            .collect()
    })
}

// History may reorder between display and click. Reacquire by Windows ID,
// never by list index, and never fall back to clearing the live clipboard.
fn with_item(
    id: &str,
    action: impl FnOnce(&ClipboardHistoryItem) -> Result<(), String>,
) -> Result<(), String> {
    if id.is_empty() {
        return Err(STALE.into());
    }
    with_items(|items| {
        for item in &items {
            if item
                .Id()
                .map_err(|_| STALE)?
                .iter()
                .copied()
                .eq(id.encode_utf16())
            {
                return action(item);
            }
        }
        Err(STALE.into())
    })
}

pub fn select(id: &str) -> Result<(), String> {
    with_item(id, |item| {
        selected(Clipboard::SetHistoryItemAsContent(item).map_err(|_| UNAVAILABLE)?)
    })
}

#[derive(Clone, Copy)]
pub enum ColourFormat {
    Rgb,
    Hsl,
}

impl ColourFormat {
    fn convert(self, text: &[u16]) -> Option<String> {
        // Bound the UTF-8 copy even when Windows returned a large text object.
        if text.len() > 64 {
            return None;
        }
        let value = String::from_utf16(text).ok()?;
        let hex = value.trim();
        let expanded;
        let hex = if let [b'#', r, g, b] = hex.as_bytes() {
            expanded = [b'#', *r, *r, *g, *g, *b, *b];
            std::str::from_utf8(&expanded).ok()?
        } else {
            hex
        };
        let [_, r, g, b] = glass_ui::style::parse_hex(hex)?.to_be_bytes();
        Some(match self {
            Self::Rgb => format!("rgb({r}, {g}, {b})"),
            Self::Hsl => hsl(r, g, b),
        })
    }
}

fn hsl(r: u8, g: u8, b: u8) -> String {
    let [r, g, b] = [r, g, b].map(f64::from);
    let high = r.max(g).max(b);
    let low = r.min(g).min(b);
    let range = high - low;
    let sum = high + low;
    let (hue, saturation) = if range == 0. {
        (0., 0.)
    } else {
        let sector = if high == r {
            ((g - b) / range).rem_euclid(6.)
        } else if high == g {
            2. + (b - r) / range
        } else {
            4. + (r - g) / range
        };
        (60. * sector, 100. * range / sum.min(510. - sum))
    };
    let rounded = |n: f64| (n * 100.).round() / 100.;
    format!(
        "hsl({}, {}%, {}%)",
        rounded(hue),
        rounded(saturation),
        rounded(100. * sum / 510.)
    )
}

pub fn copy_colour(id: &str, format: ColourFormat, expected: u32) -> Result<(), String> {
    super::check_sequence(expected, super::sequence())?;
    with_item(id, |item| {
        let data = item.Content().map_err(|_| STALE)?;
        if !Format::Text()
            .and_then(|key| data.Contains(&key))
            .map_err(|_| DENIED)?
        {
            return Err(STALE.into());
        }
        let text = data
            .GetTextAsync()
            .and_then(|op| op.join())
            .map_err(|_| DENIED)?;
        let output = format
            .convert(&text)
            .ok_or("Choose text containing only #RGB or #RRGGBB.")?;
        let encoded = super::encode(&output).ok_or("Could not prepare the colour.")?;
        // Recheck the sequence under the clipboard lock after the async read.
        super::publish_private(expected, super::UNICODE_TEXT, &encoded)
    })
}

pub fn remove(id: &str) -> Result<(), String> {
    with_item(id, |item| {
        if Clipboard::DeleteItemFromHistory(item).map_err(|_| UNAVAILABLE)? {
            Ok(())
        } else {
            Err("Windows could not remove this history item.".into())
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_denied_deleted_and_unknown_states_never_report_success() {
        assert!(ready(HistoryStatus::Success).is_ok());
        assert!(ready(HistoryStatus::ClipboardHistoryDisabled).is_err());
        assert_eq!(ready(HistoryStatus::AccessDenied).unwrap_err(), DENIED);
        assert!(ready(HistoryStatus(-1)).is_err());
        assert!(selected(SelectStatus::Success).is_ok());
        assert_eq!(selected(SelectStatus::AccessDenied).unwrap_err(), DENIED);
        assert_eq!(selected(SelectStatus::ItemDeleted).unwrap_err(), STALE);
        assert!(selected(SelectStatus(-1)).is_err());
    }

    #[test]
    fn labels_use_only_the_type_and_local_time() {
        assert_eq!(label("Image", 0), "Image");
        assert!(label("Text", 133_000_000_000_000_000).starts_with("Text · "));
    }

    #[test]
    fn css_colour_conversion_handles_shorthand_and_all_hue_sectors() {
        let convert =
            |mode: ColourFormat, hex: &str| mode.convert(&hex.encode_utf16().collect::<Vec<_>>());
        assert_eq!(
            convert(ColourFormat::Rgb, " #aB0\n").as_deref(),
            Some("rgb(170, 187, 0)")
        );
        for (hex, expected) in [
            ("#000", "0, 0%, 0%"),
            ("#fff", "0, 0%, 100%"),
            ("#808080", "0, 0%, 50.2%"),
            ("#F00", "0, 100%, 50%"),
            ("#ff0", "60, 100%, 50%"),
            ("#0f0", "120, 100%, 50%"),
            ("#0ff", "180, 100%, 50%"),
            ("#00f", "240, 100%, 50%"),
            ("#f0f", "300, 100%, 50%"),
            ("#336699", "210, 50%, 40%"),
            ("#99ccff", "210, 100%, 80%"),
        ] {
            assert_eq!(
                convert(ColourFormat::Hsl, hex),
                Some(format!("hsl({expected})"))
            );
        }
        for invalid in [
            "123456",
            "secret #abc",
            "#abcd",
            "#11223344",
            "#GGG",
            "#fff\0",
        ] {
            assert!(convert(ColourFormat::Rgb, invalid).is_none());
        }
        assert!(ColourFormat::Hsl.convert(&[0xd800]).is_none());
        assert!(ColourFormat::Rgb.convert(&[32; 65]).is_none());
    }
}
