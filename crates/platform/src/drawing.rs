use crate::composition::afterglow;
use glass_ui::view::{Afterglow, Draw, Paint, Rect};
use std::{
    cell::RefCell,
    collections::HashMap,
    f32::consts::TAU,
    sync::{Arc, Weak},
};
use windows::Win32::{
    Graphics::Imaging::*,
    System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    UI::WindowsAndMessaging::*,
};
use windows::{
    Graphics::DirectX::Direct3D11::{IDirect3DDevice, IDirect3DSurface},
    UI::Composition::{CompositionDrawingSurface, CompositionGraphicsDevice, Compositor},
    Win32::{
        Foundation::{E_FAIL, E_INVALIDARG, POINT, RECT},
        Graphics::{
            Direct2D::{Common::*, *},
            Direct3D::*,
            Direct3D11::*,
            DirectWrite::*,
            Dxgi::{
                DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_ERROR_UNSUPPORTED, IDXGIAdapter1, IDXGIDevice,
                IDXGISurface,
            },
        },
        System::WinRT::{
            Composition::{ICompositionDrawingSurfaceInterop, ICompositorInterop},
            Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
        },
    },
    core::{BOOL, Interface, PCWSTR, Result, w},
};
use windows_numerics::{Matrix3x2, Vector2};

// A voice roster uses many small portraits. The image byte budget still applies.
const MAX_IMAGES: usize = 96;
const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;

struct Image<T> {
    source: Weak<[u8]>,
    target: (u32, u32),
    focal_y: f32,
    bytes: usize,
    bitmap: T,
}

struct WallFrame {
    source: Weak<[u8]>,
    target: (u32, u32),
    bitmap: ID2D1Bitmap1,
}

// Oldest first. Keep a weak reference so a recycled address cannot match a
// different allocation, and never keep a source alive solely for its bitmap.
struct ImageCache<T>(Vec<Image<T>>);

impl<T> ImageCache<T> {
    fn prune(&mut self) {
        self.0.retain(|item| item.source.strong_count() != 0);
    }

    fn get(&mut self, source: &Weak<[u8]>, target: (u32, u32), focal_y: f32) -> Option<&T> {
        let index = self.0.iter().rposition(|item| {
            item.target == target && item.focal_y == focal_y && Weak::ptr_eq(&item.source, source)
        })?;
        self.0[index..].rotate_left(1);
        self.0.last().map(|item| &item.bitmap)
    }

    fn insert(&mut self, image: Image<T>) {
        if image.bytes > MAX_IMAGE_BYTES {
            return;
        }
        let mut used = self.0.iter().map(|item| item.bytes).sum::<usize>();
        while self.0.len() >= MAX_IMAGES || used + image.bytes > MAX_IMAGE_BYTES {
            used -= self.0.remove(0).bytes;
        }
        self.0.push(image);
    }
}

fn target_pixels(rect: Rect, scale: f32) -> Option<(u32, u32)> {
    let w = rect.width * scale;
    let h = rect.height * scale;
    (w.is_finite() && h.is_finite() && w > 0. && h > 0.).then(|| (w.ceil() as u32, h.ceil() as u32))
}

struct Decode {
    crop: WICRect,
    width: u32,
    height: u32,
}

fn cover(w: u32, h: u32, (tw, th): (u32, u32)) -> Option<Decode> {
    if w == 0 || h == 0 || w.max(h) > 8192 || w.saturating_mul(h) > 16_777_216 || tw == 0 || th == 0
    {
        return None;
    }
    // Trim the longer axis in source pixels, then downsample. Direct2D can
    // cover a larger destination without allocating an enlarged WIC bitmap.
    let aspect = f64::from(tw) / f64::from(th);
    let width = ((f64::from(h) * aspect).round() as u32).clamp(1, w);
    let height = ((f64::from(w) / aspect).round() as u32).clamp(1, h);
    Some(Decode {
        crop: WICRect {
            X: ((w - width) / 2) as i32,
            Y: ((h - height) / 2) as i32,
            Width: width as i32,
            Height: height as i32,
        },
        width: tw.min(width),
        height: th.min(height),
    })
}

// Keep every reference to the in-memory WIC stream inside this call. The
// consumer must finish reading the converter before the source bytes drop.
fn read_pixels<T>(
    factory: &IWICImagingFactory,
    bytes: &[u8],
    target: (u32, u32),
    focal_y: f32,
    consume: impl FnOnce(&IWICFormatConverter, u32, u32) -> Result<T>,
) -> Result<T> {
    // SAFETY: The synchronous decoder, clipper, scaler and converter borrow
    // live input. The frame dimensions are bounded before any pixel copy.
    unsafe {
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let decoder = factory.CreateDecoderFromStream(
            &stream,
            std::ptr::null(),
            WICDecodeMetadataCacheOnDemand,
        )?;
        let frame = decoder.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        let Decode {
            mut crop,
            width,
            height,
        } = cover(w, h, target).ok_or(E_INVALIDARG)?;
        crop.Y = ((h as i32 - crop.Height) as f32 * focal_y) as i32;
        let mut pixels: IWICBitmapSource = frame.into();
        if (crop.Width, crop.Height) != (w as i32, h as i32) {
            let clipper = factory.CreateBitmapClipper()?;
            clipper.Initialize(&pixels, &crop)?;
            pixels = clipper.into();
        }
        if (width as i32, height as i32) != (crop.Width, crop.Height) {
            let scaler = factory.CreateBitmapScaler()?;
            scaler.Initialize(&pixels, width, height, WICBitmapInterpolationModeFant)?;
            pixels = scaler.into();
        }
        let conv = premultiplied(factory, &pixels)?;
        consume(&conv, width, height)
    }
}

// WIC icon bitmaps can have straight alpha. Direct2D needs premultiplied
// pixels, just like the decoded photographs drawn on the same device.
fn premultiplied(
    factory: &IWICImagingFactory,
    pixels: &IWICBitmapSource,
) -> Result<IWICFormatConverter> {
    // SAFETY: The source and converter belong to this apartment. No palette
    // or borrowed pixel buffers escape the synchronous conversion.
    unsafe {
        let converter = factory.CreateFormatConverter()?;
        converter.Initialize(
            pixels,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.,
            WICBitmapPaletteTypeCustom,
        )?;
        Ok(converter)
    }
}

pub(crate) fn validate_picture(bytes: &[u8]) -> Result<()> {
    // SAFETY: The UI thread and picture validation workers initialise COM.
    let factory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    read_pixels(&factory, bytes, (32, 32), 0.5, |source, w, _| {
        // SAFETY: read_pixels caps both output axes at 32, with four bytes per pixel.
        unsafe { source.CopyPixels(std::ptr::null(), 4 * w, &mut [0; 32 * 32 * 4]) }
    })
}

pub struct Painter {
    pub device: CompositionGraphicsDevice,
    graphics: Graphics,
    text: IDWriteFactory,
    fonts: Fonts,
    digits: IDWriteTypography,
    imaging: IWICImagingFactory,
    // Only the current filter transition can keep an oversized bitmap.
    wall: RefCell<Option<WallFrame>>,
    formats: RefCell<HashMap<(u32, i32, u8), IDWriteTextFormat>>,
}

// Each display owns a composition target. The single UI apartment can share
// its graphics devices without retaining them past the last target.
struct Graphics {
    // Bounded once per D2D resource domain, even with multiple displays.
    images: RefCell<ImageCache<ID2D1Bitmap1>>,
    icons: RefCell<Icons<ID2D1Bitmap1>>,
    d3d: ID3D11Device,
    hardware: bool,
    factory: ID2D1Factory1,
}

type IconKey = (isize, usize);

struct Texture<T> {
    edge: u32,
    bytes: usize,
    used: u64,
    bitmap: T,
}

struct Icons<T> {
    bitmaps: HashMap<IconKey, Texture<T>>,
    bytes: usize,
    clock: u64,
}

impl<T> Icons<T> {
    const LIMIT: usize = 128;
    const BUDGET: usize = 4 * 1024 * 1024;

    fn new() -> Self {
        Self {
            bitmaps: HashMap::new(),
            bytes: 0,
            clock: 0,
        }
    }

    fn get(&mut self, key: IconKey, edge: u32) -> Option<&T> {
        let texture = self.bitmaps.get_mut(&key)?;
        if texture.edge < edge {
            return None;
        }
        self.clock += 1;
        texture.used = self.clock;
        Some(&texture.bitmap)
    }

    fn remove(&mut self, key: IconKey) {
        if let Some(old) = self.bitmaps.remove(&key) {
            self.bytes -= old.bytes;
        }
    }

    fn insert(&mut self, key: IconKey, edge: u32, bytes: usize, bitmap: T) {
        if bytes > Self::BUDGET {
            return;
        }
        self.remove(key);
        // Scan only on pressure. Painting a warm launcher never shifts a list
        // or reloads every icon because the Start menu needed one more slot.
        while self.bitmaps.len() >= Self::LIMIT || self.bytes + bytes > Self::BUDGET {
            let Some((&cold, _)) = self.bitmaps.iter().min_by_key(|(_, t)| t.used) else {
                return;
            };
            self.remove(cold);
        }
        self.clock += 1;
        self.bitmaps.insert(
            key,
            Texture {
                edge,
                bytes,
                used: self.clock,
                bitmap,
            },
        );
        self.bytes += bytes;
    }
}

fn select_driver<T>(
    warp: bool,
    hardware: bool,
    mut create: impl FnMut(D3D_DRIVER_TYPE) -> Result<T>,
) -> Result<T> {
    match (warp, hardware) {
        (true, _) => create(D3D_DRIVER_TYPE_WARP),
        (_, true) => create(D3D_DRIVER_TYPE_HARDWARE),
        _ => create(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| create(D3D_DRIVER_TYPE_WARP)),
    }
}

