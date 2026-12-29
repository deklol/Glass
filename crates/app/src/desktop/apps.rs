//! Keep catalogue indices stable across refreshes, badges and user-added apps.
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
}

#[cfg(test)]
mod tests {
    use super::*;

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
