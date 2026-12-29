//! Parse RSS and Atom as inert data. Only the explicit refresh worker may
//! resolve and fetch the candidate addresses collected here.
use super::calendar::Date;
use quick_xml::{
    Reader,
    escape::resolve_xml_entity,
    events::{BytesStart, Event},
};
use std::sync::Arc;

pub(super) const MAX_BYTES: usize = 3_000_000;

#[derive(Default)]
pub(super) struct Feed {
    pub label: String,
    pub items: Vec<Entry>,
}

#[derive(Default)]
pub(super) struct Entry {
    pub title: String,
    pub date: String,
    pub published: String,
    pub epoch: Option<u64>,
    pub photo: Option<Arc<[u8]>>,
    pub links: [String; 3],
    pub pictures: Vec<(usize, String)>,
    atom: bool,
    photo_rank: Option<usize>,
    date_rank: Option<u8>,
}

#[derive(Clone, Copy)]
enum Field {
    Label,
    Title,
    Date(u8),
    Link,
    Guid,
}

pub(super) fn date(value: &str) -> Option<Date> {
    let value = value.trim();
    if let Some(date) = value.get(..10).and_then(Date::parse) {
        return Some(date);
    }
    let mut parts = value
        .split_once(',')
        .map_or(value, |(_, rest)| rest)
        .split_whitespace();
    let day = parts.next()?.parse().ok()?;
    let month = parts.next()?;
    let year = parts.next()?.parse().ok()?;
    let month = (1..=12).find(|&m| {
        Date::new(year, m, 1).is_some_and(|d| d.month_name()[..3].eq_ignore_ascii_case(month))
    })?;
    Date::new(year, month, day)
}

pub(super) fn published(value: &str) -> String {
    let Some(day) = date(value) else {
        return String::new();
    };
    let mut result = format!("{} {}", day.short(), day.year);
    let time = value
        .split(['T', ' '])
        .find(|s| s.as_bytes().get(2) == Some(&b':'));
    if let Some(time) = time.and_then(|text| text.get(..5))
        && let Some((h, m)) = time.split_once(':')
        && h.parse::<u8>().is_ok_and(|n| n < 24)
        && m.parse::<u8>().is_ok_and(|n| n < 60)
    {
        result.push_str(" · ");
        result.push_str(time);
        if value.ends_with(['Z', 'z']) || value.ends_with("GMT") || value.ends_with("+00:00") {
            result.push_str(" UTC");
        } else {
            result.push_str(" publisher time");
        }
    }
    result
}

/// Convert ISO and RFC feed times only when a timezone or an explicit UTC
/// field is present. A date without a clock stays on the publisher's day.
pub(super) fn timestamp(value: &str, assume_utc: bool) -> Option<u64> {
    let day = date(value)?;
    let raw = value.get(value.find(':')?.checked_sub(2)?..)?.trim_end();
    let digits = |text: &str, limit| {
        text.get(..2)?
            .parse::<i64>()
            .ok()
            .filter(|v| (0..limit).contains(v))
    };
    let hour = digits(raw, 24)?;
    let minute = digits(raw.get(3..)?, 60)?;
    let mut zone = raw.get(5..)?;
    let mut second = 0;
    if let Some(rest) = zone.strip_prefix(':') {
        second = digits(rest, 60)?;
        zone = rest.get(2..)?;
        if let Some(fraction) = zone.strip_prefix('.') {
            zone = fraction.trim_start_matches(|c: char| c.is_ascii_digit());
        }
    }
    let offset = match zone.trim() {
        "Z" | "z" | "UTC" | "GMT" => 0,
        "" if assume_utc => 0,
        zone if zone.starts_with(['+', '-']) => {
            let h = digits(zone.get(1..)?, 24)?;
            let minutes = zone.get(3..)?;
            let minutes = minutes.strip_prefix(':').unwrap_or(minutes);
            if minutes.len() != 2 {
                return None;
            }
            let offset = h * 3600 + digits(minutes, 60)? * 60;
            if zone.starts_with('-') {
                -offset
            } else {
                offset
            }
        }
        _ => return None,
    };
    (i64::from(day.epoch_days()) * 86_400 + hour * 3600 + minute * 60 + second - offset)
        .try_into()
        .ok()
}