impl Graphics {
    fn attach(compositor: &Compositor) -> Result<(Self, CompositionGraphicsDevice)> {
        let interop: ICompositorInterop = compositor.cast()?;
        // SAFETY: The renderer owns these devices on the UI apartment.
        unsafe {
            let factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let create = |driver| -> Result<_> {
                let d3d = create_device(driver)?;
                let dxgi: IDXGIDevice = d3d.cast()?;
                // Unknown adapters can still paint but never opt into GPU capture.
                let hardware = driver == D3D_DRIVER_TYPE_HARDWARE
                    && dxgi
                        .GetAdapter()
                        .and_then(|adapter| adapter.cast::<IDXGIAdapter1>())
                        .and_then(|adapter| adapter.GetDesc1())
                        .is_ok_and(|desc| desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0);
                if cfg!(feature = "measure-hardware")
                    && driver == D3D_DRIVER_TYPE_HARDWARE
                    && !hardware
                {
                    return Err(DXGI_ERROR_UNSUPPORTED.into());
                }
                let d2d = factory.CreateDevice(&dxgi)?;
                let bridge = interop.CreateGraphicsDevice(&d2d)?;
                Ok((d3d, hardware, bridge))
            };
            let (d3d, hardware, bridge) = select_driver(
                cfg!(feature = "measure-warp"),
                cfg!(feature = "measure-hardware"),
                create,
            )?;
            let graphics = Self {
                images: RefCell::new(ImageCache(Vec::new())),
                icons: RefCell::new(Icons::new()),
                d3d,
                hardware,
                factory,
            };
            Ok((graphics, bridge))
        }
    }
}

pub(crate) struct Fonts {
    pub(crate) text: PCWSTR,
    baseline: f32,
    fluent: Option<IDWriteFont>,
}

impl Fonts {
    pub(crate) fn system(factory: &IDWriteFactory) -> Self {
        let mut collection = None;
        // SAFETY: Query the local system collection. All output values and
        // family-name literals stay valid through the synchronous calls.
        unsafe {
            let _ = factory.GetSystemFontCollection(&mut collection, false);
            let font = |name: PCWSTR| -> Option<IDWriteFont> {
                let collection = collection.as_ref()?;
                let mut index = 0;
                let mut found = BOOL::default();
                collection
                    .FindFamilyName(name, &mut index, &mut found)
                    .ok()?;
                if !found.as_bool() {
                    return None;
                }
                collection
                    .GetFontFamily(index)
                    .ok()?
                    .GetFirstMatchingFont(
                        DWRITE_FONT_WEIGHT_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        DWRITE_FONT_STYLE_NORMAL,
                    )
                    .ok()
            };
            let variable = w!("Segoe UI Variable Text");
            let fallback = w!("Segoe UI");
            let (text, face) = match font(variable) {
                Some(face) => (variable, Some(face)),
                None => (fallback, font(fallback)),
            };
            let mut metrics = DWRITE_FONT_METRICS::default();
            if let Some(face) = face {
                face.GetMetrics(&mut metrics);
            }
            Self {
                text,
                baseline: baseline(&metrics),
                fluent: font(w!("Segoe Fluent Icons")),
            }
        }
    }

    fn supports_symbol(&self, symbol: char) -> bool {
        // SAFETY: The locally resolved face is retained by this painter.
        self.fluent.as_ref().is_some_and(|font| unsafe {
            font.HasCharacter(symbol as u32)
                .is_ok_and(|found| found.as_bool())
        })
    }
}

const LINE_HEIGHT: f32 = 1.36;

fn baseline(metrics: &DWRITE_FONT_METRICS) -> f32 {
    if metrics.designUnitsPerEm == 0 {
        return 1.04;
    }
    // CSS distributes extra line height equally above and below the text.
    let difference = f32::from(metrics.ascent) - f32::from(metrics.descent);
    (LINE_HEIGHT + difference / f32::from(metrics.designUnitsPerEm)) * 0.5
}

fn create_device(driver: D3D_DRIVER_TYPE) -> Result<ID3D11Device> {
    let mut device = None;
    // SAFETY: The driver selects its adapter. Only the device output is requested.
    unsafe {
        D3D11CreateDevice(
            None,
            driver,
            Default::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )?;
    }
    device.ok_or_else(|| E_FAIL.into())
}

impl Painter {
    pub(crate) fn text_position<'a>(
        &self,
        layers: impl Iterator<Item = &'a glass_ui::view::Layer>,
        x: f32,
        y: f32,
    ) -> Option<u32> {
        let (r, value, size, cursor) = layers
            .flat_map(|layer| {
                layer.items.iter().filter_map(move |item| {
                    let Paint::Field {
                        value,
                        size,
                        offsets: (_, cursor),
                        ..
                    } = &item.paint
                    else {
                        return None;
                    };
                    let mut r = item.rect;
                    r.x += layer.bounds.x;
                    r.y += layer.bounds.y;
                    (r.y - 10. <= y && y <= r.y + r.height + 10.)
                        .then_some((r, value, *size, *cursor))
                })
            })
            .last()?;
        if value.is_empty() {
            return Some(0);
        }
        let label = self.text(value, size, DWRITE_FONT_WEIGHT_NORMAL, 0).ok()?;
        let (mut caret, mut line) = (0., 0.);
        let mut metrics = DWRITE_HIT_TEST_METRICS::default();
        let (mut trailing, mut inside) = (
            windows::core::BOOL::default(),
            windows::core::BOOL::default(),
        );
        // SAFETY: The layout and output slots live for both synchronous queries.
        // Use the very same horizontal scroll offset as the drawing pass.
        unsafe {
            label
                .layout
                .HitTestTextPosition(cursor, false, &mut caret, &mut line, &mut metrics)
                .ok()?;
            let local = x - r.x + (caret + 2. - r.width).max(0.);
            label
                .layout
                .HitTestPoint(
                    local,
                    label.height / 2.,
                    &mut trailing,
                    &mut inside,
                    &mut metrics,
                )
                .ok()?;
        }
        Some(
            metrics.textPosition
                + if trailing.as_bool() {
                    metrics.length
                } else {
                    0
                },
        )
    }
    pub fn new(compositor: &Compositor) -> Result<Self> {
        let (graphics, device) = Graphics::attach(compositor)?;
        // SAFETY: The factories and compatible BGRA device remain on the owning UI thread.
        unsafe {
            let text: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let digits = text.CreateTypography()?;
            digits.AddFontFeature(DWRITE_FONT_FEATURE {
                nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                parameter: 1,
            })?;
            Ok(Self {
                device,
                graphics,
                fonts: Fonts::system(&text),
                text,
                digits,
                imaging: CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?,
                wall: RefCell::new(None),
                formats: Default::default(),
            })
        }
    }

    fn text(&self, value: &str, size: f32, weight: DWRITE_FONT_WEIGHT, font: u8) -> Result<Label> {
        let font = if font == 1
            && value
                .chars()
                .next()
                .is_some_and(|ch| !self.fonts.supports_symbol(ch))
        {
            4
        } else {
            font
        };
        let family = match font {
            1 => w!("Segoe Fluent Icons"),
            2 => w!("Consolas"),
            3 => w!("Georgia"),
            4 => w!("Segoe MDL2 Assets"),
            _ => self.fonts.text,
        };
        let utf16: Vec<_> = value.encode_utf16().collect();
        let mut metrics = DWRITE_TEXT_METRICS::default();
        // SAFETY: DirectWrite copies the UTF-16 text. The system supplies the font collection.
        unsafe {
            let mut formats = self.formats.borrow_mut();
            if formats.len() >= 96 {
                formats.clear()
            }
            let key = (size.to_bits(), weight.0, font);
            if let std::collections::hash_map::Entry::Vacant(slot) = formats.entry(key) {
                let format = self.text.CreateTextFormat(
                    family,
                    None,
                    weight,
                    if font == 3 {
                        DWRITE_FONT_STYLE_ITALIC
                    } else {
                        DWRITE_FONT_STYLE_NORMAL
                    },
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("en-GB"),
                )?;
                format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                if font == 0 {
                    format.SetLineSpacing(
                        DWRITE_LINE_SPACING_METHOD_UNIFORM,
                        size * LINE_HEIGHT,
                        size * self.fonts.baseline,
                    )?;
                    let trimming = DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        ..Default::default()
                    };
                    format
                        .SetTrimming(&trimming, &self.text.CreateEllipsisTrimmingSign(&format)?)?;
                }
                slot.insert(format);
            }
            let format = &formats[&key];
            let layout = self.text.CreateTextLayout(&utf16, format, 4096., 256.)?;
            if font == 0 && value.as_bytes().iter().any(u8::is_ascii_digit) {
                layout.SetTypography(
                    &self.digits,
                    DWRITE_TEXT_RANGE {
                        startPosition: 0,
                        length: utf16.len() as u32,
                    },
                )?;
            }
            layout.GetMetrics(&mut metrics)?;
            Ok(Label {
                layout,
                width: metrics.width,
                height: metrics.height,
            })
        }
    }

    pub fn title_width(&self, title: &glass_ui::view::Title) -> Result<f32> {
        let weight = if title.bold {
            DWRITE_FONT_WEIGHT_SEMI_BOLD
        } else {
            DWRITE_FONT_WEIGHT_NORMAL
        };
        self.text(&title.text, title.size, weight, 0)
            .map(|label| label.width.ceil())
    }

    pub fn release_wall(&self) {
        self.wall.borrow_mut().take();
    }

    pub fn release_unused_images(&self) {
        self.graphics.images.borrow_mut().prune();
    }

    pub(crate) fn hardware(&self) -> bool {
        self.graphics.hardware
    }

    pub(crate) fn capture_device(&self) -> Result<IDirect3DDevice> {
        if !self.hardware() {
            return Err(DXGI_ERROR_UNSUPPORTED.into());
        }
        let dxgi = self.graphics.d3d.cast::<IDXGIDevice>()?;
        // SAFETY: This is the live device backing the destination on our UI STA.
        unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }?.cast()
    }

    /// Downsample straight from the frame's texture into the small ghost inset.
    /// Neither the DXGI view nor a bitmap reference escapes the frame lifetime.
    pub(crate) fn paint_preview(
        surface: &CompositionDrawingSurface,
        frame: &IDirect3DSurface,
        bounds: RECT,
    ) -> Result<()> {
        let access: IDirect3DDxgiInterfaceAccess = frame.cast()?;
        // SAFETY: The caller holds the frame open through EndDraw. Both surfaces
        // use the same BGRA device. No CPU-readable staging resource is created.
        let texture: IDXGISurface = unsafe { access.GetInterface() }?;
        let dest = D2D_RECT_F {
            left: bounds.left as f32,
            top: bounds.top as f32,
            right: bounds.right as f32,
            bottom: bounds.bottom as f32,
        };
        Self::draw_surface(surface, 1., |context| {
            // SAFETY: Direct2D validates the surface and copies the destination
            // rectangle during this call. EndDraw reports any deferred error.
            unsafe {
                let bitmap = context.CreateBitmapFromDxgiSurface(&texture, None)?;
                context.DrawBitmap(
                    &bitmap,
                    Some(&dest),
                    1.,
                    D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                    None,
                    None,
                );
            }
            Ok(())
        })
    }

    pub fn paint(
        &self,
        surface: &CompositionDrawingSurface,
        scale: f32,
        draw: impl FnOnce(&Canvas<'_>) -> Result<()>,
    ) -> Result<()> {
        Self::draw_surface(surface, scale, |context| {
            draw(&Canvas {
                context,
                brushes: Default::default(),
                painter: self,
                scale,
            })
        })
    }

    fn draw_surface(
        surface: &CompositionDrawingSurface,
        scale: f32,
        draw: impl FnOnce(ID2D1DeviceContext) -> Result<()>,
    ) -> Result<()> {
        let interop: ICompositionDrawingSurfaceInterop = surface.cast()?;
        let mut offset = POINT::default();
        // SAFETY: This call begins one full-surface update. The returned context
        // is private to this draw and is never used after EndDraw.
        let context: ID2D1DeviceContext = unsafe { interop.BeginDraw(None, &mut offset) }?;
        // SAFETY: The transform accounts for the compositor's atlas origin in physical pixels.
        unsafe {
            context.SetDpi(96. * scale, 96. * scale);
            context.SetTransform(&Matrix3x2::translation(
                offset.x as f32 / scale,
                offset.y as f32 / scale,
            ));
            context.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            context.Clear(None);
        }
        let result = draw(context);
        // SAFETY: Pair every successful BeginDraw, including failed drawing operations.
        let finish = unsafe { interop.EndDraw() };
        result.and(finish)
    }
}

