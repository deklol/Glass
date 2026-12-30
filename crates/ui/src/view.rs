//! A layer keeps its pixels until its drawing commands change. All public
//! coordinates are logical pixels in the client area, including hit regions.
pub use crate::interaction::Rect;
use crate::{
    motion::{Hop, Wave},
    style,
    transitions::{Curve, Transitions},
};

/// Widget layers include space for the shadow and corner controls. The native
/// region and compositor use the same layout and rotation limits.
pub const WIDGET_PADDING: f32 = 48.;
pub const WIDGET_TILT: f32 = 0.5;

impl Rect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn inset(self, by: f32) -> Self {
        Self::new(
            self.x + by,
            self.y + by,
            self.width - 2. * by,
            self.height - 2. * by,
        )
    }

    pub fn at(self, x: f32, y: f32, w: f32, h: f32) -> Self {
        Self::new(self.x + x, self.y + y, w, h)
    }

    fn scaled(self, origin: (f32, f32), factor: f32) -> Self {
        Self::new(
            origin.0 + (self.x - origin.0) * factor,
            origin.1 + (self.y - origin.1) * factor,
            self.width * factor,
            self.height * factor,
        )
    }

    pub fn intersection(self, other: Self) -> Self {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        Self::new(
            x,
            y,
            (self.x + self.width).min(other.x + other.width) - x,
            (self.y + self.height).min(other.y + other.height) - y,
        )
    }
}

/// An artwork lookup never supplies the target of a launcher or window command.
/// Catalogue keys are negative. A live class icon is the last usable source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IconSource {
    primary: isize,
    fallback: Option<std::num::NonZeroIsize>,
}

impl From<isize> for IconSource {
    fn from(primary: isize) -> Self {
        Self {
            primary,
            fallback: None,
        }
    }
}

impl IconSource {
    pub fn for_window(primary: isize, window: isize) -> Self {
        Self {
            primary,
            fallback: std::num::NonZeroIsize::new(window).filter(|_| primary < 0 && window > 0),
        }
    }

    pub fn primary(self) -> isize {
        self.primary
    }

    pub fn resolve<T>(self, mut read: impl FnMut(isize) -> Option<T>) -> Option<T> {
        read(self.primary).or_else(|| read(self.fallback?.get()))
    }
}

#[derive(Clone, PartialEq)]
pub enum Paint {
    Fill(f32, u32, f32),
    Gradient(f32, u32, f32, f32),
    Outline(f32, u32, f32, f32),
    Rim(f32, u32, f32, f32),
    Text {
        value: String,
        size: f32,
        rgb: u32,
        bold: bool,
        center: bool,
        icon: bool,
    },
    BadgeText {
        value: String,
        size: f32,
        rgb: u32,
    },
    Ring(f32, u32, bool),
    Field {
        value: String,
        size: f32,
        offsets: (u32, u32),
        ink: u32,
        accent: u32,
    },
    Graph(Vec<Option<(f32, f32)>>, u32, bool),
    Line(f32, f32, f32, u32),
    Clock(String, f32, u32, u8),
    AppIcon(IconSource, String, bool, u32),
    WindowsMark,
    GlassMark(u32),
    ActivitiesMark(u32),
    CustomIcon(String, std::sync::Arc<[u8]>),
    Image(std::sync::Arc<[u8]>),
    Wallpaper(std::sync::Arc<[u8]>, f32, f32, bool),
    Photo {
        pixels: std::sync::Arc<[u8]>,
        radius: f32,
        zoom: f32,
        focal_y: f32,
    },
}