pub(super) fn local_stamp(seconds: u64) -> Option<(String, String)> {
    let local = glass_platform::sources::at_local_time(seconds)?;
    let day = Date::new(local.year, local.month, local.day)?.short();
    let stamp = format!(
        "{day} {} · {:02}:{:02}",
        local.year, local.hour, local.minute
    );
    Some((day, stamp))
}

pub(super) fn label(text: &str, limit: usize) -> String {
    let mut inside = false;
    let stripped = text
        .chars()
        .filter(|&c| match c {
            '<' => {
                inside = true;
                false
            }
            '>' => {
                inside = false;
                false
            }
            _ => !inside && (!c.is_control() || c.is_whitespace()),
        })
        .take(1024)
        .collect::<String>();
    let mut parts = stripped.split('&');
    let mut decoded = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        if let Some((name, rest)) = part.split_once(';')
            && let Some(c) = entity(name)
        {
            decoded.push(c);
            decoded.push_str(rest);
        } else {
            decoded.push('&');
            decoded.push_str(part);
        }
    }
    decoded
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(limit)
        .collect()
}

fn entity(name: &str) -> Option<char> {
    match name {
        "nbsp" => Some(' '),
        "rsquo" => Some('’'),
        _ if let Some(digits) = name.strip_prefix('#') => {
            if digits.len() > 6 || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            char::from_u32(digits.parse().ok()?).filter(|c| !c.is_control())
        }
        _ => resolve_xml_entity(name)?.chars().next(),
    }
}

impl Entry {
    // Record references without resolving hosts, evaluating markup or reading files.
    fn media(&mut self, tag: &BytesStart<'_>, name: &[u8]) {
        let rank = match name {
            b"content" => 0,
            b"thumbnail" => 1,
            b"enclosure" => 2,
            b"image" => 3,
            b"link" => 4,
            b"img" => 5,
            _ => return,
        };
        if self.photo_rank.is_some_and(|current| current <= rank) {
            return;
        }
        let mut enclosure = name != b"link";
        let mut addresses = [const { None }; 4];
        for attr in tag.attributes().flatten() {
            let Ok(value) = std::str::from_utf8(&attr.value) else {
                continue;
            };
            match attr.key.local_name().as_ref() {
                b"width" | b"height" if value.parse::<u32>().is_ok_and(|px| px < 48) => return,
                b"type" | b"medium"
                    if !value.is_empty()
                        && !value
                            .split('/')
                            .next()
                            .is_some_and(|s| s.eq_ignore_ascii_case("image")) =>
                {
                    return;
                }
                b"rel" if value == "enclosure" => enclosure = true,
                b"url" => addresses[0] = Some(attr.value),
                b"href" => addresses[1] = Some(attr.value),
                b"data-src" => addresses[2] = Some(attr.value),
                b"src" => addresses[3] = Some(attr.value),
                _ => {}
            }
        }
        if !enclosure {
            return;
        }
        for bytes in addresses.into_iter().flatten() {
            let Ok(address) = std::str::from_utf8(&bytes) else {
                continue;
            };
            if let Some(image) = super::paper::embedded_photo(address) {
                self.photo_rank = Some(rank);
                self.photo = Some(image);
                return;
            }
            if address.len() <= 2048 && self.pictures.len() < 20 {
                self.pictures.push((rank, address.to_owned()));
            }
        }
    }

    fn markup(&mut self, markup: &str, rank: usize) {
        if self.photo.is_some() {
            return;
        }
        for url in image_candidates(markup, false) {
            if let Some(image) = super::paper::embedded_photo(&url) {
                self.photo = Some(image);
                self.photo_rank = Some(rank);
                break;
            } else if self.pictures.len() < 20 {
                self.pictures.push((rank, url));
            }
        }
    }
}