#[cfg(feature = "offscreen-fixtures")]
/// Render a synthetic UI fixture on its own test thread, without a desktop window.
/// Each pixel is premultiplied BGRA, packed top to bottom.
pub fn render_fixture(items: &[Draw], width: u32, height: u32) -> Result<Vec<u8>> {
    use windows::Win32::System::WinRT::{RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize};
    if !(1..=4096).contains(&width) || !(1..=4096).contains(&height) {
        return Err(E_INVALIDARG.into());
    }
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    // SAFETY: This thread owns its apartment and drops the dispatcher and graphics
    // resources before uninitialising it. No desktop window is created.
    unsafe { RoInitialize(RO_INIT_SINGLETHREADED)? };
    let result = crate::window::with_dispatcher(|| {
        let compositor = Compositor::new()?;
        let painter = Painter::new(&compositor)?;
        let dxgi: IDXGIDevice = painter.graphics.d3d.cast()?;
        let size = D2D_SIZE_U { width, height };
        // SAFETY: Both bitmaps share the device. EndDraw precedes the readback
        // and each row is copied while the staging bitmap remains mapped.
        unsafe {
            let device = painter.graphics.factory.CreateDevice(&dxgi)?;
            let context = device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let bitmap =
                |bitmap_options| {
                    context.CreateBitmap(size, None, 0, &D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96., dpiY: 96., bitmapOptions: bitmap_options,
                    ..Default::default()
                })
                };
            let target = bitmap(D2D1_BITMAP_OPTIONS_TARGET)?;
            let staging = bitmap(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW)?;
            context.SetTarget(&target);
            context.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            context.BeginDraw();
            context.Clear(None);
            let draw = Canvas {
                context: context.clone(),
                brushes: Default::default(),
                painter: &painter,
                scale: 1.,
            }
            .draw(items);
            context.EndDraw(None, None)?;
            draw?;
            staging.CopyFromBitmap(None, &target, None)?;
            let map = staging.Map(D2D1_MAP_OPTIONS_READ)?;
            for y in 0..height {
                let row = map.bits.add(y as usize * map.pitch as usize);
                pixels.extend_from_slice(std::slice::from_raw_parts(row, width as usize * 4));
            }
            staging.Unmap()
        }
    });
    // SAFETY: Balances the successful call on this thread.
    unsafe { RoUninitialize() };
    result.map(|()| pixels)
}

type Brushes = [Option<(u32, f32, ID2D1SolidColorBrush)>; 8];

pub struct Canvas<'a> {
    context: ID2D1DeviceContext,
    // Most calendar cells, story labels and bars reuse the same few inks.
    // Keep the brushes only until EndDraw, on their original context.
    brushes: RefCell<Brushes>,
    painter: &'a Painter,
    scale: f32,
}

fn label_origin(x: f32, center_y: f32, height: f32, scale: f32) -> Vector2 {
    let snap = |dip: f32| (dip * scale).round() / scale;
    Vector2::new(snap(x), snap(center_y - height * 0.5))
}

fn chart_point(rect: Rect, (x, y): (f32, f32)) -> Vector2 {
    let inset = (rect.height * 0.5).min(1.);
    Vector2::new(
        rect.x + rect.width * x,
        rect.y + inset + (rect.height - 2. * inset) * (1. - y),
    )
}

fn rounded(x: f32, y: f32, width: f32, height: f32, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: x,
            top: y,
            right: x + width,
            bottom: y + height,
        },
        radiusX: radius,
        radiusY: radius,
    }
}

// W3C luminance weights, with the optional light-theme inversion folded into one pass.
fn monochrome_matrix(invert: bool) -> [f32; 20] {
    let bias = f32::from(invert);
    let sign = 1. - 2. * bias;
    let (r, g, b) = (0.2126 * sign, 0.7152 * sign, 0.0722 * sign);
    [
        r, r, r, 0., g, g, g, 0., b, b, b, 0., 0., 0., 0., 1., bias, bias, bias, 0.,
    ]
}

// The CSS sepia coefficients are transposed for Direct2D's row-vector layout.
fn wallpaper_matrix(gain: f32, sepia: f32) -> [f32; 20] {
    let keep = gain * (1. - sepia);
    let tint = gain * sepia;
    [
        keep + 0.393 * tint,
        0.349 * tint,
        0.272 * tint,
        0.,
        0.769 * tint,
        keep + 0.686 * tint,
        0.534 * tint,
        0.,
        0.189 * tint,
        0.168 * tint,
        keep + 0.131 * tint,
        0.,
        0.,
        0.,
        0.,
        1.,
        0.,
        0.,
        0.,
        0.,
    ]
}

fn color(rgb: u32, a: f32) -> D2D1_COLOR_F {
    let [_, r, g, b] = rgb.to_be_bytes();
    D2D1_COLOR_F {
        r: r as f32 / 255.,
        g: g as f32 / 255.,
        b: b as f32 / 255.,
        a,
    }
}

fn icon_rect(r: Rect, scale: f32) -> Rect {
    let snap = |n: f32| (n * scale).round() / scale;
    Rect::new(snap(r.x), snap(r.y), snap(r.width), snap(r.height))
}

// The jumbo list can contain a small legacy icon at the upper left of
// a transparent 256px square. Check the lower half in bounded strips.
fn full_icon(source: &IWICBitmapSource) -> Result<bool> {
    let mut strip = [0u8; 256 * 4 * 8];
    for y in (128..256).step_by(8) {
        let area = WICRect {
            X: 0,
            Y: y,
            Width: 256,
            Height: 8,
        };
        // SAFETY: Called only for a 256px square in premultiplied BGRA.
        // Each complete row has 256 pixels and the buffer holds eight.
        unsafe { source.CopyPixels(&area, 256 * 4, &mut strip)? };
        if strip.chunks_exact(4).any(|p| p[3] != 0) {
            return Ok(true);
        }
    }
    Ok(false)
}

// Keep the largest available face for each app. The compositor still draws
// at double density on both launchers, including during lens animation.
#[cfg_attr(test, derive(Default))]
pub(crate) struct IconPixels {
    edge: u32,
    size: D2D_SIZE_U,
    data: Vec<u8>,
}

impl IconPixels {
    pub fn fits(&self, edge: u32) -> bool {
        self.edge >= edge
    }
    pub fn bytes(&self) -> usize {
        self.data.len()
    }

    fn upload(&self, context: &ID2D1DeviceContext) -> Result<ID2D1Bitmap1> {
        Pbgra::new(self.size, &self.data)?.upload(context, None)
    }
}

struct Pbgra<'a> {
    size: D2D_SIZE_U,
    pitch: u32,
    pixels: &'a [u8],
}

impl<'a> Pbgra<'a> {
    fn new(size: D2D_SIZE_U, pixels: &'a [u8]) -> Result<Self> {
        let pitch = size.width.checked_mul(4).ok_or(E_INVALIDARG)?;
        if pixels.is_empty()
            || (pitch as usize).checked_mul(size.height as usize) != Some(pixels.len())
        {
            return Err(E_INVALIDARG.into());
        }
        Ok(Self {
            size,
            pitch,
            pixels,
        })
    }

    fn upload(
        &self,
        context: &ID2D1DeviceContext,
        cached: Option<ID2D1Bitmap1>,
    ) -> Result<ID2D1Bitmap1> {
        // SAFETY: The cached bitmap belongs to this stream. Both upload calls
        // synchronously copy exactly the complete rows validated above.
        unsafe {
            if let Some(bitmap) = cached
                && bitmap.GetPixelSize() == self.size
            {
                bitmap.CopyFromMemory(None, self.pixels.as_ptr().cast(), self.pitch)?;
                return Ok(bitmap);
            }
        }
        let properties = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.,
            dpiY: 96.,
            ..Default::default()
        };
        // SAFETY: The validated PBGRA slice remains live throughout the copy.
        unsafe {
            context.CreateBitmap(
                self.size,
                Some(self.pixels.as_ptr().cast()),
                self.pitch,
                &properties,
            )
        }
    }
}

/// Keep one upload bitmap for the lifetime of this compositor layer.
#[derive(Default)]
pub(crate) struct PixelStream {
    bitmap: Option<ID2D1Bitmap1>,
}

