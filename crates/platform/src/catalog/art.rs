//! Keep full-resolution icon sources out of the process-wide jumbo list.
//! The renderer keeps only its bounded, DPI-sized Direct2D textures.
use super::*;
use std::cell::RefCell;
use windows::{
    Win32::{Foundation::SIZE, Graphics::Gdi::HBITMAP},
    core::Owned,
};

type PinIcons = Vec<(usize, crate::drawing::IconPixels)>;
thread_local! {
    // The worker passes only pixels. All COM objects stay in their apartment.
    static FIRST_PAINT: RefCell<PinIcons> = const { RefCell::new(Vec::new()) };
}

pub struct Discovery {
    apps: Vec<String>,
    skipped: usize,
    pins: PinIcons,
}

impl Discovery {
    pub const PIN_LIMIT: usize = 16;

    // Sizes are the requested icon widths in DIPs before launcher magnification.
    pub fn load(saved: &Value, pins: &[(String, f32)]) -> Self {
        let mut ready = PinIcons::new();
        let (apps, skipped) = discover_with(saved, |apps| {
            if !pins.is_empty()
                && let Ok(scaler) = crate::drawing::IconScaler::new()
            {
                let mut remaining = 1024 * 1024;
                for (name, size) in pins.iter().take(Self::PIN_LIMIT * 2) {
                    if let Some(i) = apps.iter().position(|app| app.eq_ignore_ascii_case(name))
                        && !ready.iter().any(|(index, _)| *index == i)
                        && let Some(icon) = scaler.prepare(i, *size, remaining)
                    {
                        remaining -= icon.bytes();
                        ready.push((i, icon));
                    }
                }
            }
        });
        Self {
            apps,
            skipped,
            pins: ready,
        }
    }

    pub fn publish(self) -> (Vec<String>, usize) {
        FIRST_PAINT.set(self.pins);
        (self.apps, self.skipped)
    }
}

pub(crate) fn discard_unused() {
    FIRST_PAINT.take();
}

pub(crate) fn take_prepared(index: usize, edge: u32) -> Option<crate::drawing::IconPixels> {
    FIRST_PAINT.with_borrow_mut(|pins| {
        let pos = pins
            .iter()
            .position(|(i, icon)| *i == index && icon.fits(edge))?;
        Some(pins.swap_remove(pos).1)
    })
}

// The AppsFolder image factory resolves scale-qualified package assets even
// when the legacy IExtractIcon handler supplies no usable icon location.
pub(crate) fn package_image(index: usize, edge: u32) -> Option<Owned<HBITMAP>> {
    let pidl = {
        let apps = APPS.get()?.try_read().ok()?;
        let Target::Package(_, Some(identity)) = &apps.get(index)?.target else {
            return None;
        };
        Arc::clone(identity)
    };
    let side = edge.clamp(1, 256) as i32;
    let size = SIZE { cx: side, cy: side };
    // SAFETY: Discovery copied the complete, terminated PIDL from a registered
    // AppsFolder entry. Keep it alive for this call, never the COM interface.
    // GetImage gives us an owned bitmap, released on every conversion path.
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromIDList(pidl.as_ptr().cast()).ok()?;
        let bitmap = item
            .GetImage(size, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)
            .ok()?;
        (!bitmap.is_invalid()).then(|| Owned::new(bitmap))
    }
}

// GRPICONDIR uses a zero byte for each 256-pixel axis. Check the first
// group before asking Windows for 256px, since it will otherwise magnify
// legacy 16/32px resources and hide the fact that a smaller icon was used.
fn has_large_art(data: &[u8]) -> Option<bool> {
    let [0, 0, 1, 0, lo, hi, entries @ ..] = data else {
        return None;
    };
    let count = usize::from(u16::from_le_bytes([*lo, *hi]));
    if count == 0 {
        return None;
    }
    let records = entries.get(..count * 14)?;
    Some(records.chunks_exact(14).any(|r| r[..2] == [0, 0]))
}