/// Inspect tag attributes without constructing a document or evaluating scripts.
pub(super) fn image_candidates(markup: &str, metadata: bool) -> impl Iterator<Item = String> + '_ {
    let name = if metadata { "meta" } else { "img" };
    markup
        .split('<')
        .skip(1)
        .filter_map(move |part| {
            if !part.get(..name.len())?.eq_ignore_ascii_case(name)
                || !part.as_bytes().get(name.len())?.is_ascii_whitespace()
            {
                return None;
            }
            let (tag, _) = part.split_once('>')?;
            if tag.len() > 4096 + name.len() {
                return None;
            }
            let tag = BytesStart::from_content(tag.trim_end_matches('/'), name.len());
            let attr = |key: &str| {
                tag.html_attributes().take(64).flatten().find_map(|a| {
                    if !a.key.as_ref().eq_ignore_ascii_case(key.as_bytes()) {
                        return None;
                    }
                    Some(
                        std::str::from_utf8(&a.value)
                            .ok()?
                            .trim()
                            .replace("&amp;", "&"),
                    )
                })
            };
            let value = if metadata {
                let kind = attr("property")
                    .or_else(|| attr("name"))?
                    .to_ascii_lowercase();
                if !matches!(
                    kind.as_str(),
                    "og:image" | "og:image:secure_url" | "twitter:image" | "twitter:image:src"
                ) {
                    return None;
                }
                attr("content")?
            } else {
                if ["width", "height"].into_iter().any(|k| {
                    attr(k)
                        .and_then(|s| s.parse::<u32>().ok())
                        .is_some_and(|v| v < 48)
                }) {
                    return None;
                }
                ["data-src", "src"]
                    .into_iter()
                    .find_map(|key| attr(key).filter(|v| !v.is_empty()))
                    .or_else(|| {
                        let set = attr("srcset")?;
                        Some(
                            set.split(',')
                                .next()?
                                .split_ascii_whitespace()
                                .next()?
                                .to_owned(),
                        )
                    })?
            };
            (!value.is_empty() && value.len() <= 2048).then_some(value)
        })
        .take(12)
}

pub(super) fn parse(bytes: &[u8]) -> Result<Feed, String> {
    parse_limit(bytes, 12)
}