impl PixelStream {
    pub(crate) fn paint(
        &mut self,
        surface: &CompositionDrawingSurface,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<()> {
        let frame = Pbgra::new(D2D_SIZE_U { width, height }, pixels)?;
        let target = surface.Size()?;
        if target.Width != width as f32 || target.Height != height as f32 {
            return Err(E_INVALIDARG.into());
        }
        Painter::draw_surface(surface, 1., |context| {
            let bitmap = frame.upload(&context, self.bitmap.take())?;
            // SAFETY: Source and destination have matching dimensions at 96 DPI.
            // The enclosing draw session owns the context through EndDraw.
            unsafe {
                context.DrawBitmap(
                    &bitmap,
                    None,
                    1.,
                    D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                    None,
                    None,
                );
            }
            self.bitmap = Some(bitmap);
            Ok(())
        })
        .inspect_err(|_| self.bitmap = None)
    }
}

pub(crate) struct IconScaler {
    factory: IWICImagingFactory,
    scale: f32,
}

impl IconScaler {
    pub fn new() -> Result<Self> {
        // SAFETY: The caller owns this worker apartment. No HWND is needed
        // for this estimate. A larger real target always triggers a new upload.
        unsafe {
            Ok(Self {
                factory: CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?,
                scale: windows::Win32::UI::HiDpi::GetDpiForSystem() as f32 / 96.,
            })
        }
    }

    pub fn prepare(&self, index: usize, dip: f32, budget: usize) -> Option<IconPixels> {
        let edge = (dip * self.scale * 2.).round().clamp(1., 256.) as u32;
        if (edge * edge * 4) as usize > budget {
            return None;
        }
        let (pixels, size) = catalog_source(&self.factory, index, edge)?;
        let count = (size.width * size.height * 4) as usize;
        if count > budget {
            return None;
        }
        let mut data = vec![0; count];
        // SAFETY: The validated dimensions cover the complete WIC image.
        unsafe { pixels.CopyPixels(std::ptr::null(), size.width * 4, &mut data) }.ok()?;
        Some(IconPixels { edge, size, data })
    }
}

fn icon_source(
    factory: &IWICImagingFactory,
    handle: HICON,
    edge: u32,
) -> Result<(IWICBitmapSource, D2D_SIZE_U)> {
    // SAFETY: Both callers transfer one owned icon copy. WIC copies its pixels
    // synchronously. Release the handle even on a failed conversion.
    unsafe {
        let source = factory.CreateBitmapFromHICON(handle);
        let _ = DestroyIcon(handle);
        scale_icon(factory, &source?, edge)
    }
}

fn scale_icon(
    factory: &IWICImagingFactory,
    source: &IWICBitmap,
    edge: u32,
) -> Result<(IWICBitmapSource, D2D_SIZE_U)> {
    // SAFETY: The source is a WIC-owned copy in this apartment. Both axes
    // are bounded before allocating a converter or a scaler.
    unsafe {
        let (mut w, mut h) = (0, 0);
        source.GetSize(&mut w, &mut h)?;
        if w == 0 || h == 0 || w.max(h) > 512 {
            return Err(E_INVALIDARG.into());
        }
        let mut pixels: IWICBitmapSource = premultiplied(factory, source)?.into();
        if (w, h) == (256, 256) && !full_icon(&pixels)? {
            return Err(E_INVALIDARG.into());
        }
        // Filter once at the actual texture density. The retained bitmap
        // stays the same size throughout compositor-driven magnification.
        if w == h && w > edge {
            let scaler = factory.CreateBitmapScaler()?;
            scaler.Initialize(
                &pixels,
                edge,
                edge,
                WICBitmapInterpolationModeHighQualityCubic,
            )?;
            pixels = scaler.into();
            (w, h) = (edge, edge);
        }
        Ok((
            pixels,
            D2D_SIZE_U {
                width: w,
                height: h,
            },
        ))
    }
}

fn icon_bitmap(
    factory: &IWICImagingFactory,
    context: &ID2D1DeviceContext,
    handle: HICON,
    edge: u32,
) -> Result<(ID2D1Bitmap1, usize)> {
    let (pixels, size) = icon_source(factory, handle, edge)?;
    // SAFETY: The live WIC source is copied by Direct2D on this apartment.
    let bitmap = unsafe { context.CreateBitmapFromWicBitmap(&pixels, None)? };
    Ok((bitmap, (size.width * size.height * 4) as usize))
}

// Startup and on-demand uploads must agree on the source, size and alpha.
fn catalog_source(
    factory: &IWICImagingFactory,
    index: usize,
    edge: u32,
) -> Option<(IWICBitmapSource, D2D_SIZE_U)> {
    if let Some(image) = crate::catalog::package_image(index, edge)
        // SAFETY: WIC copies the owned shell bitmap before it is released.
        && let Ok(source) = unsafe {
            factory.CreateBitmapFromHBITMAP(*image, Default::default(), WICBitmapUsePremultipliedAlpha)
        }
        && let Ok(decoded) = scale_icon(factory, &source, edge)
    {
        return Some(decoded);
    }
    let decode = |handle| icon_source(factory, handle, edge).ok();
    crate::catalog::large_icon(index)
        .and_then(&decode)
        .or_else(|| crate::catalog::icon(index).and_then(decode))
}

fn catalog_bitmap(
    factory: &IWICImagingFactory,
    context: &ID2D1DeviceContext,
    index: usize,
    edge: u32,
) -> Option<(ID2D1Bitmap1, usize)> {
    let (pixels, size) = catalog_source(factory, index, edge)?;
    // SAFETY: The decoded source belongs to this apartment and is copied now.
    let bitmap = unsafe { context.CreateBitmapFromWicBitmap(&pixels, None) }.ok()?;
    Some((bitmap, (size.width * size.height * 4) as usize))
}

impl Canvas<'_> {
    fn brush(&self, rgb: u32, a: f32) -> Result<ID2D1SolidColorBrush> {
        let mut brushes = self.brushes.borrow_mut();
        if let Some((_, _, brush)) = brushes
            .iter()
            .flatten()
            .find(|(ink, alpha, _)| *ink == rgb && *alpha == a)
        {
            return Ok(brush.clone());
        }
        // SAFETY: Direct2D copies the colour into a brush owned by this context.
        let brush = unsafe { self.context.CreateSolidColorBrush(&color(rgb, a), None)? };
        if let Some(slot) = brushes.iter_mut().find(|slot| slot.is_none()) {
            *slot = Some((rgb, a, brush.clone()));
        }
        Ok(brush)
    }

    fn gradient(
        &self,
        axis: D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
        stops: &[D2D1_GRADIENT_STOP],
    ) -> Result<ID2D1LinearGradientBrush> {
        let target: &ID2D1RenderTarget = &self.context;
        // SAFETY: Direct2D copies the stops and axis on this drawing context.
        unsafe {
            let colors = target.CreateGradientStopCollection(
                stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            target.CreateLinearGradientBrush(&axis, None, &colors)
        }
    }

    fn body_gradient(
        &self,
        r: Rect,
        spec: afterglow::Gradient,
    ) -> Result<ID2D1LinearGradientBrush> {
        let axis = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: Vector2::new(spec.start_x, 0.),
            endPoint: Vector2::new(spec.end_x, 1.),
        };
        let stops = spec.stops.map(|(position, rgb, alpha)| D2D1_GRADIENT_STOP {
            position,
            color: color(rgb, alpha),
        });
        let brush = self.gradient(axis, &stops)?;
        // SVG gradients use the object's unit box, including on wide panes.
        let transform = Matrix3x2::scale(r.width, r.height) * Matrix3x2::translation(r.x, r.y);
        // SAFETY: Direct2D copies the transform before returning.
        unsafe { brush.SetTransform(&transform) };
        Ok(brush)
    }

    fn glass_mark(&self, r: Rect, ink: u32) -> Result<()> {
        // Same 28-unit canvas and layer opacities as the menu emblem.
        let scale = r.width / 28.;
        let point = |(x, y)| Vector2::new(r.x + x * scale, r.y + y * scale);
        let layers: &[(&[(f32, f32)], f32)] = &[
            (&[(2., 8.5), (14., 2.), (26., 8.5), (14., 15.)], 1.),
            (
                &[
                    (2., 12.),
                    (14., 18.5),
                    (26., 12.),
                    (26., 15.4),
                    (14., 22.),
                    (2., 15.4),
                ],
                0.76,
            ),
            (
                &[
                    (2., 18.7),
                    (14., 25.1),
                    (26., 18.7),
                    (26., 21.3),
                    (14., 28.),
                    (2., 21.3),
                ],
                0.48,
            ),
        ];
        // SAFETY: Each closed geometry belongs to this renderer and its sink
        // is finished before the synchronous fill.
        unsafe {
            for &(points, alpha) in layers {
                let path = self.painter.graphics.factory.CreatePathGeometry()?;
                let sink = path.Open()?;
                sink.BeginFigure(point(points[0]), D2D1_FIGURE_BEGIN_FILLED);
                for &vertex in &points[1..] {
                    sink.AddLine(point(vertex));
                }
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                sink.Close()?;
                self.context
                    .FillGeometry(&path, &self.brush(ink, alpha)?, None);
            }
        }
        Ok(())
    }