impl Paint {
    fn scale(&mut self, factor: f32) {
        match self {
            Self::Fill(radius, ..) | Self::Gradient(radius, ..) | Self::Photo { radius, .. } => {
                *radius *= factor
            }
            Self::Outline(radius, _, _, width) | Self::Rim(radius, _, _, width) => {
                *radius *= factor;
                *width *= factor;
            }
            Self::Text { size, .. }
            | Self::BadgeText { size, .. }
            | Self::Field { size, .. }
            | Self::Clock(_, size, ..) => *size *= factor,
            Self::Line(dx, dy, width, _) => {
                *dx *= factor;
                *dy *= factor;
                *width *= factor;
            }
            Self::AppIcon(..)
            | Self::WindowsMark
            | Self::GlassMark(_)
            | Self::ActivitiesMark(_)
            | Self::CustomIcon(..)
            | Self::Image(_)
            | Self::Wallpaper(..)
            | Self::Graph(..)
            | Self::Ring(..) => {}
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct Draw {
    pub rect: Rect,
    pub paint: Paint,
    pub clip: Option<Rect>,
}

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Effect {
    #[default]
    Fixed,
    Selection,
    Shade,
    Companion {
        pivot: f32,
    },
    Ghost {
        tilt: f32,
    },
    Pill {
        hover: bool,
        pressed: bool,
        top: bool,
    },
    Attached {
        anchor: Rect,
    },
    Popup {
        quick: bool,
        pivot: f32,
    },
    Preview {
        pivot_x: f32,
        pivot_y: f32,
        card_span: [f32; 2],
        focus: Option<Rect>,
    },
    Pulse {
        index: u8,
    },
    Flight {
        to: Rect,
    },
    SampleWindow {
        from: (f32, f32),
    },
    Highlight {
        active: bool,
    },
    Launcher {
        button_height: f32,
        hop: Option<(u64, Hop)>,
        open: bool,
        zoom: f32,
        pressed: bool,
    },
    Jiggle {
        reverse: bool,
    },
}

#[derive(Clone, PartialEq)]
pub struct Title {
    pub bounds: Rect,
    pub crop: Rect,
    pub text: String,
    pub size: f32,
    pub rgb: u32,
    pub bold: bool,
    pub speed: f32,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Backdrop {
    pub bounds: Rect,
    pub radius: f32,
    pub deviation: f32,
    pub saturation: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Afterglow {
    Pill,
    Pane,
}

#[derive(Clone, PartialEq)]
pub struct Layer {
    pub afterglow: Option<Afterglow>,
    pub monochrome: bool,
    pub key: String,
    pub bounds: Rect,
    pub items: Vec<Draw>,
    pub titles: Vec<Title>,
    pub effect: Effect,
    pub wave: Option<Wave>,
    pub shadow: f32,
    pub underlight: Option<u32>,
    pub backdrop: Option<Backdrop>,
    pub radius: f32,
    pub revision: u64,
    pub fade_right: Option<(f32, f32)>,
    pub dimmed: bool,
    pub drop_id: u64,
}

/// Panel-local switcher geometry. The first tile remains index zero even
/// while scrolling. The compositor can reconstruct the grid without a tile list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwitchGrid {
    pub first: Rect,
    pub clip: Rect,
    pub gap: f32,
    pub columns: usize,
    pub count: usize,
    pub selected: usize,
}

/// A live compositor source and visible viewport. Never contains image pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Preview {
    pub window: isize,
    pub owner: u64,
    pub bounds: Rect,
    pub clip: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub rect: Rect,
    pub action: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AccessAction {
    Focus,
    Invoke,
    SetValue(f64),
    SetText(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Role {
    Button,
    Toggle,
    Slider,
    Edit,
    Menu,
    MenuItem,
    Toolbar,
    Dialog,
    Status,
    Tab,
    ListItem,
    Text,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Accessible {
    pub hit: Hit,
    pub name: String,
    pub role: Role,
    pub focused: bool,
    pub disabled: bool,
    pub checked: Option<bool>,
    pub value: Option<String>,
    pub range: Option<(f64, f64, f64, f64)>,
}

/// All positions are local to the clicked layer. A scrolled control can have
/// a smaller visible hit region than the bounds used to compute the wave.
#[derive(Clone, Copy)]
pub struct Ripple {
    pub bounds: Rect,
    pub center: (f32, f32),
    pub radius: f32,
    pub corner: f32,
    pub rgb: u32,
}

/// Shared by the pointer path, compositor and window clipping mask.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LauncherLayout {
    #[default]
    Row,
    Dock,
    Left,
    Right,
    Top,
    TopDock,
}

impl LauncherLayout {
    pub fn new(position: &str, dock: bool) -> Self {
        match (position, dock) {
            ("Left", _) => Self::Left,
            ("Right", _) => Self::Right,
            ("Top", true) => Self::TopDock,
            ("Top", false) => Self::Top,
            (_, true) => Self::Dock,
            (_, false) => Self::Row,
        }
    }

    pub fn vertical(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    pub fn axis(self, x: f32, y: f32) -> f32 {
        if self.vertical() { y } else { x }
    }

    /// The CSS transform origin, clamped so the magnified bitmap fits the display.
    pub fn pivot(self, r: Rect, width: f32, height: f32, peak: f32) -> (f32, f32) {
        let (x, y) = match self {
            Self::Row => (0.5, 0.65),
            Self::Dock => (0.5, 0.84),
            Self::Left => (0.1, 0.5),
            Self::Right => (0.9, 0.5),
            Self::Top => (0.5, 0.35),
            Self::TopDock => (0.5, 0.16),
        };
        let fit = |fraction: f32, start: f32, extent: f32, limit: f32| {
            let gain = peak - 1.;
            let anchor = fraction * extent;
            if gain <= 0. {
                return anchor;
            }
            let room = (limit - start - extent).max(0.);
            anchor.max(extent - room / gain).min(start.max(0.) / gain)
        };
        (fit(x, r.x, r.width, width), fit(y, r.y, r.height, height))
    }
}

/// Both native input regions and pointer handling use the same physical edges.
/// A split layout keeps its menu at the top, independently of the launcher.
#[derive(Clone, Copy)]
pub struct RevealEdges {
    launcher: LauncherLayout,
    menu: bool,
}

impl RevealEdges {
    pub fn new(position: &str, menu: bool) -> Self {
        Self {
            launcher: LauncherLayout::new(position, false),
            menu: menu && position != "Top",
        }
    }

    pub fn strips(self, (w, h): (f32, f32), depth: f32) -> impl Iterator<Item = Rect> {
        let x = depth.min(w);
        let y = depth.min(h);
        let top = Rect::new(0., 0., w, y);
        let first = match self.launcher {
            LauncherLayout::Left => Rect::new(0., 0., x, h),
            LauncherLayout::Right => Rect::new(w - x, 0., x, h),
            LauncherLayout::Top | LauncherLayout::TopDock => top,
            LauncherLayout::Row | LauncherLayout::Dock => Rect::new(0., h - y, w, y),
        };
        std::iter::once(first).chain(self.menu.then_some(top))
    }

    pub fn contains(self, size: (f32, f32), point: (f32, f32), depth: f32) -> bool {
        self.strips(size, depth)
            .any(|r| r.contains(point.0, point.1))
    }
}

#[test]
fn auto_hide_preserves_both_split_edges_and_yields_the_interior() {
    let size = (1920., 1080.);
    let edges = [
        ("Left", (1., 500.)),
        ("Top", (500., 1.)),
        ("Right", (1919., 500.)),
        ("Bottom", (500., 1079.)),
    ];
    for (side, _) in edges {
        for split in [false, true] {
            let reveal = RevealEdges::new(side, split);
            assert_eq!(
                reveal.strips(size, 2.).count(),
                1 + usize::from(split && side != "Top")
            );
            assert!(!reveal.contains(size, (500., 500.), 6.));
            assert!(!reveal.contains(size, (-1., 1.), 6.));
            for (edge, point) in edges {
                assert_eq!(
                    reveal.contains(size, point, 2.),
                    edge == side || split && edge == "Top"
                );
            }
        }
    }
}

/// Position along the strip and reach use the same DIPs as the launcher slots.
/// The compositor holds the last position during the exit animation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LauncherLens {
    pub layout: LauncherLayout,
    pub bounds: Rect,
    pub pointer: Option<f32>,
    pub radius: f32,
    pub peak: f32,
}

impl LauncherLens {
    pub const BAR: usize = 0;
    pub const DOCK: usize = 1;

    pub fn strip(layer: &Layer) -> usize {
        if layer.key.starts_with("dock:") {
            Self::DOCK
        } else {
            Self::BAR
        }
    }

    pub fn new(view: &View, bounds: Rect, scale: f32, percent: i32) -> Option<Self> {
        Self::for_layout(view, bounds, scale, percent, LauncherLayout::Row)
    }

    pub fn for_layout(
        view: &View,
        bounds: Rect,
        scale: f32,
        percent: i32,
        layout: LauncherLayout,
    ) -> Option<Self> {
        (view.motion && !view.suppress_lens && percent > 100).then_some(Self {
            layout,
            bounds,
            pointer: view
                .over(bounds)
                .then(|| layout.axis(view.cursor.0, view.cursor.1)),
            radius: 92. * scale,
            peak: percent as f32 / 100.,
        })
    }

    /// Hover state changes require a layout. Movement within the strip only
    /// changes a single property shared by all of the retained icon faces.
    pub fn stays_inside(self, x: f32, y: f32) -> bool {
        self.pointer.is_some() && self.bounds.contains(x, y)
    }
}

#[test]
fn lens_axis_and_origin_follow_the_selected_display_edge() {
    let icon = Rect::new(150., 150., 30., 30.);
    for (layout, expected) in [
        (LauncherLayout::Left, (3., 15.)),
        (LauncherLayout::Right, (27., 15.)),
        (LauncherLayout::Top, (15., 10.5)),
        (LauncherLayout::TopDock, (15., 4.8)),
        (LauncherLayout::Row, (15., 19.5)),
        (LauncherLayout::Dock, (15., 25.2)),
    ] {
        let (x, y) = layout.pivot(icon, 500., 500., 1.6);
        assert!((x - expected.0).abs() < 0.001 && (y - expected.1).abs() < 0.001);
        assert_eq!(layout.axis(2., 3.), if y == 15. { 3. } else { 2. });
    }
}

#[test]
fn pointer_only_updates_use_the_actual_shifted_launcher_bounds() {
    let lens = LauncherLens {
        layout: LauncherLayout::Row,
        bounds: Rect::new(40., 12., 320., 44.),
        pointer: Some(124.),
        radius: 92.,
        peak: 1.4,
    };
    assert!(lens.stays_inside(190., 20.));
    assert!(!lens.stays_inside(190., 58.));
    assert!(
        !LauncherLens {
            pointer: None,
            ..lens
        }
        .stays_inside(190., 20.)
    );
}

/// One frame of empty draw lists, in layer order. Never retain paint, text or
/// picture handles, or let a large settings page determine idle capacity.
#[derive(Default)]
pub struct DrawBuffers {
    lists: Vec<Vec<Draw>>,
    capacity: usize,
}

impl DrawBuffers {
    pub fn recycle(&mut self, mut items: Vec<Draw>) {
        let size = items.capacity();
        if size > 128 || self.capacity + size > 1024 || self.lists.len() >= 96 {
            return;
        }
        items.clear();
        self.capacity += size;
        self.lists.push(items);
    }

    fn take(&mut self) -> Vec<Draw> {
        let items = self.lists.pop().unwrap_or_default();
        self.capacity -= items.capacity();
        items
    }

    pub fn begin_paint(&mut self) {
        self.lists.clear();
        self.capacity = 0;
    }

    /// Widgets are built first in the main view, then painted separately.
    pub fn prepend_widgets(&mut self, widgets: &mut Self) {
        self.capacity += std::mem::take(&mut widgets.capacity);
        self.lists.extend(widgets.lists.drain(..).rev());
    }
}

/// Unset channels follow the active accent, including temporary widget themes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EffectColours {
    pub rim: Option<u32>,
    pub underlight: Option<u32>,
    pub glow: Option<u32>,
    pub liquid: Option<u32>,
    pub indicator: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WorkArea {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

pub struct View {
    theme: String,
    placement: (crate::motion::BarEdge, bool, bool),
    pub theme_changed: bool,
    pub media_glow: Option<MediaGlow>,
    pub discord_glow: Option<MediaGlow>,
    pub width: f32,
    pub height: f32,
    /// Top and bottom strips already outside the Windows work area, in DIPs.
    pub reserved: (f32, f32),
    /// Requested monitor insets in DIPs. None returns ownership to Explorer.
    pub work_area: Option<WorkArea>,
    /// Yield the complete edge, including any reveal target, to a full-screen client.
    pub fullscreen_client: bool,
    /// Leading layers that belong behind applications on a desktop host.
    pub desktop_layers: usize,
    pub cursor: (f32, f32),
    pub ink: u32,
    pub dim: u32,
    pub base: u32,
    pub accent: u32,
    pub effects: EffectColours,
    pub motion: bool,
    pub system_light: bool,
    pub pressed: Option<Rect>,
    pub click: Option<(f32, f32)>,
    pub ripple: Option<(usize, Ripple)>,
    pub suppress_lens: bool,
    pub launcher_lenses: [Option<LauncherLens>; 2],
    pub closed_launchers: Vec<isize>,
    pub title_speed: Option<f32>,
    pub blur: Option<f32>,
    pub calm: bool,
    pub speed: f32,
    pub layers: Vec<Layer>,
    pub buffers: DrawBuffers,
    pub hits: Vec<Hit>,
    pub collect_access: bool,
    /// Explicit permission to stream a dragged window into its rotating card.
    pub rotate_live_preview: bool,
    pub accessible: Vec<Accessible>,
    pub labels: std::collections::HashMap<String, String>,
    pub checked: std::collections::HashMap<String, bool>,
    pub previews: Vec<Preview>,
    pub switch_grid: Option<SwitchGrid>,
    pub editor: Option<(String, (u32, u32))>,
    clip: Option<Rect>,
    transitions: Transitions,
}

impl View {
    pub fn new(width: f32, height: f32, cursor: (f32, f32), motion: bool) -> Self {
        Self {
            theme: String::new(),
            placement: Default::default(),
            theme_changed: false,
            media_glow: None,
            discord_glow: None,
            width,
            height,
            reserved: (0., 0.),
            work_area: None,
            fullscreen_client: false,
            desktop_layers: 0,
            cursor,
            ink: style::INK,
            dim: style::DIM,
            base: style::BASE,
            accent: style::ACCENT,
            effects: EffectColours::default(),
            motion,
            system_light: false,
            pressed: None,
            click: None,
            ripple: None,
            suppress_lens: false,
            launcher_lenses: [None; 2],
            closed_launchers: Vec::new(),
            title_speed: None,
            blur: Some(28.),
            calm: false,
            speed: 1.,
            layers: Vec::new(),
            buffers: DrawBuffers::default(),
            hits: Vec::new(),
            collect_access: false,
            rotate_live_preview: false,
            accessible: Vec::new(),
            labels: Default::default(),
            checked: Default::default(),
            previews: Vec::new(),
            switch_grid: None,
            editor: None,
            clip: None,
            transitions: Transitions::default(),
        }
    }

    /// Reuse the frame's lists without leaking clips, theme overrides or input
    /// targets into the next layout.
    pub fn reset(&mut self, width: f32, height: f32, cursor: (f32, f32), motion: bool) {
        self.layers.clear();
        self.buffers.lists.reverse();
        self.hits.clear();
        self.accessible.clear();
        self.labels.clear();
        self.checked.clear();
        self.previews.clear();
        self.closed_launchers.clear();
        self.transitions.begin();
        *self = Self {
            theme: std::mem::take(&mut self.theme),
            placement: self.placement,
            layers: std::mem::take(&mut self.layers),
            buffers: std::mem::take(&mut self.buffers),
            hits: std::mem::take(&mut self.hits),
            accessible: std::mem::take(&mut self.accessible),
            labels: std::mem::take(&mut self.labels),
            checked: std::mem::take(&mut self.checked),
            previews: std::mem::take(&mut self.previews),
            closed_launchers: std::mem::take(&mut self.closed_launchers),
            transitions: std::mem::take(&mut self.transitions),
            ..Self::new(width, height, cursor, motion)
        };
    }

    /// Each display retains its own theme between frames. Initial paint still plays the launch animation.
    pub fn select_theme(
        &mut self,
        theme: &str,
        edge: crate::motion::BarEdge,
        menu_bottom: bool,
        auto_hide: bool,
    ) {
        let placement = (edge, menu_bottom, auto_hide);
        self.theme_changed =
            !self.theme.is_empty() && (self.theme != theme || self.placement != placement);
        self.placement = placement;
        if self.theme != theme {
            theme.clone_into(&mut self.theme);
        }
    }

    pub fn layer(&mut self, key: impl Into<String>, bounds: Rect) {
        self.clip = None;
        self.layers.push(Layer {
            afterglow: None,
            monochrome: false,
            key: key.into(),
            bounds,
            items: self.buffers.take(),
            titles: Vec::new(),
            effect: Effect::Fixed,
            wave: None,
            shadow: 0.,
            underlight: None,
            backdrop: None,
            radius: 0.,
            revision: 0,
            fade_right: None,
            dimmed: false,
            drop_id: 0,
        });
    }

    pub fn effect(&mut self, effect: Effect) {
        if let Some(layer) = self.layers.last_mut() {
            layer.effect = effect
        }
    }

    pub fn clip(&mut self, clip: Option<Rect>) {
        self.clip = clip
    }

    pub fn current_clip(&self) -> Option<Rect> {
        self.clip
    }

    fn pressed_at(&self, r: Rect) -> bool {
        self.pressed.is_some_and(|p| {
            (p.x - r.x).abs() < 0.01
                && (p.y - r.y).abs() < 0.01
                && (p.width - r.width).abs() < 0.01
                && (p.height - r.height).abs() < 0.01
        })
    }

    /// Match the preview's page zoom while keeping the surrounding frame,
    /// anchor, screen breakpoints and pointer hit tests in screen coordinates.
    pub fn page(&mut self, bounds: Rect, zoom: f32, draw: impl FnOnce(&mut Self, Rect)) {
        if zoom == 1. {
            draw(self, bounds);
            return;
        }
        let origin = (bounds.x, bounds.y);
        let project = |r: Rect| r.scaled(origin, zoom);
        let local = |r: Rect| r.scaled((0., 0.), zoom);
        let unproject = |(x, y): (f32, f32)| {
            (
                bounds.x + (x - bounds.x) / zoom,
                bounds.y + (y - bounds.y) / zoom,
            )
        };
        let (cursor, pressed, click, clip) = (self.cursor, self.pressed, self.click, self.clip);
        self.cursor = unproject(cursor);
        self.pressed = pressed.map(|r| r.scaled(origin, zoom.recip()));
        self.click = click.map(unproject);
        self.clip = clip.map(|r| r.scaled(origin, zoom.recip()));
        let panel = self.layers.len() - 1;
        let first = self.layers[panel].items.len();
        let hits = self.hits.len();
        let accessible = self.accessible.len();
        let previews = self.previews.len();
        let had_grid = self.switch_grid.is_some();
        draw(self, bounds.scaled(origin, zoom.recip()));
        if !had_grid && let Some(grid) = &mut self.switch_grid {
            grid.first = local(grid.first);
            grid.clip = local(grid.clip);
            grid.gap *= zoom;
        }
        for (i, layer) in self.layers[panel..].iter_mut().enumerate() {
            if i > 0 {
                layer.bounds = project(layer.bounds);
            }
            let skip = if i == 0 { first } else { 0 };
            for item in &mut layer.items[skip..] {
                item.rect = local(item.rect);
                item.clip = item.clip.map(local);
                item.paint.scale(zoom);
            }
            for title in &mut layer.titles {
                title.bounds = local(title.bounds);
                title.crop = local(title.crop);
                title.size *= zoom;
            }
        }
        for hit in &mut self.hits[hits..] {
            hit.rect = project(hit.rect);
        }
        for node in &mut self.accessible[accessible..] {
            node.hit.rect = project(node.hit.rect);
        }
        for tile in &mut self.previews[previews..] {
            tile.bounds = project(tile.bounds);
            tile.clip = project(tile.clip);
        }
        if let Some((index, ripple)) = &mut self.ripple
            && *index >= panel
        {
            ripple.bounds = local(ripple.bounds);
            ripple.center = (ripple.center.0 * zoom, ripple.center.1 * zoom);
            ripple.radius *= zoom;
            ripple.corner *= zoom;
        }
        (self.cursor, self.pressed, self.click, self.clip) = (cursor, pressed, click, clip);
    }

    fn push(&mut self, rect: Rect, paint: Paint) {
        self.push_with(rect, || paint)
    }

    // Delay owned text and glyph creation until the original clipping checks pass.
    fn push_with(&mut self, rect: Rect, paint: impl FnOnce() -> Paint) {
        if rect.width <= 0. || rect.height <= 0. {
            return;
        }
        if self.layers.is_empty() {
            self.layer("desktop", Rect::new(0., 0., self.width, self.height))
        }
        let layer = self.layers.last_mut().unwrap();
        let local = |r: Rect| {
            Rect::new(
                r.x - layer.bounds.x,
                r.y - layer.bounds.y,
                r.width,
                r.height,
            )
        };
        if let Some(c) = self.clip {
            let visible = rect.intersection(c);
            if visible.width <= 0. || visible.height <= 0. {
                return;
            }
        }
        layer.items.push(Draw {
            rect: local(rect),
            paint: paint(),
            clip: self.clip.map(local),
        });
    }

    pub fn rect(&mut self, r: Rect, radius: f32, rgb: u32, alpha: f32) {
        if alpha > 0. {
            self.push(r, Paint::Fill(radius, rgb, alpha.min(1.)))
        }
    }

    pub fn gradient(&mut self, r: Rect, radius: f32, rgb: u32, left: f32, right: f32) {
        if left > 0. || right > 0. {
            self.push(
                r,
                Paint::Gradient(radius, rgb, left.clamp(0., 1.), right.clamp(0., 1.)),
            );
        }
    }

    pub fn outline(&mut self, r: Rect, radius: f32, rgb: u32, alpha: f32, width: f32) {
        self.push(r, Paint::Outline(radius, rgb, alpha, width))
    }

    pub fn glass(&mut self, r: Rect, radius: f32, opacity: f32, shadow: f32) {
        self.widget_glass(r, radius, opacity, shadow, false);
    }

    pub fn widget_glass(
        &mut self,
        r: Rect,
        radius: f32,
        opacity: f32,
        shadow: f32,
        own_theme: bool,
    ) {
        self.glass_surface(r, radius, opacity, shadow, own_theme, true);
    }

    /// A single continuous material for bars whose edges are defined by tint and blur.
    pub fn seamless_glass(&mut self, r: Rect, radius: f32, opacity: f32, shadow: f32) {
        self.glass_surface(r, radius, opacity, shadow, false, false);
    }

    fn glass_surface(
        &mut self,
        r: Rect,
        radius: f32,
        opacity: f32,
        shadow: f32,
        own_theme: bool,
        rimmed: bool,
    ) {
        if let Some(layer) = self.layers.last_mut() {
            layer.radius = radius.max(0.).min(r.width.min(r.height) * 0.5);
        }
        let Some(backing) = style::Backing::new(opacity, shadow, self.blur.unwrap_or_default())
        else {
            return;
        };
        if !own_theme
            && self.effects.rim.is_some()
            && let Some(layer) = self.layers.last_mut()
        {
            layer.afterglow = Some(if matches!(layer.effect, Effect::Pill { .. }) {
                Afterglow::Pill
            } else {
                Afterglow::Pane
            });
        }
        self.rect(r, radius, self.base, backing.opacity);
        let light = self.light_surface();
        if rimmed {
            let rim = match (own_theme, light) {
                (true, true) => 145.,
                (true, false) => 51.,
                (false, true) => 166.,
                (false, false) => 40.,
            };
            self.push(
                r.inset(0.5),
                Paint::Rim(
                    (radius - 0.5).max(0.),
                    self.effects.rim.filter(|_| !own_theme).unwrap_or(0xffffff),
                    rim / 255.,
                    1.,
                ),
            );
        }
        if let Some(layer) = self.layers.last_mut() {
            if self.blur.is_some() && backing.opacity < 1. {
                layer.backdrop = Some(Backdrop {
                    bounds: Rect {
                        x: r.x - layer.bounds.x,
                        y: r.y - layer.bounds.y,
                        ..r
                    },
                    radius: radius.min(r.width.min(r.height) * 0.5).max(0.),
                    deviation: backing.blur,
                    saturation: backing.saturation,
                });
            }
            layer.shadow = backing.shadow * if light { 0.55 } else { 1. };
            if self.motion && matches!(layer.effect, Effect::Pill { .. }) {
                layer.underlight = Some(self.effects.underlight.unwrap_or(self.accent));
            }
        }
    }

    pub fn field(&mut self, r: Rect, value: &str, offsets: (u32, u32)) {
        self.draw_field(r, value, offsets, 13.);
    }

    pub fn entry_text(&mut self, key: &str, r: Rect, value: &str, hint: &str, size: f32) {
        if value.is_empty() {
            self.text(r, hint, size, self.dim, false);
        }
        if let Some((active, offsets)) = &self.editor
            && key == active
        {
            self.draw_field(r, value, *offsets, size);
        } else if !value.is_empty() {
            self.text(r, value, size, self.ink, false);
        }
    }

    fn draw_field(&mut self, r: Rect, value: &str, offsets: (u32, u32), size: f32) {
        let ink = self.ink;
        let accent = self.accent_text();
        self.push_with(r, || Paint::Field {
            value: value.into(),
            size,
            offsets,
            ink,
            accent,
        });
    }

    pub fn text(&mut self, r: Rect, value: impl Into<String>, size: f32, rgb: u32, bold: bool) {
        self.label(r, || value.into(), size, rgb, bold, false)
    }

    fn label(
        &mut self,
        r: Rect,
        value: impl FnOnce() -> String,
        size: f32,
        rgb: u32,
        bold: bool,
        center: bool,
    ) {
        self.push_with(r, || Paint::Text {
            value: value(),
            size,
            rgb,
            bold,
            center,
            icon: false,
        })
    }

    pub fn media_title(&mut self, r: Rect, value: &str, size: f32) {
        self.scrolling_text(r, value, size, self.ink, true);
    }

    pub fn scrolling_text(&mut self, r: Rect, value: &str, size: f32, rgb: u32, bold: bool) {
        let text = || {
            value
                .chars()
                .take(128)
                .filter(|c| !c.is_control())
                .collect()
        };
        let Some(speed) = self.title_speed.filter(|s| self.motion && s.is_finite()) else {
            self.label(r, text, size, rgb, bold, false);
            return;
        };
        let crop = self.clip.map_or(r, |clip| r.intersection(clip));
        if crop.width <= 0. || crop.height <= 0. {
            return;
        }
        if let Some(layer) = self.layers.last_mut() {
            let local = |rect: Rect| Rect {
                x: rect.x - layer.bounds.x,
                y: rect.y - layer.bounds.y,
                ..rect
            };
            layer.titles.reserve_exact(1);
            layer.titles.push(Title {
                bounds: local(r),
                crop: local(crop),
                text: text(),
                size,
                rgb,
                bold,
                speed: speed.clamp(10., 60.),
            });
        }
    }

    /// Centre the visible ink of a compact count, independent of line spacing.
    pub fn badge_text(&mut self, r: Rect, value: String, size: f32, rgb: u32) {
        self.push(r, Paint::BadgeText { value, size, rgb });
    }

    pub fn center(&mut self, r: Rect, value: impl Into<String>, size: f32, rgb: u32, bold: bool) {
        self.label(r, || value.into(), size, rgb, bold, true)
    }

    pub fn clock_text(&mut self, r: Rect, value: String, size: f32, rgb: u32, style: u8) {
        self.push(r, Paint::Clock(value, size, rgb, style))
    }

    pub fn windows_mark(&mut self, r: Rect) {
        self.push(r, Paint::WindowsMark)
    }

    pub fn preview_motion(&mut self, r: Rect, anchor: Rect) {
        let pivot_y = if r.y < anchor.y { 1. } else { 0. };
        let pivot_x = ((anchor.x + anchor.width * 0.5 - r.x) / r.width).clamp(0., 1.);
        self.effect(if self.calm {
            Effect::Popup {
                quick: false,
                pivot: pivot_y,
            }
        } else {
            Effect::Preview {
                pivot_x,
                pivot_y,
                card_span: [r.width, 0.],
                focus: None,
            }
        });
    }

    pub fn preview_focus(&mut self, card: Rect) {
        let hovered = self.over(card);
        let Some(layer) = self.layers.last_mut() else {
            return;
        };
        let r = card.inset(4.);
        // Only occupied slots count. Navigation and empty positions on the last page stay dry.
        if let Effect::Preview { card_span, .. } = &mut layer.effect {
            let x = r.x - layer.bounds.x;
            card_span[0] = card_span[0].min(x);
            card_span[1] = card_span[1].max(x);
        }
        if !hovered {
            return;
        }
        if let Effect::Preview { focus, .. } = &mut layer.effect {
            *focus = Some(Rect::new(
                r.x - layer.bounds.x,
                r.y - layer.bounds.y,
                r.width,
                r.height,
            ));
        } else if self.calm && matches!(layer.effect, Effect::Popup { .. }) {
            self.outline(r, 14., self.accent, 0.92, 1.5);
        }
    }

    pub fn glass_mark(&mut self, r: Rect) {
        self.push(r, Paint::GlassMark(self.ink))
    }

    pub fn activities_mark(&mut self, r: Rect) {
        self.push(r, Paint::ActivitiesMark(self.ink))
    }

    pub fn icon(&mut self, r: Rect, glyph: char, size: f32, rgb: u32) {
        self.push_with(r, || Paint::Text {
            value: glyph.to_string(),
            size,
            rgb,
            bold: false,
            center: true,
            icon: true,
        })
    }

    pub fn app_icon(
        &mut self,
        r: Rect,
        source: impl Into<IconSource>,
        fallback: impl Into<String>,
    ) {
        let light = self.light_surface();
        let ink = self.ink;
        self.push_with(r, || {
            let name = fallback.into();
            let invert = light && name.eq_ignore_ascii_case("ChatGPT");
            Paint::AppIcon(source.into(), name, invert, ink)
        })
    }

    pub fn image(&mut self, r: Rect, bytes: std::sync::Arc<[u8]>) {
        self.push(r, Paint::Image(bytes))
    }

    pub fn wallpaper(&mut self, r: Rect, bytes: std::sync::Arc<[u8]>, brightness: u8, night: bool) {
        let ms = if self.motion { 200. } else { 0. };
        let level = f32::from(brightness.clamp(10, 100));
        let brightness = 0.45 + 0.55 * (level / 84.);
        let warmth = 0.42 * f32::from(night);
        let gain = self.transitions.fixed("wall:gain", brightness, ms);
        let sepia = self.transitions.fixed("wall:sepia", warmth, ms);
        let changing = gain != brightness || sepia != warmth;
        self.push(r, Paint::Wallpaper(bytes, gain, sepia, changing))
    }

    pub fn photo(
        &mut self,
        r: Rect,
        pixels: std::sync::Arc<[u8]>,
        radius: f32,
        zoom: f32,
        focal_y: f32,
    ) {
        self.push(
            r,
            Paint::Photo {
                pixels,
                radius: radius.max(0.),
                zoom: zoom.max(1.),
                focal_y: focal_y.clamp(0., 1.),
            },
        );
    }

    pub fn ring(&mut self, r: Rect, fraction: f32, glyph: char) {
        self.push(
            r,
            Paint::Ring(fraction.clamp(0., 1.), self.accent, self.light_surface()),
        );
        self.icon(r, glyph, r.width * 0.42, self.dim)
    }

    pub fn line(&mut self, x: f32, y: f32, x2: f32, y2: f32, width: f32, rgb: u32) {
        self.push(
            Rect::new(x, y, width, width),
            Paint::Line(x2 - x, y2 - y, width, rgb),
        )
    }

    pub fn graph(&mut self, r: Rect, values: &[f32]) {
        let high = values.iter().copied().fold(1_f32, f32::max) * 1.08;
        let last = values.len().saturating_sub(1).max(1) as f32;
        let points = values
            .iter()
            .enumerate()
            .map(|(i, value)| Some((i as f32 / last, value / high)))
            .collect();
        self.push(r, Paint::Graph(points, self.accent_text(), true));
    }

    /// Coordinates are fractions from the lower left. None breaks the line.
    pub fn trace(&mut self, r: Rect, points: Vec<Option<(f32, f32)>>) {
        self.push(r, Paint::Graph(points, self.accent, false))
    }

    pub fn hit(&mut self, rect: Rect, action: impl Into<String>) {
        self.register_hit(rect, action, None)
    }

    pub fn button_hit(&mut self, rect: Rect, action: impl Into<String>, radius: f32) {
        self.register_hit(rect, action, Some(radius))
    }

    fn register_hit(&mut self, bounds: Rect, action: impl Into<String>, corner: Option<f32>) {
        let rect = self.clip.map_or(bounds, |c| c.intersection(bounds));
        if rect.width <= 0. || rect.height <= 0. {
            return;
        }
        self.hits.push(Hit {
            rect,
            action: action.into(),
        });
        if self.motion
            && self.pressed_at(rect)
            && let (Some((x, y)), Some(corner), Some(layer)) =
                (self.click, corner, self.layers.last())
            && rect.contains(x, y)
        {
            let wave = Ripple {
                bounds: Rect::new(
                    rect.x - layer.bounds.x,
                    rect.y - layer.bounds.y,
                    rect.width,
                    rect.height,
                ),
                center: (x - rect.x, y - rect.y),
                radius: 1.3 * bounds.width.hypot(bounds.height) * std::f32::consts::FRAC_1_SQRT_2,
                corner: corner.min(rect.width.min(rect.height) * 0.5),
                rgb: self.ink,
            };
            self.ripple = Some((self.layers.len() - 1, wave));
        }
    }

    pub fn over(&self, r: Rect) -> bool {
        r.contains(self.cursor.0, self.cursor.1)
    }

    pub fn smooth_ms(&self) -> f32 {
        150. / self.speed.max(0.1)
    }

    pub fn animating(&self) -> bool {
        self.motion && self.transitions.active
    }

    fn tween(
        &mut self,
        key: impl std::hash::Hash,
        role: u8,
        on: bool,
        ms: f32,
        curve: Curve,
    ) -> f32 {
        let layer = self
            .layers
            .last()
            .map(|l| l.key.as_str())
            .unwrap_or("desktop");
        self.transitions.sample(
            (layer, key, role),
            on,
            if self.motion { ms } else { 0. },
            curve,
        )
    }

    pub fn transition(&mut self, key: &str, active: bool, millis: f32) -> f32 {
        self.tween(key, 0, active, millis, Curve::Motion)
    }

    /// A continuous coordinate can change by more than one unit per frame.
    /// Preserve the visible position when retargeting, with a fixed travel time.
    pub fn position(&mut self, key: &str, value: f32, millis: f32) -> f32 {
        let ms = if self.motion {
            millis / self.speed.max(0.1)
        } else {
            0.
        };
        self.transitions.fixed(("position", key), value, ms)
    }

    pub fn fade(&mut self, key: &str, active: bool) -> f32 {
        self.tween(key, 1, active, self.smooth_ms(), Curve::Ease)
    }

    pub fn light_surface(&self) -> bool {
        style::bright(self.base)
    }

    pub fn liquid_colour(&self) -> u32 {
        self.effects.liquid.unwrap_or(self.accent)
    }

    pub fn liquid_outline(&self) -> u32 {
        self.effects.liquid.unwrap_or_else(|| self.accent_text())
    }

    pub fn accent_text(&self) -> u32 {
        style::accent_text(self.accent, self.base)
    }

    pub fn press_rect(&mut self, r: Rect, key: &str, scale: f32) -> Rect {
        self.press_curve(r, key, scale, Curve::Motion)
    }

    pub fn ease_press(&mut self, r: Rect, key: &str, scale: f32) -> Rect {
        self.press_curve(r, key, scale, Curve::Ease)
    }

    fn press_curve(&mut self, r: Rect, key: &str, scale: f32, curve: Curve) -> Rect {
        let hit = self.clip.map_or(r, |c| c.intersection(r));
        let active = self.pressed_at(hit);
        let eased = self.tween(
            (key, r.x.to_bits(), r.y.to_bits()),
            2,
            active,
            self.smooth_ms(),
            curve,
        );
        let inset = (1. - scale) * eased * 0.5;
        r.at(
            r.width * inset,
            r.height * inset,
            r.width * (1. - 2. * inset),
            r.height * (1. - 2. * inset),
        )
    }

    pub fn toggle(&mut self, rail: Rect, key: &str, checked: bool, enabled: bool) {
        let t = self.tween(key, 3, checked, self.smooth_ms(), Curve::Ease);
        let lit = if enabled { t } else { 0. };
        self.rect(
            rail,
            11.,
            style::mix(self.ink, self.accent, lit),
            0.157 + 0.843 * lit,
        );
        self.rect(
            rail.at(4. + t * 17., 4., 14., 14.),
            7.,
            style::mix(self.ink, 0x171717, lit),
            if enabled { 1. } else { 0.42 },
        );
    }

    pub fn button_face(&mut self, r: Rect, key: &str, selected: bool) -> Rect {
        // Two buttons in a single page can dispatch the same command.
        let position = (key, r.x.to_bits(), r.y.to_bits());
        let hover = self.tween(position, 4, self.over(r), self.smooth_ms(), Curve::Ease);
        let on = self.tween(position, 5, selected, self.smooth_ms(), Curve::Ease);
        let face = if self.layers.last().is_some_and(|layer| {
            layer.wave.is_some()
                || layer.key.starts_with("bar:")
                || layer.key.starts_with("widget:")
        }) {
            r
        } else {
            self.press_rect(r, key, 0.968)
        };
        let (hi, faint) = if self.light_surface() {
            (143. / 255., 4. / 15.)
        } else {
            (28. / 255., 13. / 255.)
        };
        let selected_alpha = 0.22 + 0.78 * faint;
        let colour = style::mix(0xffffff, self.accent, 0.22 * on / selected_alpha);
        self.rect(
            face,
            10.,
            colour,
            hi * hover * (1. - on) + selected_alpha * on,
        );
        face
    }

    fn button_ink(&mut self) -> u32 {
        // One timeline per surface for the two theme colours. Keep custom widget ink intact.
        if !matches!(self.ink, 0xfbfbfc | 0x18181b) {
            return self.ink;
        }
        let light = self.tween(
            "button-ink",
            6,
            self.ink == 0x18181b,
            self.smooth_ms(),
            Curve::Ease,
        );
        style::mix(0xfbfbfc, 0x18181b, light)
    }

    pub fn button(
        &mut self,
        r: Rect,
        text: impl Into<String>,
        action: impl Into<String>,
        selected: bool,
    ) {
        let action = action.into();
        let face = self.button_face(r, &action, selected);
        let text = text.into();
        if self.collect_access {
            self.labels.insert(action.clone(), text.clone());
        }
        let ink = self.button_ink();
        self.center(
            face,
            text,
            13. * face.height / r.height.max(1.),
            ink,
            selected,
        );
        self.button_hit(r, action, 10.)
    }

    pub fn tool(&mut self, r: Rect, glyph: char, action: impl Into<String>) {
        let action = action.into();
        let face = self.button_face(r, &action, false);
        let ink = self.button_ink();
        self.icon(face, glyph, 15. * face.height / r.height.max(1.), ink);
        self.button_hit(r, action, 10.)
    }
}

/// Estimate text lines for short paragraphs, splitting even unbroken words.
pub fn wrap(text: &str, width: f32, size: f32) -> Vec<String> {
    let limit = (width / (size * 0.54)).max(1.) as usize;
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut count = 0;
    for word in text.split_whitespace() {
        if count > 0 && count + 1 + word.chars().count() > limit {
            lines.push(std::mem::take(&mut line));
            count = 0;
        }
        if count != 0 {
            line.push(' ');
            count += 1;
        }
        for ch in word.chars() {
            if count == limit {
                lines.push(std::mem::take(&mut line));
                count = 0;
            }
            line.push(ch);
            count += 1;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

pub fn target(hits: &[Hit], x: f32, y: f32) -> Option<&Hit> {
    hits.iter().rev().find(|h| h.rect.contains(x, y))
}

#[derive(Clone, Copy, PartialEq)]
pub struct MediaGlow {
    pub color: u32,
    pub radius: f32,
    pub intensity: f32,
}

impl MediaGlow {
    const EDGE_ALPHA: f32 = 0.66;

    /// Lift quiet signals at higher slider settings while preserving peak headroom.
    /// The input already has an envelope. Adding another time filter here would lag.
    pub fn response(self, level: f32) -> f32 {
        if !level.is_finite() || !self.intensity.is_finite() {
            return 0.;
        }
        let strength = self.intensity.clamp(0., 1.);
        let x = level.clamp(0., 1.);
        // Limit the added light to 15% of the remaining headroom. Quiet
        // syllables lift quickly and the steady level stays well below a hit.
        let lift = 0.15 * strength * x / (x + 0.008);
        strength * (x + (1. - x) * lift)
    }

    /// The surface already applied the intensity slider. Recover the sound level
    /// for the spread so a dimmer preference still gives a full-width crescendo.
    pub fn opacities(self, opacity: f32) -> Option<(f32, f32)> {
        if !opacity.is_finite()
            || opacity <= 0.
            || !self.intensity.is_finite()
            || self.intensity <= 0.
        {
            return None;
        }
        let intensity = self.intensity.min(1.);
        let opacity = opacity.min(intensity);
        let wash = opacity * (opacity / intensity);
        // The two textures overlap. Preserve the requested outer-edge opacity
        // under source-over blending throughout the transition.
        let edge = (opacity - wash) / (1. - Self::EDGE_ALPHA * wash);
        Some((edge, wash))
    }

    pub fn edge_strokes(self, width: f32, height: f32) -> [Draw; 8] {
        self.feather(width, height, (height * 0.11).min(5.))
    }

    pub fn strokes(self, width: f32, height: f32) -> [Draw; 18] {
        self.feather(width, height, (height * 0.38).min(18.))
    }

    fn feather<const N: usize>(self, width: f32, height: f32, depth: f32) -> [Draw; N] {
        let bounds = Rect::new(0., 0., width, height);
        let radius = self.radius.min(height * 0.5);
        std::array::from_fn(|i| {
            // Nested strokes share their outer edge. Avoid dark seams between
            // adjacent anti-aliased rings at fractional display scales.
            let step = 1. / N as f32;
            let t = (i + 1) as f32 * step;
            let stroke = depth * t;
            let inset = stroke * 0.5;
            // Compensate for overlap so the brightest edge stays translucent.
            let strength = |x: f32| Self::EDGE_ALPHA * (1. - x).powi(2);
            let next = strength(t);
            let alpha = (strength(t - step) - next) / (1. - next);
            Draw {
                rect: bounds.inset(inset),
                paint: Paint::Outline((radius - inset).max(0.), self.color, alpha, stroke),
                clip: None,
            }
        })
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Key {
    Escape,
    Tab,
    Enter,
    Backspace,
    Delete,
    Up,
    Down,
    Left,
    Right,
    Space,
    Other(u16),
}

pub enum Event {
    Access(Hit, AccessAction),
    Tick,
    Move(f32, f32),
    /// A shell file drag over a Glass surface, in local DIPs. No file contents or paths.
    FileDrag(Option<(f32, f32)>),
    Down(Option<Hit>, f32, f32, Option<isize>),
    Up(Option<Hit>, f32, f32),
    Context(Option<Hit>, f32, f32),
    Middle(Option<Hit>),
    Wheel(f32, f32, f32),
    Horizontal(f32, f32, f32),
    Pan(f32, f32, f32, f32),
    Caret(u32, bool),
    Key(Key, bool, bool),
    Text(char),
    Cancel,
    BackdropUnavailable,
    FullscreenUnavailable,
}

pub trait Application {
    fn cursor(&self, action: &str) -> Cursor;
    fn space_is_command(&self) -> bool;
    fn hits(&self) -> &[Hit];
    fn finish(&mut self) -> std::io::Result<()>;
    fn event(&mut self, event: Event) -> bool;
    fn draw(&mut self, view: &mut View);
    fn fullscreen(&self) -> bool;
    fn quit(&self) -> bool;
    fn interval_ms(&self) -> u32;
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Cursor {
    #[default]
    Arrow,
    Text,
    Resize,
    Move,
    Hand,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_audio_keeps_dynamics_and_peak_headroom() {
        let mut glow = MediaGlow {
            color: 0xffffff,
            radius: 20.,
            intensity: 1.,
        };
        assert!(glow.response(0.05) > 0.17);
        assert_eq!(glow.response(f32::NAN), 0.);
        for setting in [0., 0.1, 0.5, 0.8, 1.] {
            glow.intensity = setting;
            assert_eq!(glow.response(0.), 0.);
            assert_eq!(glow.response(1.), setting);
            for i in 1..=100 {
                let x = i as f32 / 100.;
                assert_eq!(glow.response(x) > glow.response(x - 0.01), setting > 0.);
            }
        }
    }

    #[test]
    fn glow_depth_follows_sound_and_brightness_follows_the_slider() {
        // Sample the nested outlines at their straight edge in logical pixels.
        let coverage = |strokes: &[Draw], distance: f32| {
            strokes.iter().fold(0., |alpha, draw| {
                let Paint::Outline(_, _, strength, width) = draw.paint else {
                    panic!()
                };
                if distance < width {
                    alpha + (1. - alpha) * strength
                } else {
                    alpha
                }
            })
        };
        for intensity in [0.01, 0.25, 0.5, 0.8, 1.] {
            let style = MediaGlow {
                color: 0x65bdf0,
                radius: 22.,
                intensity,
            };
            let edge = style.edge_strokes(250., 44.);
            let wash = style.strokes(250., 44.);
            let depth = |level| {
                let scaled = level * intensity;
                let (narrow, wide) = style.opacities(scaled).unwrap();
                let alpha = |distance| {
                    let rim = coverage(&edge, distance) * narrow;
                    rim + (1. - rim) * coverage(&wash, distance) * wide
                };
                assert!((alpha(0.) - scaled * MediaGlow::EDGE_ALPHA).abs() < 1e-5);
                (0..22)
                    .take_while(|&x| alpha(x as f32) > 0.15 * alpha(0.))
                    .count()
            };
            assert!(depth(0.1) <= 5);
            assert!(depth(0.1) < depth(0.5));
            assert!(depth(0.5) < depth(1.));
            assert!(depth(1.) >= 10);
            assert_eq!(style.opacities(2.), Some((0., intensity)));
            for invalid in [f32::NAN, f32::INFINITY, -0.1, 0.] {
                assert_eq!(style.opacities(invalid), None);
            }
        }
    }

    #[test]
    fn only_the_active_entry_gets_selection_even_when_rectangles_overlap() {
        let mut v = View::new(400., 300., (0., 0.), false);
        let r = Rect::new(12., 20., 150., 30.);
        v.editor = Some(("query".into(), (0, 3)));
        v.entry_text("query", r, "a🌙", "Find", 15.);
        v.entry_text("different", r, "", "Address", 14.);
        v.text(r, "Alert", 12., v.ink, false);
        let items = &v.layers[0].items;
        assert_eq!(items.len(), 3);
        assert!(matches!(
            items[0].paint,
            Paint::Field {
                offsets: (0, 3),
                size: 15.,
                ..
            }
        ));
        assert!(matches!(&items[1].paint,Paint::Text{value,..} if value=="Address"));
        assert!(matches!(&items[2].paint,Paint::Text{value,..} if value=="Alert"));
        v.reset(400., 300., (0., 0.), false);
        assert!(v.editor.is_none());
    }

    #[test]
    fn position_animates_from_the_visible_value_and_respects_reduced_motion() {
        let mut v = View::new(600., 300., (-1., -1.), true);
        assert_eq!(v.position("dock", 0., 120.), 0.);
        assert_eq!(v.position("dock", 10., 120.), 0.);
        assert!(v.animating());
        v.reset(600., 300., (-1., -1.), false);
        assert_eq!(v.position("dock", 45., 120.), 45.);
        assert!(!v.animating());
    }

    #[test]
    fn custom_lights_are_independent_and_reset_between_frames() {
        let mut view = View::new(600., 300., (-1., -1.), true);
        let r = Rect::new(0., 0., 180., 44.);
        view.effects.underlight = Some(0x44f2cc);
        view.effects.liquid = Some(0xfd825e);
        view.layer("bar:cpu", r);
        view.effect(Effect::Pill {
            hover: true,
            pressed: false,
            top: false,
        });
        view.glass(r, 22., 0.6, 0.);
        assert_eq!(view.layers[0].underlight, Some(0x44f2cc));
        assert_eq!(view.liquid_colour(), 0xfd825e);
        assert_eq!(view.liquid_outline(), 0xfd825e);
        view.reset(600., 300., (-1., -1.), true);
        assert_eq!(view.effects, EffectColours::default());
        assert_eq!(view.liquid_colour(), view.accent);
    }

    #[test]
    fn pill_light_uses_the_accent_independently_of_drop_shadows() {
        let r = Rect::new(0., 0., 180., 44.);
        let mut view = View::new(600., 300., (-1., -1.), true);
        for (hover, motion, opacity, shadow, accent, expected) in [
            (false, true, 0.75, 1., 0xff0000, Some(0xff0000)),
            (true, true, 0.75, 1., 0xff0000, Some(0xff0000)),
            (true, true, 0.75, 1., 0x00ff00, Some(0x00ff00)),
            (true, false, 0.75, 1., 0xff0000, None),
            (true, true, 0., 1., 0xff0000, None),
            (true, true, 0.75, 0., 0xff0000, Some(0xff0000)),
        ] {
            view.motion = motion;
            view.accent = accent;
            view.layer("bar:cpu", r);
            view.effect(Effect::Pill {
                hover,
                pressed: false,
                top: false,
            });
            view.glass(r, 22., opacity, shadow);
            assert_eq!(view.layers.last().unwrap().underlight, expected);
        }
    }

    #[test]
    fn explicit_widget_themes_have_independent_rims_and_shadow_weights() {
        let mut view = View::new(600., 300., (-1., -1.), true);
        let r = Rect::new(0., 0., 200., 44.);
        for (base, own, alpha, strength) in [
            (0x161619, false, 40., 1.),
            (0x151519, true, 51., 1.),
            (0xf9f8f5, false, 166., 0.55),
            (0xfaf9f6, true, 145., 0.55),
        ] {
            view.layer("glass", r);
            view.base = base;
            view.widget_glass(r, 20., 0.4, 1., own);
            view.ring(r, 0.2, 'A');
            let layer = view.layers.last().unwrap();
            assert_eq!(layer.shadow, strength);
            assert!(matches!(layer.items[1].paint, Paint::Rim(_, _, a, 1.) if a == alpha / 255.));
            assert!(
                matches!(layer.items[2].paint, Paint::Ring(_, _, light) if light == (strength < 1.))
            );
        }
    }

    #[test]
    fn light_theme_inverts_only_the_stock_chatgpt_icon() {
        let mut v = View::new(640., 480., (0., 0.), false);
        let r = Rect::new(0., 0., 24., 24.);
        v.base = 0xffffff;
        v.app_icon(r, 1, "ChatGPT");
        v.app_icon(r, 2, "Other");
        v.base = 0;
        v.app_icon(r, 1, "ChatGPT");
        let items = &v.layers[0].items;
        assert!(matches!(items[0].paint, Paint::AppIcon(_, _, true, _)));
        assert!(matches!(items[1].paint, Paint::AppIcon(_, _, false, _)));
        assert!(matches!(items[2].paint, Paint::AppIcon(_, _, false, _)));
    }

    #[test]
    fn missing_catalogue_art_tries_only_the_original_live_window() {
        let mut reads = vec![];
        for (source, available, expected, calls) in [
            (IconSource::for_window(-4, 71), -4, Some(-4), vec![-4]),
            (IconSource::for_window(-4, 71), 71, Some(71), vec![-4, 71]),
            (IconSource::for_window(-4, 72), 71, None, vec![-4, 72]),
            (IconSource::for_window(71, 71), -4, None, vec![71]),
            (IconSource::from(-4), 71, None, vec![-4]),
        ] {
            reads.clear();
            let result = source.resolve(|id| {
                reads.push(id);
                (id == available).then_some(id)
            });
            assert_eq!(result, expected);
            assert_eq!(reads, calls);
        }
    }

    #[test]
    fn absent_app_artwork_keeps_the_widget_ink() {
        let mut view = View::new(600., 300., (-1., -1.), true);
        view.ink = 0x182735;
        view.app_icon(Rect::new(0., 0., 26., 26.), 23, "Browser");
        assert!(matches!(
            view.layers[0].items[0].paint,
            Paint::AppIcon(source, _, false, 0x182735) if source.primary() == 23
        ));
    }

    #[test]
    fn page_zoom_keeps_hit_targets_clips_previews_and_text_on_the_same_pixels() {
        let mut v = View::new(800., 700., (128., 125.), true);
        let frame = Rect::new(100., 100., 600., 500.);
        v.layer("page", frame);
        v.glass(frame, 24., 0.8, 1.);
        v.page(frame, 1.25, |v, r| {
            assert_eq!(r.width, 480.);
            let button = r.at(20., 16., 80., 32.);
            assert!(v.over(button));
            v.clip(Some(button));
            v.text(button, "App", 12., v.ink, true);
            v.hit(button, "app");
            v.previews.push(Preview {
                window: 7,
                owner: 8,
                bounds: button,
                clip: button,
            });
        });
        let screen = Rect::new(125., 120., 100., 40.);
        assert_eq!(v.hits[0].rect, screen);
        assert_eq!(v.previews[0].bounds, screen);
        assert_eq!(v.previews[0].clip, screen);
        assert_eq!(v.previews[0].owner, 8);
        let page = &v.layers[0];
        assert_eq!(page.items[0].rect.width, 600.);
        assert_eq!(page.items[2].clip, Some(Rect::new(25., 20., 100., 40.)));
        assert!(matches!(&page.items[2].paint, Paint::Text { size, .. } if *size == 15.));
    }

    #[test]
    fn switch_grid_zooms_once_in_panel_space_and_clears_on_reset() {
        let mut v = View::new(1200., 900., (-1., -1.), true);
        let frame = Rect::new(260., 150., 750., 500.);
        v.layer("panel:switch", frame);
        v.page(frame, 1.25, |v, _| {
            v.switch_grid = Some(SwitchGrid {
                first: Rect::new(24., -112., 160., 120.),
                clip: Rect::new(20., 60., 560., 320.),
                gap: 8.,
                columns: 3,
                count: 8,
                selected: 7,
            });
        });
        let grid = v.switch_grid.unwrap();
        assert_eq!(grid.first, Rect::new(30., -140., 200., 150.));
        assert_eq!(grid.clip, Rect::new(25., 75., 700., 400.));
        assert_eq!(grid.gap, 10.);
        assert_eq!((grid.columns, grid.count, grid.selected), (3, 8, 7));
        v.layer("menu", frame);
        v.page(frame, 1.5, |_, _| {});
        assert_eq!(v.switch_grid, Some(grid));
        v.reset(1200., 900., (-1., -1.), true);
        assert_eq!(v.switch_grid, None);
    }

    #[test]
    fn two_buttons_with_one_command_do_not_drive_each_others_hover() {
        let mut v = View::new(200., 100., (5., 5.), true);
        let rect = Rect::new(0., 0., 40., 32.);
        for _ in 0..2 {
            v.reset(200., 100., (5., 5.), true);
            v.layer("quick", Rect::new(0., 0., 200., 100.));
            v.button(rect, "Mixer", "quick:Mixer", false);
            v.tool(rect.at(100., 0., 32., 32.), 'M', "quick:Mixer");
            assert!(!v.animating());
        }
        v.reset(200., 100., (100., 5.), false);
        v.toggle(rect, "music", true, true);
        assert_eq!(v.layers[0].items[1].rect.x, 21.);
        assert!(!v.animating());
    }
    #[test]
    fn ripple_is_local_to_visible_button_and_skips_inert_or_reduced_motion_targets() {
        let mut v = View::new(400., 300., (0., 0.), true);
        v.layer("panel", Rect::new(50., 20., 260., 200.));
        let button = Rect::new(68., 35., 80., 60.);
        let visible = Rect::new(68., 65., 80., 30.);
        v.clip(Some(visible));
        v.pressed = Some(visible);
        v.click = Some((100., 68.));
        v.hit(button, "seek");
        assert!(v.ripple.is_none());
        v.button(button, "Open", "open", false);
        let (layer, wave) = v.ripple.take().unwrap();
        assert_eq!(layer, 0);
        assert_eq!(wave.bounds, Rect::new(18., 45., 80., 30.));
        assert_eq!(wave.center, (32., 3.));
        assert!((wave.radius - 91.924).abs() < 0.001);
        v.motion = false;
        v.button(button, "Open", "open", false);
        assert!(v.ripple.is_none());
        v.motion = true;
        v.click = Some((100., 50.));
        v.button(button, "Open", "open", false);
        assert!(v.ripple.is_none());
    }

    #[test]
    fn next_layout_reuses_storage_but_resets_input_and_drawing_state() {
        let mut v = View::new(500., 300., (0., 0.), true);
        let r = Rect::new(10., 10., 60., 20.);
        v.layer("previous", r);
        v.hit(r, "old");
        v.clip(Some(r));
        v.previews.push(Preview {
            window: 3,
            owner: 5,
            bounds: r,
            clip: r,
        });
        v.speed = 1.4;
        v.ink = 0x112233;
        let buffers = (v.layers.as_ptr(), v.hits.as_ptr(), v.previews.as_ptr());
        v.reset(640., 480., (11., 12.), false);
        assert_eq!(
            buffers,
            (v.layers.as_ptr(), v.hits.as_ptr(), v.previews.as_ptr())
        );
        assert!(v.layers.is_empty() && v.hits.is_empty() && v.previews.is_empty());
        assert_eq!((v.width, v.height, v.cursor), (640., 480., (11., 12.)));
        assert!(v.clip.is_none() && !v.motion);
        assert_eq!((v.speed, v.ink), (1., style::INK));
    }

    #[test]
    fn clipped_labels_skip_conversion_but_partial_rows_keep_text_and_hits() {
        struct Hidden;
        impl From<Hidden> for String {
            fn from(_: Hidden) -> Self {
                panic!("clipped label converted to owned text")
            }
        }

        let mut v = View::new(200., 100., (0., 0.), true);
        let clip = Rect::new(10., 10., 120., 30.);
        let hidden = Rect::new(10., 40., 100., 20.);
        v.layer("list", clip);
        v.clip(Some(clip));
        v.text(hidden, Hidden, 12., 0, false);
        v.center(hidden, Hidden, 12., 0, false);
        v.app_icon(hidden, 1, Hidden);
        v.icon(hidden, 'A', 12., 0);
        v.field(hidden, "hidden", (0, 0));
        v.button_hit(hidden, "hidden", 3.);
        assert!(v.layers[0].items.is_empty() && v.hits.is_empty());

        let partial = Rect::new(10., 35., 100., 20.);
        v.collect_access = true;
        v.button(partial, "Visible", "open", false);
        assert_eq!(v.hits[0].rect, partial.intersection(clip));
        assert_eq!(v.labels["open"], "Visible");
        let item = v.layers[0].items.last().unwrap();
        assert_eq!(item.clip, Some(Rect::new(0., 0., 120., 30.)));
        assert!(
            matches!(&item.paint, Paint::Text { value, center: true, .. } if value == "Visible")
        );
    }

    #[test]
    fn marquee_stays_in_the_scrolled_viewport_and_respects_reduced_motion() {
        let mut v = View::new(500., 300., (0., 0.), true);
        v.title_speed = Some(24.);
        v.layer("player", Rect::new(25., 30., 200., 70.));
        let r = Rect::new(40., 44., 100., 21.);
        v.clip(Some(Rect::new(20., 50., 200., 50.)));
        v.media_title(r, "a\nb", 13.);
        let title = &v.layers[0].titles[0];
        assert_eq!(title.crop, Rect::new(15., 20., 100., 15.));
        assert_eq!(title.text, "ab");
        assert_eq!(title.speed, 24.);
        v.motion = false;
        v.layer("second", r);
        v.media_title(r, "Any title", 13.);
        assert!(v.layers[1].titles.is_empty());
        assert_eq!(v.layers[1].items.len(), 1);
    }

    #[test]
    fn invisible_pills_keep_text_and_hits_without_backing() {
        let mut v = View::new(400., 240., (0., 0.), true);
        let r = Rect::new(33., 4., 105., 44.);
        v.layer("pill", r);
        v.glass(r, 24., 0., 1.);
        v.text(r, "Memory", 13., 0, true);
        v.hit(r, "memory");
        assert_eq!(v.layers[0].items.len(), 1);
        assert_eq!(v.layers[0].shadow, 0.);
        assert!(v.layers[0].backdrop.is_none());
        assert_eq!(v.layers[0].items[0].rect.x, 0.);
        assert!(target(&v.hits, 43., 14.).is_some());
    }
    #[test]
    fn frosted_area_and_strength_follow_the_visible_backing() {
        let mut v = View::new(600., 320., (0., 0.), true);
        let r = Rect::new(40., 40., 200., 50.);
        v.layer("widget", r.inset(-8.));
        v.glass(r, 32., 1. / 6., 0.5);
        let effect = v.layers[0].backdrop.unwrap();
        assert_eq!(effect.bounds.x, 8.);
        assert_eq!(effect.radius, 25.);
        assert_eq!(effect.deviation, 14.);
        assert!((effect.saturation - 1.21).abs() < 0.0001);
        v.layer("solid", r);
        v.glass(r, 25., 1., 0.5);
        assert!(v.layers[1].backdrop.is_none());
    }
    #[test]
    fn draw_lists_return_in_layout_order_without_holding_images() {
        let mut v = View::new(200., 100., (0., 0.), true);
        let mut widgets = DrawBuffers::default();
        let image = std::sync::Arc::<[u8]>::from([1, 2, 3]);
        let area = Rect::new(0., 0., 20., 20.);
        let mut clock = Vec::with_capacity(15);
        clock.push(Draw {
            rect: area,
            paint: Paint::Image(image.clone()),
            clip: None,
        });
        widgets.recycle(clock);
        v.buffers.recycle(Vec::with_capacity(4));
        v.buffers.recycle(Vec::with_capacity(500));
        v.reset(200., 100., (0., 0.), true);
        v.buffers.prepend_widgets(&mut widgets);
        assert_eq!(std::sync::Arc::strong_count(&image), 1);
        for (key, capacity) in [("clock", 15), ("bar", 4), ("panel", 0)] {
            v.layer(key, area);
            let items = &v.layers.last().unwrap().items;
            assert!(items.is_empty());
            assert_eq!(items.capacity(), capacity);
        }
        assert_eq!(v.buffers.capacity, 0);
    }

    #[test]
    fn scrolling_clips_input_and_last_hit_wins() {
        let mut v = View::new(400., 240., (0., 0.), false);
        let r = Rect::new(0., 0., 40., 40.);
        v.hit(r, "behind");
        v.clip(Some(r.inset(10.)));
        v.hit(r, "top");
        assert_eq!(target(&v.hits, 11., 11.).unwrap().action, "top");
        assert_eq!(target(&v.hits, 5., 5.).unwrap().action, "behind");
    }
}
