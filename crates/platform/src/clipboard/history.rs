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

// Never fetch the text, image, URI, source name, file list or custom format
// names. Only ask whether a known Windows format is available.
fn kind(item: &ClipboardHistoryItem) -> &'static str {
    if let Ok(view) = item.Content() {
        type Getter = fn() -> windows::core::Result<windows::core::HSTRING>;
        let types: [(Getter, &str); 6] = [
            (Format::StorageItems, "Files"),
            (Format::Bitmap, "Image"),
            (Format::WebLink, "Link"),
            (Format::Html, "Formatted text"),
            (Format::Rtf, "Formatted text"),
            (Format::Text, "Text"),
        ];
        for (format, label) in types {
            if format().and_then(|id| view.Contains(&id)).unwrap_or(false) {
                return label;
            }
        }
    }
    "Clipboard item"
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
                Ok(Entry {
                    id,
                    label: label(kind(&item), ticks),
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
}