// A mixed document can place Atom entries before its RSS items. Reserve
// places for RSS first without decoding additional story data.
fn atom_budget(input: &str, limit: usize) -> usize {
    if !input.contains("item") || !input.contains("entry") {
        return limit;
    }
    let mut tags = Reader::from_str(input);
    let mut remaining = limit;
    while remaining > 0 {
        match tags.read_event() {
            Ok(Event::Start(tag) | Event::Empty(tag)) if tag.local_name().as_ref() == b"item" => {
                remaining -= 1
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    remaining
}

pub(super) fn parse_limit(bytes: &[u8], limit: usize) -> Result<Feed, String> {
    if bytes.len() > MAX_BYTES {
        return Err("RSS or Atom files must be 3 MB or smaller.".into());
    }
    let input = std::str::from_utf8(bytes).map_err(|_| "Choose a UTF-8 RSS or Atom file.")?;
    let mut reader = Reader::from_str(input);
    reader.config_mut().expand_empty_elements = true;
    let mut depth = 0usize;
    let mut root = false;
    let mut budget = [limit, atom_budget(input, limit)];
    let mut include = true;
    let mut item_depth = None;
    let mut markup_depth = None;
    let mut markup = String::new();
    let mut entry = Entry::default();
    let mut feed = Feed::default();
    let mut field = None;
    let mut text = String::new();
    loop {
        let event = reader
            .read_event()
            .map_err(|e| format!("Invalid feed XML · {e}"))?;
        match event {
            Event::Start(tag) => {
                depth += 1;
                if depth > 64 {
                    return Err("This feed is nested too deeply.".into());
                }
                if tag
                    .attributes()
                    .take(129)
                    .enumerate()
                    .any(|(i, a)| i == 128 || a.is_err())
                {
                    return Err("Invalid feed attributes.".into());
                }
                let name = tag.local_name();
                let name = name.as_ref();
                if depth == 1 {
                    if root || !matches!(name, b"rss" | b"feed" | b"RDF") {
                        return Err("Choose an RSS or Atom document.".into());
                    }
                    root = true;
                }
                if matches!(name, b"item" | b"entry") && item_depth.is_none() {
                    item_depth = Some(depth);
                    entry = Entry {
                        atom: name == b"entry",
                        ..Entry::default()
                    };
                    let left = &mut budget[usize::from(entry.atom)];
                    include = *left > 0;
                    *left = left.saturating_sub(1);
                } else if field.is_none() && include {
                    if item_depth.is_some() {
                        entry.media(&tag, name);
                        if markup_depth.is_none()
                            && matches!(name, b"encoded" | b"content" | b"description")
                        {
                            let rank = match name {
                                b"encoded" => 6,
                                b"content" => 7,
                                _ => 8,
                            };
                            markup_depth = Some((depth, rank));
                            markup.clear();
                        }
                    }
                    let selected = match item_depth {
                        Some(start) if start + 1 == depth => match name {
                            b"title" if entry.title.is_empty() => Some(Field::Title),
                            b"guid" => Some(Field::Guid),
                            b"link" if entry.links[..2].iter().all(String::is_empty) => {
                                let attr = |key: &[u8]| {
                                    tag.attributes().flatten().find_map(|a| {
                                        if a.key.as_ref() != key || a.value.len() > 2048 {
                                            return None;
                                        }
                                        Some(
                                            std::str::from_utf8(&a.value)
                                                .ok()?
                                                .replace("&amp;", "&"),
                                        )
                                    })
                                };
                                if attr(b"rel").is_none_or(|rel| rel == "alternate") {
                                    entry.links[0] = attr(b"href").unwrap_or_default();
                                    Some(Field::Link)
                                } else {
                                    None
                                }
                            }
                            b"pubDate" => Some(Field::Date(0)),
                            b"published" => Some(Field::Date(1)),
                            b"updated" => Some(Field::Date(2)),
                            b"date" => Some(Field::Date(3)),
                            _ => None,
                        },
                        None if name == b"title" && depth <= 3 && feed.label.is_empty() => {
                            Some(Field::Label)
                        }
                        _ => None,
                    };
                    if let Some(key) = selected {
                        field = Some((depth, key));
                        text.clear();
                    }
                }
            }
            Event::Text(t) => {
                if depth == 0 && !t.as_ref().iter().all(u8::is_ascii_whitespace) {
                    return Err("Text outside the feed document.".into());
                }
                let decoded = t.decode().map_err(|_| "Unreadable feed text.")?;
                if markup_depth.is_some() && markup.len() < 65_536 {
                    markup.extend(decoded.chars().take(65_536 - markup.len()));
                }
                if field.is_some() && text.len() < 4096 {
                    text.extend(decoded.chars().take(2049));
                }
            }
            Event::CData(t) => {
                if depth == 0 {
                    return Err("CDATA outside the feed document.".into());
                }
                let decoded = t.decode().map_err(|_| "Unreadable feed text.")?;
                if markup_depth.is_some() && markup.len() < 65_536 {
                    markup.extend(decoded.chars().take(65_536 - markup.len()));
                }
                if field.is_some() && text.len() < 4096 {
                    text.extend(decoded.chars().take(2049));
                }
            }
            Event::GeneralRef(entity) => {
                let resolved = entity
                    .resolve_char_ref()
                    .map_err(|_| "Invalid character reference.")?;
                let value = match resolved {
                    Some(c) => c,
                    None => {
                        let name = entity.decode().map_err(|_| "Invalid entity reference.")?;
                        resolve_xml_entity(&name)
                            .and_then(|s| s.chars().next())
                            .ok_or("Unsupported XML entity.")?
                    }
                };
                if field.is_some() && text.len() < 4096 {
                    text.push(value);
                }
                if markup_depth.is_some() && markup.len() < 65_536 {
                    markup.push(value);
                }
            }
            Event::End(_) => {
                if let Some((start, rank)) = markup_depth
                    && depth == start
                {
                    entry.markup(&markup, rank);
                    markup_depth = None;
                }
                if let Some((start, key)) = field
                    && depth == start
                {
                    match key {
                        Field::Label => feed.label = label(&text, 25),
                        Field::Title => entry.title = label(&text, 210),
                        Field::Link if text.len() <= 2048 => {
                            entry.links[1] = text.trim().to_owned()
                        }
                        Field::Guid if text.len() <= 2048 => {
                            entry.links[2] = text.trim().to_owned()
                        }
                        Field::Link | Field::Guid => {}
                        Field::Date(rank) => {
                            if entry.date_rank.is_none_or(|old| rank < old)
                                && let Some(day) = date(&text)
                            {
                                entry.date = day.short();
                                entry.published = published(&text);
                                entry.epoch = timestamp(&text, false);
                                entry.date_rank = Some(rank);
                            }
                        }
                    }
                    field = None;
                }
                if item_depth == Some(depth) {
                    if include && !entry.title.is_empty() {
                        entry.pictures.sort_by_key(|(rank, _)| *rank);
                        feed.items.push(std::mem::take(&mut entry));
                    }
                    item_depth = None;
                    include = true;
                }
                depth = depth.checked_sub(1).ok_or("Unexpected closing tag.")?;
            }
            Event::DocType(_) => {
                return Err("Feeds with document type declarations are unsupported.".into());
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if depth != 0 || feed.items.is_empty() {
        return Err("No complete stories in this feed.".into());
    }
    feed.items.sort_by_key(|entry| entry.atom);
    Ok(feed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publisher_times_convert_only_when_the_zone_is_known() {
        assert_eq!(timestamp("1970-01-01T00:00:00Z", false), Some(0));
        assert_eq!(timestamp("Thu, 1 Jan 1970 02:00:00 +0200", false), Some(0));
        assert_eq!(timestamp("1969-12-31T23:01:12.0-01:00", false), Some(72));
        assert_eq!(timestamp("2000-02-29 00:00:00", true), Some(951_782_400));
        assert_eq!(timestamp("2000-02-29 00:00:00", false), None);
        assert_eq!(timestamp("2000-02-29T18:00:00+26:00", false), None);
        assert_eq!(
            published("2000-02-29 01:02:03"),
            "29 Feb 2000 · 01:02 publisher time"
        );
    }

    #[test]
    fn reads_local_feed_titles_without_following_links() {
        let rss = br#"<rss><channel><title>Local &amp; saved</title><item>
          <title><![CDATA[<b>Headline</b>]]></title><pubDate>Fri, 25 Dec 2026 15:00:00 GMT</pubDate>
          <link>https://example.invalid/</link></item></channel></rss>"#;
        let feed = parse(rss).unwrap();
        assert_eq!(feed.label, "Local & saved");
        assert_eq!(feed.items[0].title, "Headline");
        assert_eq!(feed.items[0].date, "25 Dec");
        let atom = br#"<a:feed xmlns:a="urn:atom"><a:entry><a:title>A &#38; B</a:title>
          <a:updated>2026-01-10T01:00:00Z</a:updated></a:entry></a:feed>"#;
        let feed = parse(atom).unwrap();
        assert_eq!(feed.items[0].title, "A & B");
        assert_eq!(feed.items[0].date, "10 Jan");
    }

    #[test]
    fn embedded_media_is_bounded_and_feed_dates_use_publisher_priority() {
        let xml = br#"<feed><entry><title><![CDATA[<b>Some&nbsp;news</b>]]></title>
            <updated>2027-03-04</updated><published>2027-02-01T05:37:00Z</published>
            <thumbnail width="12" url="data:image/png;base64,iVBORw0KGgo="/>
            <enclosure type="audio/mp3" url="data:image/png;base64,iVBORw0KGgo="/>
            <description><![CDATA[<img src="data:image/jpeg;base64,/9j/">]]></description>
            </entry><entry><title>Other</title><img src="file:///ignored"/></entry></feed>"#;
        let feed = parse(xml).unwrap();
        assert_eq!(feed.items[0].title, "Some news");
        assert_eq!(feed.items[0].published, "1 Feb 2027 · 05:37 UTC");
        assert_eq!(feed.items[0].photo.as_deref(), Some(&b"\xff\xd8\xff"[..]));
        assert!(feed.items[1].photo.is_none());
    }

    #[test]
    fn mixed_feed_reserves_the_first_slots_for_rss_even_when_atom_comes_first() {
        let input = format!(
            "<feed>{}<item><title>RSS</title></item></feed>",
            "<entry><title>Atom</title></entry>".repeat(12)
        );
        let feed = parse_limit(input.as_bytes(), 4).unwrap();
        assert_eq!(feed.items.len(), 4);
        assert_eq!(feed.items[0].title, "RSS");
        assert!(feed.items[1..].iter().all(|entry| entry.atom));
    }

    #[test]
    fn labels_and_lazy_images_can_mix_encodings_and_fallbacks() {
        assert_eq!(
            label("Team&rsquo;s &amp; &#169; &unknown;", 100),
            "Team’s & © &unknown;"
        );
        let html = r#"<img data-src="" src="a.jpg"><img srcset="b.jpg,c.jpg 2x">"#;
        assert_eq!(
            image_candidates(html, false).collect::<Vec<_>>(),
            ["a.jpg", "b.jpg"]
        );
    }

    #[test]
    fn rejects_declarations_invalid_entities_and_truncated_xml() {
        for text in [
            "<!DOCTYPE rss><rss><item><title>x</title></item></rss>",
            "<rss><item><title>&unknown;</title></item></rss>",
            "<rss><item><title>x</title></item>",
            "<rss><item><title>x</item></rss>",
            "<html><item><title>x</title></item></html>",
        ] {
            assert!(parse(text.as_bytes()).is_err());
        }
    }
}
