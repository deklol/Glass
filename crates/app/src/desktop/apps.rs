//! Keep catalogue indices stable across refreshes, badges and user-added apps.
use glass_platform::sources::Window;
use glass_ui::view::IconSource;
use std::{cmp::Ordering, ops::Deref, sync::Arc};

#[derive(Clone, Default)]
pub(crate) struct AppNames {
    names: Arc<[String]>,
    sorted: usize,
}

fn compare(left: &str, right: &str) -> Ordering {
    let folded = |byte: u8| byte.to_ascii_lowercase();
    left.bytes().map(folded).cmp(right.bytes().map(folded))
}

impl From<Vec<String>> for AppNames {
    fn from(names: Vec<String>) -> Self {
        // Discovery sorts by Unicode lowercase. Pins use ASCII folding, and
        // later additions append. Only binary-search the verified prefix.
        let sorted = names
            .windows(2)
            .position(|pair| compare(&pair[0], &pair[1]).is_gt())
            .map_or(names.len(), |i| i + 1);
        Self {
            names: names.into(),
            sorted,
        }
    }
}

impl Deref for AppNames {
    type Target = [String];

    fn deref(&self) -> &Self::Target {
        &self.names
    }
}

impl AppNames {
    fn matches<'a>(&'a self, name: &'a str) -> impl Iterator<Item = usize> + 'a {
        let start = self[..self.sorted].partition_point(|s| compare(s, name).is_lt());
        let same = move |&index: &usize| self[index].eq_ignore_ascii_case(name);
        (start..self.sorted)
            .take_while(same)
            .chain((self.sorted..self.len()).filter(same))
    }

    pub fn position(&self, name: &str) -> Option<usize> {
        self.matches(name).next()
    }

    pub fn exact(&self, name: &str) -> Option<usize> {
        self.matches(name).find(|&i| self[i] == name)
    }

    pub fn unique(&self, name: &str) -> Option<usize> {
        let mut hits = self.matches(name);
        let first = hits.next()?;
        hits.next().is_none().then_some(first)
    }

    /// Artwork only. Commands, preview ownership and window grouping keep the HWND.
    pub fn window_icon(&self, window: &Window) -> IconSource {
        let icon = window.icon_id();
        let preferred = if icon < 0 {
            icon
        } else {
            window
                .icon_name()
                .and_then(|name| self.unique(name))
                .map_or(icon, |i| -(i as isize) - 1)
        };
        IconSource::for_window(preferred, window.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artwork_requires_an_unambiguous_app_name_and_never_uses_a_document_title() {
        let apps = AppNames::from(vec!["Calculator".into(), "Editor".into(), "editor".into()]);
        let mut window = Window::fixture();
        window.app = "CALCULATOR".into();
        assert_eq!(
            apps.window_icon(&window),
            IconSource::for_window(-1, window.id)
        );
        window.title.clone_from(&window.app);
        assert_eq!(
            apps.window_icon(&window),
            IconSource::for_window(-1, window.id)
        );
        let caption = Window::caption_fixture("Calculator");
        assert_eq!(apps.window_icon(&caption), caption.id.into());
        window.app = "Editor".into();
        assert_eq!(apps.window_icon(&window), window.id.into());
        window.app = "Portable".into();
        window.id = 86;
        assert_eq!(apps.window_icon(&window), 86.into());
    }

    #[test]
    fn one_saved_icon_applies_to_the_launcher_and_media_aliases() {
        use glass_ui::view::{Paint, Rect, View};
        let mut desktop = super::super::Desktop::new();
        desktop.apps = vec!["Mozilla Firefox".to_owned()].into();
        let image: Arc<[u8]> = Arc::from([1, 2, 3]);
        desktop
            .custom_icons
            .insert("Mozilla Firefox".into(), image.clone());
        let mut v = View::new(120., 40., (-1., -1.), false);
        for (i, name) in [
            "Mozilla Firefox",
            "Firefox.exe",
            "Mozilla.Firefox_n80bbvh6b1yt2!App",
        ]
        .into_iter()
        .enumerate()
        {
            let key = glass_platform::catalog::display_name(name).unwrap();
            let art = IconSource::for_window(-1, 70 + i as isize);
            v.app_icon(Rect::new(i as f32 * 40., 0., 32., 32.), art, key);
        }
        desktop.replace_icons(&mut v);
        assert_eq!(v.layers[0].items.len(), 3);
        assert!(
            v.layers[0].items.iter().all(
                |item| matches!(&item.paint, Paint::CustomIcon(name, bytes) if !name.is_empty() && Arc::ptr_eq(bytes, &image))
            )
        );
    }

    #[test]
    fn lookup_agrees_with_catalogue_order_through_unsorted_additions() {
        let names = ["A", "Editor", "editor", "Zeta", "Ä", "Alpha", "a", "ä"];
        for end in 0..=names.len() {
            let apps = AppNames::from(
                names[..end]
                    .iter()
                    .map(|s| s.to_string())
                    .collect::<Vec<_>>(),
            );
            for term in names.into_iter().chain(["EDITOR", "missing"]) {
                let expected = apps
                    .iter()
                    .enumerate()
                    .filter_map(|(i, s)| s.eq_ignore_ascii_case(term).then_some(i))
                    .collect::<Vec<_>>();
                assert_eq!(apps.position(term), expected.first().copied());
                assert_eq!(
                    apps.unique(term),
                    expected.first().copied().filter(|_| expected.len() == 1)
                );
                assert_eq!(apps.exact(term), apps.iter().position(|s| s == term));
            }
        }
    }
}