pub(super) fn large_art(path: &HSTRING) -> Option<bool> {
    use windows::{
        Win32::{Foundation::HMODULE, System::LibraryLoader::*},
        core::BOOL,
    };
    unsafe extern "system" fn first(
        module: HMODULE,
        kind: PCWSTR,
        name: PCWSTR,
        out: isize,
    ) -> BOOL {
        // SAFETY: EnumResourceNamesW borrows the module and the result slot
        // synchronously. The data-only mapping owns the bounded resource.
        unsafe {
            let resource = FindResourceW(Some(module), name, kind);
            if resource.is_invalid() {
                return false.into();
            }
            let size = SizeofResource(Some(module), resource) as usize;
            if (20..=65536).contains(&size)
                && let Ok(data) = LoadResource(Some(module), resource)
            {
                let p = LockResource(data).cast::<u8>();
                if !p.is_null() {
                    *(out as *mut Option<bool>) =
                        has_large_art(std::slice::from_raw_parts(p, size));
                }
            }
        }
        false.into()
    }
    let mut found = None;
    // SAFETY: The caller holds the validated local executable open against
    // changes. Map resources as data only, without executing the program.
    unsafe {
        let module = LoadLibraryExW(
            path,
            None,
            LOAD_LIBRARY_AS_DATAFILE_EXCLUSIVE | LOAD_LIBRARY_AS_IMAGE_RESOURCE,
        )
        .ok()?;
        let module = Owned::new(module);
        let _ = EnumResourceNamesW(
            Some(*module),
            RT_GROUP_ICON,
            Some(first),
            (&raw mut found) as isize,
        );
    }
    found
}

pub(super) fn extract(target: Target) -> Option<HICON> {
    let mut result = HICON::default();
    // SAFETY: Revalidate the executable and keep it stable through extraction.
    // For a package, use only its own non-file shell handler. Never follow
    // a shortcut or a handler-supplied external icon filename.
    unsafe {
        match target {
            Target::Program(program) => {
                if !program.large_art? {
                    return None;
                }
                let (_file, id) = checked(&program.path)?;
                if id != program.identity {
                    return None;
                }
                let path = HSTRING::from(program.path.as_os_str());
                SHDefExtractIconW(&path, 0, 0, Some(&mut result), None, 256)
                    .ok()
                    .ok()?;
            }
            Target::Package(_, identity) => {
                // Exact copy from SHGetIDListFromObject including its terminator.
                let pidl = identity?;
                let item: IShellItem = SHCreateItemFromIDList(pidl.as_ptr().cast()).ok()?;
                let handler: IExtractIconW = item.BindToHandler(None, &BHID_SFUIObject).ok()?;
                let mut location = [0u16; 1024];
                let (mut ix, mut flags) = (0, 0);
                handler
                    .GetIconLocation(0, &mut location, &mut ix, &mut flags)
                    .ok()?;
                if !location.contains(&0) || flags & GIL_NOTFILENAME == 0 {
                    return None;
                }
                handler
                    .Extract(
                        PCWSTR(location.as_ptr()),
                        ix as u32,
                        Some(&mut result),
                        None,
                        256,
                    )
                    .ok()?;
            }
            Target::Computer => return None,
        }
    }
    (!result.is_invalid()).then_some(result)
}

#[test]
fn prepared_icons_are_consumed_once_and_expire_after_paint() {
    let prepared = Discovery {
        apps: vec![],
        skipped: 0,
        pins: vec![(5, Default::default()), (6, Default::default())],
    };
    prepared.publish();
    assert!(take_prepared(7, 0).is_none());
    assert!(take_prepared(5, 1).is_none());
    assert!(take_prepared(5, 0).is_some());
    assert!(take_prepared(5, 0).is_none());
    discard_unused();
    assert!(take_prepared(6, 0).is_none());
}

#[test]
fn high_resolution_requires_a_complete_group_and_both_dimensions() {
    let mut data = [0; 34];
    data[..8].copy_from_slice(&[0, 0, 1, 0, 2, 0, 32, 32]);
    assert_eq!(has_large_art(&data), Some(true));
    data[21] = 48;
    assert_eq!(has_large_art(&data), Some(false));
    assert_eq!(has_large_art(&data[..33]), None);
    data[2] = 2;
    assert_eq!(has_large_art(&data), None);
    assert_eq!(has_large_art(&[]), None);
}