    fn activities_mark(&self, r: Rect, ink: u32) -> Result<()> {
        let scale = r.width / 24.;
        let radius = 7.5 * scale;
        let center = Vector2::new(r.x + r.width * 0.5, r.y + r.height * 0.5);
        let point = |angle: f32| {
            let (sin, cos) = angle.sin_cos();
            Vector2::new(center.X + radius * cos, center.Y + radius * sin)
        };
        let brush = self.brush(ink, 1.)?;
        // SAFETY: All three open arcs share one factory and a single closed sink.
        unsafe {
            let path = self.painter.graphics.factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            for i in 0..3 {
                let start = 23_f32.to_radians() + i as f32 * TAU / 3.;
                sink.BeginFigure(point(start), D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: point(start + 9.7 / 7.5),
                    size: D2D_SIZE_F {
                        width: radius,
                        height: radius,
                    },
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: D2D1_ARC_SIZE_SMALL,
                    ..Default::default()
                });
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
            }
            sink.Close()?;
            self.context.DrawGeometry(&path, &brush, 3.1 * scale, None);
            for (x, y) in [(21., 12.), (7.5, 4.2), (7.5, 19.8)] {
                let dot = D2D1_ELLIPSE {
                    point: Vector2::new(r.x + x * scale, r.y + y * scale),
                    radiusX: 2.35 * scale,
                    radiusY: 2.35 * scale,
                };
                self.context.FillEllipse(&dot, &brush);
            }
        }
        Ok(())
    }

    fn windows_mark(&self, r: Rect) -> Result<()> {
        let stops = [(0., 0x8ae5ff), (0.42, 0x27adff), (1., 0x0675ed)].map(|(position, rgb)| {
            D2D1_GRADIENT_STOP {
                position,
                color: color(rgb, 1.),
            }
        });
        // CSS measures clockwise from up. Project the opposite corners onto
        // the gradient axis through the centre of the whole mark.
        let (sin, cos) = 140_f32.to_radians().sin_cos();
        let half = Vector2::new(sin, -cos) * ((r.width * sin - r.height * cos) * 0.5);
        let center = Vector2::new(r.x + r.width * 0.5, r.y + r.height * 0.5);
        let axis = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: center - half,
            endPoint: center + half,
        };
        let brush = self.gradient(axis, &stops)?;
        // SAFETY: All four draws use this context's brush within the same drawing session.
        unsafe {
            for y in [0., 0.53] {
                for x in [0., 0.53] {
                    let pane = r.at(x * r.width, y * r.height, 0.47 * r.width, 0.47 * r.height);
                    self.context.FillRectangle(&bounds(pane), &brush);
                }
            }
        }
        Ok(())
    }

    fn label(&self, label: &Label, x: f32, center_y: f32, rgb: u32) -> Result<()> {
        let origin = label_origin(x, center_y, label.height, self.scale);
        self.label_at(label, origin, rgb)
    }

    fn label_at(&self, label: &Label, origin: Vector2, rgb: u32) -> Result<()> {
        // SAFETY: The layout and brush are valid for this drawing session.
        unsafe {
            self.context.DrawTextLayout(
                origin,
                &label.layout,
                &self.brush(rgb, 1.)?,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            )
        };
        Ok(())
    }

    fn ring(&self, rect: Rect, fraction: f32, rgb: u32, light: bool) -> Result<()> {
        let x = rect.x + rect.width * 0.5;
        let y = rect.y + rect.height * 0.5;
        let diameter = rect.width.min(rect.height);
        let width = 2.4;
        let r = ((diameter - width) / 2.).max(0.);
        let circle = D2D1_ELLIPSE {
            point: Vector2::new(x, y),
            radiusX: r,
            radiusY: r,
        };
        let accent = self.brush(rgb, 1.)?;
        let line = if light {
            self.brush(0, 33. / 255.)?
        } else {
            self.brush(0xffffff, 40. / 255.)?
        };
        // SAFETY: The geometry and context share a factory. The one open figure
        // is ended and its sink closed before the geometry is drawn.
        unsafe {
            self.context.DrawEllipse(&circle, &line, width, None);
            if fraction >= 1. {
                self.context.DrawEllipse(&circle, &accent, width, None);
            } else if fraction > 0. {
                let (sin, cos) = (fraction * TAU).sin_cos();
                let path = self.painter.graphics.factory.CreatePathGeometry()?;
                let sink = path.Open()?;
                sink.BeginFigure(Vector2::new(x, y - r), D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: Vector2::new(x + r * sin, y - r * cos),
                    size: D2D_SIZE_F {
                        width: r,
                        height: r,
                    },
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: if fraction > 0.5 {
                        D2D1_ARC_SIZE_LARGE
                    } else {
                        D2D1_ARC_SIZE_SMALL
                    },
                    ..Default::default()
                });
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                sink.Close()?;
                self.context.DrawGeometry(&path, &accent, width, None);
            }
        }
        Ok(())
    }

    pub fn draw(&self, items: &[Draw]) -> Result<()> {
        self.draw_glass(items, None)
    }

    pub fn draw_glass(&self, items: &[Draw], style: Option<Afterglow>) -> Result<()> {
        self.draw_layer(items, style, false)
    }

    pub fn draw_layer(
        &self,
        items: &[Draw],
        style: Option<Afterglow>,
        monochrome: bool,
    ) -> Result<()> {
        // Inline widget backings can be inset inside the layer. Use their
        // original fill bounds for both gradients and leave child paint alone.
        let body = match (style, items) {
            (
                Some(kind),
                [
                    Draw {
                        rect,
                        paint: Paint::Fill(radius, ..),
                        ..
                    },
                    Draw {
                        paint: Paint::Rim(..),
                        ..
                    },
                    ..,
                ],
            ) if rect.width > 0. && rect.height > 0. => Some((kind, *rect, *radius)),
            _ => None,
        };
        for (index, item) in items.iter().enumerate() {
            let rect = item.rect;
            let clip = if matches!(
                item.paint,
                Paint::Text { .. } | Paint::BadgeText { .. } | Paint::Field { .. }
            ) {
                Some(item.clip.map_or(rect, |c| c.intersection(rect)))
            } else {
                item.clip
            };
            // SAFETY: The axis-aligned clip is paired even on an error. The
            // drawing session remains valid until the enclosing EndDraw.
            unsafe {
                if let Some(c) = clip {
                    self.context
                        .PushAxisAlignedClip(&bounds(c), D2D1_ANTIALIAS_MODE_ALIASED)
                }
                let result = match body {
                    Some((kind, r, radius)) if index < 2 => {
                        self.afterglow_item(r, radius, kind, &item.paint)
                    }
                    _ => self.item(rect, &item.paint, monochrome),
                };
                if clip.is_some() {
                    self.context.PopAxisAlignedClip()
                }
                result?;
            }
        }
        Ok(())
    }

    fn afterglow_item(&self, r: Rect, radius: f32, kind: Afterglow, paint: &Paint) -> Result<()> {
        let radius = radius.min(r.width.min(r.height) * 0.5);
        // SAFETY: Direct2D consumes each brush and shape within its draw call.
        unsafe {
            match paint {
                Paint::Fill(_, rgb, alpha) if kind == Afterglow::Pane => {
                    let brush = self.body_gradient(r, afterglow::pane(*rgb, *alpha))?;
                    let face = rounded(r.x, r.y, r.width, r.height, radius);
                    self.context.FillRoundedRectangle(&face, &brush);
                }
                Paint::Rim(_, rgb, ..) => {
                    let brush = self.body_gradient(r, afterglow::rim(kind, *rgb))?;
                    let width = afterglow::weight(kind, r.height).min(r.width.min(r.height));
                    let edge = r.inset(width * 0.5);
                    let face = rounded(
                        edge.x,
                        edge.y,
                        edge.width,
                        edge.height,
                        (radius - width * 0.5).max(0.),
                    );
                    self.context
                        .DrawRoundedRectangle(&face, &brush, width, None);
                }
                _ => return self.item(r, paint, false),
            }
        }
        Ok(())
    }

    fn item(&self, r: Rect, paint: &Paint, monochrome: bool) -> Result<()> {
        let shape = |radius: f32| {
            rounded(
                r.x,
                r.y,
                r.width,
                r.height,
                radius.min(r.width.min(r.height) * 0.5),
            )
        };
        let cy = r.y + r.height / 2.;
        // SAFETY: Temporary shapes, colours and brushes are valid through each synchronous call.
        unsafe {
            match paint {
                Paint::WindowsMark => self.windows_mark(r)?,
                Paint::GlassMark(ink) => self.glass_mark(r, *ink)?,
                Paint::ActivitiesMark(ink) => self.activities_mark(r, *ink)?,
                Paint::Fill(radius, rgb, a) => self
                    .context
                    .FillRoundedRectangle(&shape(*radius), &self.brush(*rgb, *a)?),
                Paint::Gradient(radius, rgb, left, right) => {
                    let stops =
                        [(0., *left), (1., *right)].map(|(position, alpha)| D2D1_GRADIENT_STOP {
                            position,
                            color: color(*rgb, alpha),
                        });
                    let axis = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: Vector2::new(r.x, cy),
                        endPoint: Vector2::new(r.x + r.width, cy),
                    };
                    self.context
                        .FillRoundedRectangle(&shape(*radius), &self.gradient(axis, &stops)?);
                }
                Paint::Rim(radius, rgb, a, width) => {
                    let (grey, alpha) = glass_ui::style::rim_edge((a * 255.).round() as u8);
                    let edge = color(u32::from(grey) * 0x010101, f32::from(alpha) / 255.);
                    let normal = color(*rgb, *a);
                    let corner = radius.min(r.width * 0.5).min(r.height * 0.5);
                    let stops = [(0., edge), (corner / r.height, normal), (1., normal)]
                        .map(|(position, color)| D2D1_GRADIENT_STOP { position, color });
                    let (start, end) = if *a > 0.5 {
                        (r.y + r.height, r.y)
                    } else {
                        (r.y, r.y + r.height)
                    };
                    let axis = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: Vector2::new(r.x, start),
                        endPoint: Vector2::new(r.x, end),
                    };
                    let brush = self.gradient(axis, &stops)?;
                    self.context
                        .DrawRoundedRectangle(&shape(*radius), &brush, *width, None);
                }
                Paint::Outline(radius, rgb, a, width) => self.context.DrawRoundedRectangle(
                    &shape(*radius),
                    &self.brush(*rgb, *a)?,
                    *width,
                    None,
                ),
                Paint::Ring(fraction, rgb, light) => self.ring(r, *fraction, *rgb, *light)?,
                Paint::BadgeText { value, size, rgb } => {
                    let label = self
                        .painter
                        .text(value, *size, DWRITE_FONT_WEIGHT_SEMI_BOLD, 0)?;
                    let layout = &label.layout;
                    // DirectWrite measures overhang from the layout box. Exclude
                    // both side bearings and the space reserved for descenders.
                    let ink = layout.GetOverhangMetrics()?;
                    let origin = Vector2::new(
                        r.x + (r.width - layout.GetMaxWidth() + ink.left - ink.right) * 0.5,
                        cy - (layout.GetMaxHeight() - ink.top + ink.bottom) * 0.5,
                    );
                    self.context.DrawTextLayout(
                        origin,
                        layout,
                        &self.brush(*rgb, 1.)?,
                        D2D1_DRAW_TEXT_OPTIONS_NO_SNAP,
                    );
                }
                Paint::Text {
                    value,
                    size,
                    rgb,
                    bold,
                    center,
                    icon,
                } => {
                    if value.is_empty() {
                        return Ok(());
                    }
                    let weight = if *bold {
                        DWRITE_FONT_WEIGHT_SEMI_BOLD
                    } else {
                        DWRITE_FONT_WEIGHT_NORMAL
                    };
                    let label = self.painter.text(value, *size, weight, u8::from(*icon))?;
                    if !icon && label.width > r.width {
                        label.layout.SetMaxWidth(r.width)?;
                    }
                    let x = if *center {
                        r.x + (r.width - label.width).max(0.) / 2.
                    } else {
                        r.x
                    };
                    self.label(&label, x, cy, *rgb)?;
                }
                Paint::Field {
                    value,
                    size,
                    offsets: (anchor, cursor),
                    ink,
                    accent,
                } => {
                    let mut x = r.x;
                    let mut caret = 0.;
                    if !value.is_empty() {
                        let label =
                            self.painter
                                .text(value, *size, DWRITE_FONT_WEIGHT_NORMAL, 0)?;
                        // SAFETY: The offsets are measured in UTF-16 units on this exact
                        // string. DirectWrite borrows sized local outputs for each call.
                        let mut y = 0.;
                        let mut metrics = DWRITE_HIT_TEST_METRICS::default();
                        label.layout.HitTestTextPosition(
                            *cursor,
                            false,
                            &mut caret,
                            &mut y,
                            &mut metrics,
                        )?;
                        x -= (caret + 2. - r.width).max(0.);
                        // Editable text, the caret and its selection share the exact hit-test origin.
                        let origin = Vector2::new(x, cy - label.height * 0.5);
                        if anchor != cursor {
                            // Bidirectional text may split selection into many disjoint spans.
                            let mut spans = vec![
                                DWRITE_HIT_TEST_METRICS::default();
                                anchor.abs_diff(*cursor) as usize + 1
                            ];
                            let mut count = 0;
                            label.layout.HitTestTextRange(
                                *anchor.min(cursor),
                                anchor.abs_diff(*cursor),
                                origin.X,
                                origin.Y,
                                Some(&mut spans),
                                &mut count,
                            )?;
                            let selection = self.brush(*accent, 0.38)?;
                            for span in spans.iter().take(count as usize) {
                                let rect = Rect::new(span.left, span.top, span.width, span.height);
                                self.context.FillRectangle(&bounds(rect), &selection);
                            }
                        }
                        self.label_at(&label, origin, *ink)?;
                    }
                    self.context.DrawLine(
                        Vector2::new(x + caret + 0.5, cy - size * 0.62),
                        Vector2::new(x + caret + 0.5, cy + size * 0.62),
                        &self.brush(*ink, 1.)?,
                        1.,
                        None,
                    );
                }
                Paint::Line(dx, dy, width, rgb) => {
                    self.context.DrawLine(
                        Vector2::new(r.x, r.y),
                        Vector2::new(r.x + dx, r.y + dy),
                        &self.brush(*rgb, 1.)?,
                        *width,
                        None,
                    );
                }
                Paint::Graph(points, rgb, true) => {
                    // The same path supplies the chart fill and upper stroke.
                    // Close along the baseline without outlining those edges.
                    let path = self.painter.graphics.factory.CreatePathGeometry()?;
                    let sink = path.Open()?;
                    let baseline = r.y + r.height;
                    for run in points.split(Option::is_none).filter(|run| run.len() > 1) {
                        let mut vertices = run.iter().flatten().map(|&p| chart_point(r, p));
                        let Some(first) = vertices.next() else {
                            continue;
                        };
                        let origin = Vector2::new(first.X, baseline);
                        sink.BeginFigure(origin, D2D1_FIGURE_BEGIN_FILLED);
                        sink.SetSegmentFlags(D2D1_PATH_SEGMENT_FORCE_UNSTROKED);
                        sink.AddLine(first);
                        sink.SetSegmentFlags(D2D1_PATH_SEGMENT_FORCE_ROUND_LINE_JOIN);
                        let mut last = first;
                        for point in vertices {
                            sink.AddLine(point);
                            last = point;
                        }
                        sink.SetSegmentFlags(D2D1_PATH_SEGMENT_FORCE_UNSTROKED);
                        sink.AddLine(Vector2::new(last.X, baseline));
                        sink.AddLine(origin);
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    }
                    sink.Close()?;
                    self.context
                        .FillGeometry(&path, &self.brush(*rgb, 0.12)?, None);
                    self.context
                        .DrawGeometry(&path, &self.brush(*rgb, 1.)?, 1.6, None);
                }
                Paint::Graph(points, rgb, false) => {
                    let brush = self.brush(*rgb, 1.)?;
                    let mut previous = None;
                    for &point in points {
                        let Some((x, y)) = point else {
                            previous = None;
                            continue;
                        };
                        let end = Vector2::new(r.x + r.width * x, r.y + r.height * (1. - y));
                        if let Some(start) = previous {
                            self.context.DrawLine(start, end, &brush, 1.6, None);
                        } else {
                            let start = Vector2::new(end.X - 1., end.Y);
                            self.context.DrawLine(start, end, &brush, 2., None);
                        }
                        previous = Some(end);
                    }
                }
                Paint::Clock(value, size, rgb, style) => {
                    let font = match style {
                        1 => 2,
                        2 => 3,
                        _ => 0,
                    };
                    let label = self
                        .painter
                        .text(value, *size, DWRITE_FONT_WEIGHT_NORMAL, font)?;
                    self.label(&label, r.x + (r.width - label.width) / 2., cy, *rgb)?;
                }
                Paint::AppIcon(source, _, invert, ink) => {
                    let r = icon_rect(r, self.scale);
                    let edge = (r.width.max(r.height) * self.scale).round().clamp(1., 256.) as u32;
                    // Keep the catalogue and each live class icon under separate cache keys.
                    if let Some(bitmap) = source.resolve(|id| self.icon(id, edge)) {
                        if monochrome {
                            self.filtered_bitmap(r, &bitmap, monochrome_matrix(*invert))?;
                        } else if *invert {
                            self.filtered_bitmap(
                                r,
                                &bitmap,
                                [
                                    -1., 0., 0., 0., 0., -1., 0., 0., 0., 0., -1., 0., 0., 0., 0.,
                                    1., 1., 1., 1., 0.,
                                ],
                            )?;
                        } else {
                            self.bitmap(r, &bitmap)
                        }
                    } else {
                        let label = self.painter.text(
                            "\u{e8a9}",
                            r.height.min(r.width),
                            DWRITE_FONT_WEIGHT_NORMAL,
                            1,
                        )?;
                        self.label(&label, r.x + (r.width - label.width) / 2., cy, *ink)?;
                    }
                }
                Paint::Wallpaper(bytes, gain, sepia, changing) => {
                    if let Ok(bitmap) = self.wallpaper(bytes, r, *changing) {
                        if *gain == 1. && *sepia == 0. {
                            self.bitmap(r, &bitmap);
                        } else {
                            let matrix = wallpaper_matrix(*gain, *sepia);
                            self.filtered_bitmap(r, &bitmap, matrix)?;
                        }
                    }
                }
                Paint::CustomIcon(_, bytes) | Paint::Image(bytes) => {
                    if let Ok(bitmap) = self.decode(bytes, r, 0.5) {
                        if monochrome {
                            self.filtered_bitmap(r, &bitmap, monochrome_matrix(false))?;
                        } else {
                            self.bitmap(r, &bitmap)
                        }
                    }
                }
                Paint::Photo {
                    pixels,
                    radius,
                    zoom,
                    focal_y,
                } => {
                    // Keep the decode target constant during hover. Only the brush
                    // transform changes inside the same rounded crop.
                    if let Ok(bitmap) = self.decode(pixels, r, *focal_y) {
                        let size = bitmap.GetSize();
                        let brush = self.context.CreateBitmapBrush(&bitmap, None, None)?;
                        brush.SetInterpolationMode1(D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC);
                        let width = r.width * zoom;
                        let height = r.height * zoom;
                        let transform = Matrix3x2::scale(width / size.width, height / size.height)
                            * Matrix3x2::translation(
                                r.x + (r.width - width) * 0.5,
                                r.y + (r.height - height) * 0.5,
                            );
                        brush.SetTransform(&transform);
                        self.context.FillRoundedRectangle(&shape(*radius), &brush);
                    }
                }
            }
        }
        Ok(())
    }

    fn filtered_bitmap(&self, r: Rect, bitmap: &ID2D1Bitmap1, matrix: [f32; 20]) -> Result<()> {
        // SAFETY: Input and output share this Direct2D device. The matrix is exactly
        // 20 floats, and no fallible calls occur between changing and restoring the transform.
        unsafe {
            let effect = self.context.CreateEffect(&CLSID_D2D1ColorMatrix)?;
            effect.SetInput(0, bitmap, true);
            effect.SetValue(
                D2D1_COLORMATRIX_PROP_COLOR_MATRIX.0 as u32,
                D2D1_PROPERTY_TYPE_MATRIX_5X4,
                matrix.map(f32::to_ne_bytes).as_flattened(),
            )?;
            let output = effect.GetOutput()?;
            let size = bitmap.GetSize();
            let mut saved = Matrix3x2::default();
            self.context.GetTransform(&mut saved);
            self.context.SetTransform(
                &(Matrix3x2::scale(r.width / size.width, r.height / size.height)
                    * Matrix3x2::translation(r.x, r.y)
                    * saved),
            );
            self.context.DrawImage(
                &output,
                None,
                None,
                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                D2D1_COMPOSITE_MODE_SOURCE_OVER,
            );
            self.context.SetTransform(&saved);
        }
        Ok(())
    }

    fn bitmap(&self, r: Rect, b: &ID2D1Bitmap1) {
        // SAFETY: This bitmap belongs to the same device as the drawing context.
        unsafe {
            self.context.DrawBitmap(
                b,
                Some(&bounds(r)),
                1.,
                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                None,
                None,
            )
        }
    }

    fn icon(&self, id: isize, edge: u32) -> Option<ID2D1Bitmap1> {
        let mut cache = self.painter.graphics.icons.borrow_mut();
        // SAFETY: Negative IDs address shortcut icons owned by us. For live windows
        // copy the shared class icon before passing it to WIC. Release just our copy.
        unsafe {
            let shared = if id > 0 {
                let hwnd = windows::Win32::Foundation::HWND(id as *mut _);
                [GCLP_HICON, GCLP_HICONSM]
                    .into_iter()
                    .map(|index| GetClassLongPtrW(hwnd, index))
                    .find(|&icon| icon != 0)?
            } else {
                0
            };
            // A recycled window handle must not inherit an unrelated icon.
            let key = (id, shared);
            if let Some(bitmap) = cache.get(key, edge) {
                return Some(bitmap.clone());
            }
            let mut available = edge;
            let (bitmap, bytes) = if id < 0 {
                let index = id.unsigned_abs() - 1;
                if let Some(icon) = crate::catalog::take_prepared(index, edge)
                    && let Ok(bitmap) = icon.upload(&self.context)
                {
                    available = icon.edge;
                    (bitmap, icon.bytes())
                } else {
                    catalog_bitmap(&self.painter.imaging, &self.context, index, edge)?
                }
            } else if id > 0 {
                let handle = CopyIcon(HICON(shared as *mut _)).ok()?;
                icon_bitmap(&self.painter.imaging, &self.context, handle, edge).ok()?
            } else {
                return None;
            };
            cache.insert(key, available, bytes, bitmap.clone());
            Some(bitmap)
        }
    }

    fn wallpaper(&self, bytes: &Arc<[u8]>, r: Rect, changing: bool) -> Result<ID2D1Bitmap1> {
        let target = target_pixels(r, self.scale).ok_or(E_INVALIDARG)?;
        let source = Arc::downgrade(bytes);
        let cached = self.painter.wall.borrow_mut().take();
        let bitmap = if let Some(image) =
            cached.filter(|image| image.target == target && Weak::ptr_eq(&image.source, &source))
        {
            image.bitmap
        } else {
            self.decode(bytes, r, 0.5)?
        };
        if changing {
            // cover() bounds this single device image to the source pixel limit.
            self.painter.wall.replace(Some(WallFrame {
                source,
                target,
                bitmap: bitmap.clone(),
            }));
        }
        Ok(bitmap)
    }

    fn decode(&self, bytes: &Arc<[u8]>, r: Rect, focal_y: f32) -> Result<ID2D1Bitmap1> {
        if bytes.is_empty() || bytes.len() > 4 * 1024 * 1024 {
            return Err(E_INVALIDARG.into());
        }
        let target = target_pixels(r, self.scale).ok_or(E_INVALIDARG)?;
        let source = Arc::downgrade(bytes);
        if let Some(bitmap) = self
            .painter
            .graphics
            .images
            .borrow_mut()
            .get(&source, target, focal_y)
        {
            return Ok(bitmap.clone());
        }
        let factory = &self.painter.imaging;
        let (bitmap, size) = read_pixels(factory, bytes, target, focal_y, |conv, w, h| {
            // SAFETY: Direct2D copies the pixels while the WIC source is live.
            let bitmap = unsafe { self.context.CreateBitmapFromWicBitmap(conv, None)? };
            Ok((bitmap, w as usize * h as usize * 4))
        })?;
        self.painter.graphics.images.borrow_mut().insert(Image {
            source,
            target,
            focal_y,
            bytes: size,
            bitmap: bitmap.clone(),
        });
        Ok(bitmap)
    }
}

fn bounds(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.x + r.width,
        bottom: r.y + r.height,
    }
}

struct Label {
    layout: IDWriteTextLayout,
    width: f32,
    height: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pbgra_requires_exact_complete_rows() {
        let size = D2D_SIZE_U {
            width: 3,
            height: 2,
        };
        assert_eq!(Pbgra::new(size, &[0; 24]).unwrap().pitch, 12);
        assert!(Pbgra::new(size, &[0; 23]).is_err());
        assert!(Pbgra::new(size, &[0; 25]).is_err());
        assert!(Pbgra::new(D2D_SIZE_U::default(), &[]).is_err());
        let overflow = D2D_SIZE_U {
            width: u32::MAX / 4 + 2,
            height: 1,
        };
        assert!(Pbgra::new(overflow, &[0; 4]).is_err());
    }

    #[test]
    fn monochrome_preserves_alpha_and_inverts_luminance_only_when_requested() {
        for invert in [false, true] {
            let m = monochrome_matrix(invert);
            for row in m.chunks_exact(4) {
                assert_eq!(row[0], row[1]);
                assert_eq!(row[1], row[2]);
            }
            assert_eq!([m[3], m[7], m[11], m[15], m[19]], [0., 0., 0., 1., 0.]);
            let white = m[0] + m[4] + m[8] + m[16];
            assert!((white - f32::from(!invert)).abs() < 0.0001);
        }
    }

    #[test]
    #[ignore = "reads registered Windows Calculator artwork through AppsFolder without activation"]
    fn installed_calculator_decodes_in_the_launcher_and_thumbnail_pipeline() {
        use windows::Win32::System::WinRT::{RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize};
        let id = "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App";
        crate::catalog::discover(&serde_json::Value::Null);
        let (_, icon) = crate::catalog::window_app("", Some(id)).expect("registered Calculator");
        let index = icon.unsigned_abs() - 1;
        // SAFETY: This test owns the apartment and drops WIC objects before uninitialising.
        unsafe {
            RoInitialize(RO_INIT_SINGLETHREADED).unwrap();
            let scaler = IconScaler::new().unwrap();
            for edge in [17, 26, 52, 104] {
                // Compare to the exact AppsFolder item, independently of the
                // catalogue's fallback chain. A generic opaque tile must fail.
                let registered =
                    crate::catalog::package_image(index, edge).expect("Calculator artwork");
                let bitmap = scaler
                    .factory
                    .CreateBitmapFromHBITMAP(
                        *registered,
                        Default::default(),
                        WICBitmapUsePremultipliedAlpha,
                    )
                    .unwrap();
                let (expected, dims) = scale_icon(&scaler.factory, &bitmap, edge).unwrap();
                let (source, size) = catalog_source(&scaler.factory, index, edge).unwrap();
                assert_eq!((size.width, size.height), (dims.width, dims.height));
                assert!(size.width <= edge && size.height <= edge);
                let mut bytes = vec![0; (size.width * size.height * 4) as usize];
                source
                    .CopyPixels(std::ptr::null(), size.width * 4, &mut bytes)
                    .unwrap();
                assert!(bytes.chunks_exact(4).any(|p| p[3] > 128));
                let mut reference = vec![0; bytes.len()];
                expected
                    .CopyPixels(std::ptr::null(), dims.width * 4, &mut reference)
                    .unwrap();
                assert!(
                    bytes == reference,
                    "registered Calculator pixels differ at {edge}px"
                );
                if edge == 52 && std::env::var_os("GLASS_TEST_SHOW_CALCULATOR").is_some() {
                    use base64::{Engine, engine::general_purpose::STANDARD};
                    println!(
                        "CALCULATOR_BGRA {} {} {}",
                        size.width,
                        size.height,
                        STANDARD.encode(bytes)
                    );
                }
            }
            drop(scaler);
            RoUninitialize();
        }
    }

    #[test]
    #[ignore = "compare native local icon sources"]
    fn compare_art() {
        use windows::Win32::System::WinRT::{RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize};
        let (apps, _) = crate::catalog::discover(&serde_json::Value::Null);
        // SAFETY: Test-owned WIC apartment and returned copies only.
        unsafe {
            RoInitialize(RO_INIT_SINGLETHREADED).unwrap();
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
            let decode = |h: HICON| -> Option<(u32, bool, Vec<u8>)> {
                let source = factory.CreateBitmapFromHICON(h);
                DestroyIcon(h).unwrap();
                let source = source.ok()?;
                let mut w = 0;
                let mut height = 0;
                source.GetSize(&mut w, &mut height).ok()?;
                let bitmap = premultiplied(&factory, &source).ok()?;
                let mut pixels = vec![0; (w * height * 4) as usize];
                bitmap
                    .CopyPixels(std::ptr::null(), w * 4, &mut pixels)
                    .ok()?;
                Some((w, w != 256 || full_icon(&bitmap).unwrap(), pixels))
            };
            let usable = |source: Option<HICON>, index| {
                source
                    .and_then(decode)
                    .filter(|(_, full, _)| *full)
                    .or_else(|| crate::catalog::icon(index).and_then(decode))
            };
            let mut compared = 0;
            for index in 0..apps.len() {
                let new = usable(crate::catalog::large_icon(index), index);
                let Some((width, _, old)) = usable(crate::catalog::jumbo_icon(index), index) else {
                    continue;
                };
                let (size, _, pixels) = new.expect("lost application icon");
                assert_eq!(size, width, "size at {index}");
                assert_eq!(old.len(), pixels.len());
                assert!(
                    pixels
                        .iter()
                        .skip(3)
                        .step_by(4)
                        .eq(old.iter().skip(3).step_by(4)),
                    "alpha at {index}"
                );
                let difference: usize = pixels
                    .iter()
                    .zip(&old)
                    .map(|(a, b)| a.abs_diff(*b) as usize)
                    .sum();
                // The Windows image list can colour-convert its cached copy.
                assert!(difference <= 2 * pixels.len(), "colour drift at {index}");
                compared += 1;
            }
            assert!(compared > 0);
            println!("{compared} icon sizes and alpha masks match");
            drop(factory);
            RoUninitialize();
        }
    }

    #[test]
    #[ignore = "uses local Windows taskbar icons and an offscreen Direct2D device"]
    fn trial_icons_upload_to_direct2d() {
        use windows::Win32::System::WinRT::{RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize};
        let path = std::path::PathBuf::from(std::env::var_os("GLASS_TEST_PINS").unwrap());
        let pins: serde_json::Value =
            serde_json::from_reader(crate::files::edition(&path).unwrap().0).unwrap();
        let names: Vec<String> = serde_json::from_value(pins["bar"].clone()).unwrap();
        let ready = std::thread::spawn(move || {
            let pins = names.into_iter().map(|n| (n, 26.)).collect::<Vec<_>>();
            crate::catalog::Discovery::load(&serde_json::Value::Null, &pins)
        })
        .join()
        .unwrap();
        let (catalog, _) = ready.publish();
        // SAFETY: The test owns its COM apartment and creates no windows. All
        // COM interfaces leave scope before uninitialisation.
        unsafe { RoInitialize(RO_INIT_SINGLETHREADED) }.unwrap();
        let mut failed = Vec::new();
        // SAFETY: The factory and offscreen device stay on the test thread.
        unsafe {
            let imaging =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
            let factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).unwrap();
            let dxgi: IDXGIDevice = create_device(D3D_DRIVER_TYPE_WARP).unwrap().cast().unwrap();
            let device = factory.CreateDevice(&dxgi).unwrap();
            let context = device
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)
                .unwrap();
            let mut prepared = 0;
            for name in pins["bar"]
                .as_array()
                .unwrap()
                .iter()
                .chain(pins["start"].as_array().into_iter().flatten())
            {
                let index = catalog
                    .iter()
                    .position(|n| n.eq_ignore_ascii_case(name.as_str().unwrap()))
                    .unwrap();
                let handle = crate::catalog::icon(index).unwrap();
                if let Some(icon) = crate::catalog::take_prepared(index, 52) {
                    let bitmap = icon.upload(&context).unwrap();
                    let size = bitmap.GetPixelSize();
                    assert_eq!(icon.bytes(), (size.width * size.height * 4) as usize);
                    assert!(icon.fits(48) && !icon.fits(257));
                    prepared += 1;
                }
                if let Err(err) = icon_bitmap(&imaging, &context, handle, 52) {
                    failed.push((name, err.code()));
                }
                for edge in [26, 52, 104] {
                    let (bitmap, bytes) = catalog_bitmap(&imaging, &context, index, edge)
                        .expect("a usable icon after checking padded jumbo art");
                    let size = bitmap.GetPixelSize();
                    assert_eq!(bytes, (size.width * size.height * 4) as usize);
                    assert!(size.width <= edge && size.height <= edge);
                    println!(
                        "icon {name} requested={edge} texture={}x{}",
                        size.width, size.height
                    );
                }
            }
            assert!(prepared > 0, "worker icons were never uploaded");
        }
        // SAFETY: Balance the successful initialisation on this thread.
        unsafe { RoUninitialize() };
        assert!(failed.is_empty(), "failed uploads: {failed:?}");
    }

    #[test]
    fn icon_pressure_evicts_only_cold_textures_and_counts_upgrades_once() {
        let mut cache = Icons::new();
        for i in 0..Icons::<usize>::LIMIT {
            cache.insert((i as isize, 0), 32, 4096, i);
        }
        assert_eq!(cache.get((0, 0), 32), Some(&0));
        cache.insert((-1, 0), 32, 4096, 301);
        assert_eq!(cache.get((1, 0), 32), None);
        assert_eq!(cache.get((0, 0), 16), Some(&0));
        assert_eq!(cache.get((0, 0), 64), None);
        assert_eq!(cache.get((0, 1), 32), None);
        cache.insert((0, 0), 64, 16384, 302);
        assert_eq!(cache.bytes, (Icons::<usize>::LIMIT - 1) * 4096 + 16384);
        let budget = Icons::<usize>::BUDGET;
        cache.insert((-2, 0), 64, budget - 16384, 303);
        assert_eq!(cache.bytes, budget);
        assert_eq!(cache.bitmaps.len(), 2);
        cache.insert((0, 0), 128, budget + 1, 304);
        assert_eq!(cache.get((0, 0), 64), Some(&302));
        assert_eq!(cache.get((-2, 0), 64), Some(&303));
    }

    #[test]
    fn icon_placements_match_the_physical_texture_grid() {
        let rect = Rect::new(3.25, 7.5, 26., 26.);
        for dpi in [1., 1.25, 1.5, 2.] {
            let snapped = icon_rect(rect, dpi);
            assert_eq!(snapped.width, snapped.height);
            for n in [snapped.x, snapped.y, snapped.width] {
                assert!((n * dpi - (n * dpi).round()).abs() < 0.001);
            }
        }
    }

    #[test]
    fn static_labels_align_to_physical_pixels_at_fractional_dpi() {
        let at = label_origin(7.5, 40.625 / 2., 15.5, 1.25);
        assert_eq!(at, Vector2::new(9. / 1.25, 16. / 1.25));
        assert_eq!(label_origin(2., 12., 16., 1.), Vector2::new(2., 4.));
    }

    #[test]
    fn wallpaper_filter_preserves_alpha_and_the_default_white_point() {
        let neutral = wallpaper_matrix(1., 0.);
        assert_eq!(
            neutral,
            [
                1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0.
            ]
        );
        let night = wallpaper_matrix(0.8, 0.42);
        assert!(night[0] + night[4] + night[8] > night[2] + night[6] + night[10]);
        assert_eq!(&night[12..], &neutral[12..]);
    }

    #[test]
    fn chart_keeps_the_reference_one_pixel_vertical_insets() {
        let r = Rect::new(8., 20., 52., 18.);
        assert_eq!(chart_point(r, (0., 0.)), Vector2::new(8., 37.));
        assert_eq!(chart_point(r, (0.5, 0.5)), Vector2::new(34., 29.));
        assert_eq!(chart_point(r, (1., 1.)), Vector2::new(60., 21.));
    }

    #[test]
    fn device_pixels_round_up_without_the_old_thumbnail_cap() {
        let rect = Rect::new(10., 40., 1280., 720.);
        let target = target_pixels(rect, 1.5).unwrap();
        assert_eq!(target, (1920, 1080));
        let plan = cover(3840, 2160, target).unwrap();
        assert_eq!((plan.width, plan.height), target);
        assert_eq!(
            target_pixels(Rect::new(0., 0., 47., 47.), 1.25),
            Some((59, 59))
        );
        assert!(target_pixels(rect, f32::NAN).is_none());
        assert!(target_pixels(rect, 0.).is_none());
    }

    #[test]
    fn only_the_default_build_falls_back_after_a_driver_failure() {
        let attempts = |warp, hardware| {
            let mut log = Vec::new();
            let result = select_driver(warp, hardware, |driver| {
                log.push(driver);
                Err::<(), _>(E_FAIL.into())
            });
            assert!(result.is_err());
            log
        };
        assert_eq!(
            attempts(false, false),
            [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP]
        );
        assert_eq!(attempts(false, true), [D3D_DRIVER_TYPE_HARDWARE]);
        assert_eq!(attempts(true, false), [D3D_DRIVER_TYPE_WARP]);
        assert_eq!(attempts(true, true), [D3D_DRIVER_TYPE_WARP]);
        assert_eq!(
            select_driver(false, false, Ok).unwrap(),
            D3D_DRIVER_TYPE_HARDWARE
        );
    }

    #[test]
    fn text_baseline_distributes_extra_line_height_equally() {
        let metrics = DWRITE_FONT_METRICS {
            designUnitsPerEm: 1000,
            ascent: 900,
            descent: 220,
            ..Default::default()
        };
        let line = baseline(&metrics);
        assert!((line - 0.9 - (LINE_HEIGHT - line - 0.22)).abs() < 0.0001);
        assert_eq!(baseline(&DWRITE_FONT_METRICS::default()), 1.04);
    }

    #[test]
    fn centred_cover_trims_either_axis_and_never_upsamples() {
        let wide = cover(800, 400, (120, 120)).unwrap();
        assert_eq!(
            wide.crop,
            WICRect {
                X: 200,
                Y: 0,
                Width: 400,
                Height: 400
            }
        );
        let tall = cover(300, 501, (800, 400)).unwrap();
        assert_eq!(
            tall.crop,
            WICRect {
                X: 0,
                Y: 175,
                Width: 300,
                Height: 150
            }
        );
        assert_eq!((tall.width, tall.height), (300, 150));
        assert!(cover(0, 20, (1, 1)).is_none());
        assert!(cover(8193, 1, (1, 1)).is_none());
        assert!(cover(4096, 4097, (1, 1)).is_none());
        assert!(cover(8192, 2048, (1, 1)).is_some());
    }

    #[test]
    fn cache_matches_only_live_allocations_at_the_same_target_size() {
        let bytes: Arc<[u8]> = Arc::from([7]);
        let other: Arc<[u8]> = Arc::from([7]);
        let source = Arc::downgrade(&bytes);
        let mut cache = ImageCache(Vec::new());
        cache.insert(Image {
            source: source.clone(),
            target: (2, 2),
            focal_y: 0.5,
            bytes: 16,
            bitmap: 1,
        });
        assert_eq!(cache.get(&Arc::downgrade(&bytes), (2, 2), 0.5), Some(&1));
        assert_eq!(cache.get(&Arc::downgrade(&other), (2, 2), 0.5), None);
        assert_eq!(cache.get(&source, (3, 3), 0.5), None);
        assert_eq!(cache.get(&source, (2, 2), 0.1), None);
        drop(bytes);
        cache.prune();
        assert!(cache.0.is_empty());
    }

    #[test]
    fn cache_respects_both_limits_and_promotes_hits() {
        let bytes: Arc<[u8]> = Arc::from([1]);
        let source = Arc::downgrade(&bytes);
        let mut cache = ImageCache(Vec::new());
        let image = |id, bytes| Image {
            source: source.clone(),
            target: (id, 1),
            focal_y: 0.5,
            bytes,
            bitmap: id,
        };
        for id in 1..=MAX_IMAGES as u32 {
            cache.insert(image(id, 64));
        }
        assert_eq!(cache.get(&source, (1, 1), 0.5), Some(&1));
        cache.insert(image(MAX_IMAGES as u32 + 1, 64));
        assert_eq!(cache.0.len(), MAX_IMAGES);
        assert_eq!(cache.get(&source, (2, 1), 0.5), None);
        assert_eq!(cache.get(&source, (1, 1), 0.5), Some(&1));
        cache.insert(image(18, MAX_IMAGE_BYTES));
        cache.insert(image(19, MAX_IMAGE_BYTES + 1));
        assert_eq!(cache.0.len(), 1);
        assert_eq!(cache.get(&source, (18, 1), 0.5), Some(&18));
    }
}
