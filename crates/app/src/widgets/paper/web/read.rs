//! Publisher formats stay on the worker. No document is attached to a browser.
use super::*;
use glass_platform::public_web::{Kind, check_destination, get};
use std::fmt::Write;

const ORIGINALS: [&str; LOCAL] = [
    "https://feeds.bbci.co.uk/news/uk/rss.xml",
    "https://chelsea.news/wp-json/wp/v2/posts?per_page=4&_embed=wp:featuredmedia",
    "https://www.wrestlezone.com/wp-json/wp/v2/posts?per_page=4&_embed=wp:featuredmedia",
    "https://feeds.bbci.co.uk/news/technology/rss.xml",
];
const PUBLISHERS: [&str; LOCAL] = ["bbc.co.uk", "chelsea.news", "wrestlezone.com", "bbc.co.uk"];
const TEAMS: &str = "https://site.web.api.espn.com/apis/site/v2/sports/soccer/eng.1/teams";
const HOLIDAYS: &str = "https://www.gov.uk/bank-holidays.json";
const BAD_DATA: &str = "Publisher returned incomplete data.";
const EMPTY: &str = "No readable stories with public HTTPS links.";

pub(super) fn checked(raw: &str) -> Option<PublicUrl> {
    let url = PublicUrl::parse(raw.trim())?;
    for query in url.as_str().split(['?', '#', '&', ';']).skip(1) {
        let key = query.split('=').next()?.to_ascii_lowercase();
        if [
            "secret",
            "token",
            "password",
            "signature",
            "auth",
            "apikey",
            "api_key",
            "session",
        ]
        .iter()
        .any(|s| key.contains(s))
        {
            return None;
        }
    }
    Some(url)
}

fn allowed(url: &PublicUrl, host: &str) -> bool {
    url.host() == host
        || url
            .host()
            .strip_suffix(host)
            .is_some_and(|p| p.ends_with('.'))
}

pub(in crate::widgets::paper) fn article(
    raw: &str,
    index: usize,
    custom: bool,
) -> Option<PublicUrl> {
    let url = checked(raw)?;
    (custom
        || PUBLISHERS
            .get(index)
            .is_some_and(|host| allowed(&url, host) || allowed(&url, "bbc.com")))
    .then_some(url)
}

pub(super) fn sport(raw: &str) -> Option<PublicUrl> {
    checked(raw).filter(|url| allowed(url, "espn.co.uk") || allowed(url, "espn.com"))
}

fn relative(base: &PublicUrl, value: &str) -> Option<PublicUrl> {
    let value = value.trim();
    if value.is_empty() || value.starts_with('#') {
        return None;
    }
    checked(base.resolve(value)?.as_str())
}

fn image_address(base: &PublicUrl, raw: &str) -> Option<String> {
    let url = relative(base, raw)?;
    let path = url.as_str().split(['?', '#']).next()?.to_ascii_lowercase();
    if [".mp3", ".mp4", ".m4a", ".webm", ".ogg"]
        .iter()
        .any(|ext| path.ends_with(ext))
    {
        return None;
    }
    Some(url.as_str().to_owned())
}

fn relay_address(source: &PublicUrl) -> Option<PublicUrl> {
    let mut out = "https://api.rss2json.com/v1/api.json?rss_url=".to_owned();
    for byte in source.as_str().split('#').next()?.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            write!(&mut out, "%{byte:02X}").ok()?;
        }
    }
    PublicUrl::parse(&out)
}

fn xml(source: &PublicUrl, bytes: &[u8], limit: usize) -> Result<(String, Vec<Story>), String> {
    let feed = feed::parse_limit(bytes, limit)?;
    let stories = feed
        .items
        .into_iter()
        .filter_map(|item| {
            let url = item
                .links
                .iter()
                .find_map(|value| relative(source, value))?;
            let photo_url = item
                .pictures
                .into_iter()
                .find_map(|(_, value)| image_address(&url, &value))
                .unwrap_or_default();
            let (date, published) = item
                .epoch
                .and_then(feed::local_stamp)
                .unwrap_or((item.date, item.published));
            Some(Story {
                title: item.title,
                date,
                published,
                url: url.as_str().to_owned(),
                photo: item.photo,
                remote_photo: false,
                photo_url,
                photo_fallback: None,
            })
        })
        .take(6)
        .collect::<Vec<_>>();
    if stories.is_empty() {
        return Err(EMPTY.into());
    }
    Ok((feed.label, stories))
}

fn story_list(source: &PublicUrl, value: &Value, original: Option<usize>) -> Vec<Story> {
    let Some(items) = value["items"].as_array().or_else(|| value.as_array()) else {
        return vec![];
    };
    items
        .iter()
        .take(if original.is_some() { 4 } else { 12 })
        .filter_map(|item| {
            let mut story = story(item)?;
            let url = relative(source, item["link"].as_str()?)?;
            if let Some(index) = original
                && (story.date.is_empty() || article(url.as_str(), index, false).is_none())
            {
                return None;
            }
            let featured = &item["_embedded"]["wp:featuredmedia"][0];
            let enc = &item["enclosure"];
            let image = enc["type"].as_str().is_some_and(|s| s.starts_with("image"));
            let mut candidates = [
                &item["thumbnail"],
                &featured["media_details"]["sizes"]["medium_large"]["source_url"],
                &featured["media_details"]["sizes"]["medium"]["source_url"],
                &featured["source_url"],
                &enc["thumbnail"],
                if image { &enc["link"] } else { &Value::Null },
            ]
            .into_iter()
            .filter_map(Value::as_str)
            .filter_map(|s| image_address(&url, s));
            story.photo_url = candidates
                .next()
                .or_else(|| {
                    [&item["content"], &item["description"]]
                        .into_iter()
                        .filter_map(Value::as_str)
                        .flat_map(|s| feed::image_candidates(s, false))
                        .find_map(|s| image_address(&url, &s))
                })
                .unwrap_or_default();
            if original.is_some() {
                story.photo_fallback = candidates
                    .find(|s| *s != story.photo_url)
                    .map(String::into_boxed_str);
            }
            story.url = url.as_str().to_owned();
            Some(story)
        })
        .take(6)
        .collect()
}

fn json(url: &PublicUrl, kind: Kind, cancel: &AtomicBool) -> Result<Value, String> {
    let bytes = get(url, kind, cancel)?;
    serde_json::from_slice(&bytes).map_err(|_| BAD_DATA.to_owned())
}

fn load_feed(config: &Config, cancel: &AtomicBool) -> Result<(String, Vec<Story>), String> {
    let source = checked(&config.url).ok_or(INVALID_URL)?;
    let direct = get(&source, Kind::Feed, cancel).and_then(|bytes| xml(&source, &bytes, 12));
    match direct {
        Ok(result) => Ok(result),
        Err(_) if config.relay && !cancel.load(Ordering::Acquire) => {
            check_destination(&source, cancel)?;
            let relay = relay_address(&source).ok_or("The feed address is too long to relay.")?;
            let data = json(&relay, Kind::Feed, cancel)?;
            let stories = story_list(&source, &data, None);
            if stories.is_empty() {
                return Err(EMPTY.into());
            }
            Ok((
                feed::label(data["feed"]["title"].as_str().unwrap_or_default(), 25),
                stories,
            ))
        }
        Err(message) => Err(message),
    }
}

fn original(index: usize, cancel: &AtomicBool) -> Result<(String, Vec<Story>), String> {
    let source = checked(ORIGINALS[index]).ok_or(INVALID_URL)?;
    // Native clients can use the two BBC sources directly, without a third-party relay.
    let stories = if matches!(index, 0 | 3) {
        let bytes = get(&source, Kind::Feed, cancel)?;
        xml(&source, &bytes, 4)?
            .1
            .into_iter()
            .take(4)
            .filter(|item| !item.date.is_empty() && article(&item.url, index, false).is_some())
            .collect()
    } else {
        story_list(&source, &json(&source, Kind::Data, cancel)?, Some(index))
    };
    if stories.is_empty() {
        return Err(EMPTY.into());
    }
    Ok((SECTIONS[index].1.to_owned(), stories))
}

fn picture(bytes: Vec<u8>) -> Option<Arc<[u8]>> {
    if !(24..=480_000).contains(&bytes.len()) {
        return None;
    }
    let valid = bytes.starts_with(b"\xff\xd8\xff")
        || bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP"
        || &bytes[4..12] == b"ftypavif";
    valid.then(|| Arc::from(bytes))
}

fn reuse_artwork(item: &mut Story, embedded: &[Story]) {
    if item.photo.is_none()
        && let Some(previous) = embedded.iter().find(|old| {
            !old.remote_photo
                && old.title == item.title
                && (old.url.is_empty() || old.url == item.url)
        })
    {
        item.photo.clone_from(&previous.photo);
    }
}

fn large_bbc_picture(url: &PublicUrl) -> Option<PublicUrl> {
    let suffix = url
        .as_str()
        .strip_prefix("https://ichef.bbci.co.uk/ace/standard/240/")?;
    checked(&format!(
        "https://ichef.bbci.co.uk/ace/standard/800/{suffix}"
    ))
}

fn pictures(items: &mut [Story], metadata: bool, cancel: &AtomicBool, budget: &AtomicUsize) {
    let reserve = |bytes: usize| {
        budget
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |left| {
                left.checked_sub(bytes)
            })
            .is_ok()
    };
    for item in items {
        let fallback = item.photo_fallback.take();
        if let Some(embedded) = &item.photo {
            if !reserve(embedded.len()) {
                item.photo = None;
            }
            continue;
        }
        if cancel.load(Ordering::Acquire) || budget.load(Ordering::Relaxed) == 0 {
            continue;
        }
        if item.photo_url.is_empty()
            && metadata
            && let Some(url) = checked(&item.url)
            && let Ok(bytes) = get(&url, Kind::Article, cancel)
        {
            let html = String::from_utf8_lossy(&bytes);
            item.photo_url = feed::image_candidates(&html, true)
                .find_map(|s| image_address(&url, &s))
                .unwrap_or_default();
        }
        let Some(candidate) = checked(&item.photo_url) else {
            continue;
        };
        let smaller = fallback
            .as_deref()
            .and_then(checked)
            .filter(|url| url.host() == candidate.host());
        for url in large_bbc_picture(&candidate)
            .into_iter()
            .chain([candidate])
            .chain(smaller)
        {
            if cancel.load(Ordering::Acquire) {
                return;
            }
            if let Ok(bytes) = get(&url, Kind::Image, cancel)
                && let Some(image) = picture(bytes)
                && glass_platform::files::readable_picture(&image)
                && reserve(image.len())
            {
                item.photo = Some(image);
                item.remote_photo = true;
                break;
            }
        }
    }
}

fn results(input: &Value) -> Option<Vec<Fixture>> {
    let matches = input["events"]
        .as_array()?
        .iter()
        .filter_map(|event| {
            let contest = &event["competitions"][0];
            contest["status"]["type"]["completed"]
                .as_bool()?
                .then_some((event, contest))
        })
        .take(5)
        .map(|(event, contest)| {
            let [home, away] = contest["competitors"].as_array()?.as_slice() else {
                return None;
            };
            let team = |c: &Value| {
                let name = plain(c["team"]["shortDisplayName"].as_str()?, 40);
                let score = plain(c["score"]["displayValue"].as_str()?, 12);
                (!name.is_empty() && !score.is_empty()).then_some((name, score))
            };
            let (home, h) = team(home)?;
            let (away, a) = team(away)?;
            Some(Fixture {
                home,
                away,
                goals: format!("{h} – {a}"),
                date: short_date(&event["date"]),
                link: score_link(&event["links"][0]["href"]),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    (!matches.is_empty()).then_some(matches)
}

fn holidays(input: &Value) -> Option<Holidays> {
    let mut dates = Holidays::default();
    for (i, region) in ["england-and-wales", "scotland", "northern-ireland"]
        .into_iter()
        .enumerate()
    {
        let rows = input[region]["events"].as_array()?;
        if rows.is_empty() || rows.len() > 192 {
            return None;
        }
        for event in rows {
            let date = Date::parse(event["date"].as_str()?)?;
            let mut title = feed::label(event["title"].as_str()?, 128);
            if title.is_empty() {
                return None;
            }
            if event["notes"].as_str().is_some_and(|s| !s.is_empty()) {
                title.push_str(" (substitute)");
            }
            dates[i].insert(date.key(), title);
        }
    }
    Some(dates)
}

pub(super) fn fetch(
    topic: Topic,
    ticket: &Cancellation,
    budget: &AtomicUsize,
) -> Result<Data, String> {
    let cancel = &ticket.feed;
    let data = |raw: &str| json(&checked(raw).ok_or(INVALID_URL)?, Kind::Data, cancel);
    match topic {
        Topic::News(i, config, mut previous) => {
            let (mut publisher, mut stories) = match &config {
                Some(config) => load_feed(config, cancel)?,
                None => match original(i, cancel) {
                    Ok(edition) => edition,
                    Err(error) => {
                        // An unavailable publisher can still have a working image CDN.
                        // Only retry missing, previously approved public image URLs.
                        previous.retain(|s| s.photo.is_none() && !s.photo_url.is_empty());
                        pictures(&mut previous, false, &ticket.photos, budget);
                        if previous.iter().any(|s| s.remote_photo) {
                            return Ok(Data::SavedPhotos(i, previous));
                        }
                        return Err(error);
                    }
                },
            };
            if publisher.is_empty()
                && let Some(ref c) = config
            {
                publisher = checked(&c.url)
                    .ok_or(INVALID_URL)?
                    .host()
                    .chars()
                    .take(25)
                    .collect();
            }
            for item in &mut stories {
                if cancel.load(Ordering::Acquire) {
                    return Err(CANCELLED.into());
                }
                item.validate_picture();
                reuse_artwork(item, &previous);
            }
            pictures(
                &mut stories,
                config.as_ref().is_some_and(|c| c.metadata),
                &ticket.photos,
                budget,
            );
            Ok(Data::News(
                i,
                Section {
                    publisher,
                    config,
                    stories,
                    at: now(),
                },
            ))
        }
        Topic::Scores(id) => results(&data(&format!("{TEAMS}/{id}/schedule"))?)
            .map(Data::Scores)
            .ok_or_else(|| BAD_DATA.into()),
        Topic::Markets(index) => {
            let currency = CURRENCIES[index as usize].to_ascii_lowercase();
            let assets = ASSETS.map(|(id, _)| id).join(",");
            let url = format!(
                "https://api.coingecko.com/api/v3/simple/price?ids={assets}&vs_currencies={currency}&include_24hr_change=true&include_last_updated_at=true"
            );
            quotes(&data(&url)?, index)
                .map(Data::Markets)
                .ok_or_else(|| BAD_DATA.into())
        }
        Topic::Holidays => holidays(&data(HOLIDAYS)?)
            .map(Data::Holidays)
            .ok_or_else(|| BAD_DATA.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn bounds_destinations_by_publisher_and_never_relays_credential_fields() {
        assert!(article("https://news.bbc.co.uk/top", 0, false).is_some());
        assert!(article("https://www.bbc.com/a", 3, false).is_some());
        assert!(article("https://bbc.co.uk.other.org/", 0, false).is_none());
        assert!(article("https://notbbc.co.uk/", 0, false).is_none());
        assert!(article("https://www.wrestlezone.com/", 1, false).is_none());
        assert!(article("https://example.org/a", LOCAL, true).is_some());
        assert!(article("https://localhost/a", LOCAL, true).is_none());
        assert!(sport("https://www.espn.co.uk/foo").is_some());
        assert!(sport("https://notespn.com/foo").is_none());
        for input in [
            "file:///x",
            "https://user@example.org/",
            "https://example.org/?access_token=x",
            "https://example.org/?%61pi_key=x",
            "https://example.org/?privateSignature=x",
        ] {
            assert!(checked(input).is_none());
        }
        let url = checked("https://example.org/feed?a=1&b=2").unwrap();
        let relay = relay_address(&url).unwrap();
        assert_eq!(relay.host(), "api.rss2json.com");
        assert!(relay.as_str().ends_with("feed%3Fa%3D1%26b%3D2"));
    }

    #[test]
    fn resolves_media_by_priority_and_preserves_undated_entries() {
        let base = checked("https://example.org/feeds/index.xml").unwrap();
        let input = br#"<feed><title>Daily</title>
          <entry><title>Story</title><link rel="self" href="/ignore"/><link rel="alternate" href="../articles/one"/>
            <thumbnail src="low.jpg" url="cover.jpg?a=1&amp;b=2"/><content url="audio.mp3"/>
          </entry>
          <entry><title>Fallback</title><guid>/article-two</guid>
            <description>&lt;img src="a" width="9"&gt;&lt;img data-src="next.png" src="pixel.png"&gt;</description>
          </entry>
          <entry><title>Missing link</title></entry>
        </feed>"#;
        let (name, stories) = xml(&base, input, 12).unwrap();
        assert_eq!(name, "Daily");
        assert_eq!(stories.len(), 2);
        assert_eq!(stories[0].url, "https://example.org/articles/one");
        assert_eq!(
            stories[0].photo_url,
            "https://example.org/articles/cover.jpg?a=1&b=2"
        );
        assert_eq!(stories[1].photo_url, "https://example.org/next.png");
        assert!(stories[0].date.is_empty());
        assert!(xml(&base, b"<rss><item><title>No URL</title></item></rss>", 12).is_err());
    }

    #[test]
    fn unusable_href_falls_back_to_text_and_limits_apply_before_filtering() {
        let url = checked("https://example.org/feed/index.xml").unwrap();
        let feed = format!(
            r#"<rss>{}<item><title>Fifth</title><link href="http://example.org/ignored">../story</link>
              <guid>/unused</guid></item></rss>"#,
            "<item><title>No link</title></item>".repeat(4)
        );
        assert!(xml(&url, feed.as_bytes(), 4).is_err());
        let (_, stories) = xml(&url, feed.as_bytes(), 12).unwrap();
        assert_eq!(stories.len(), 1);
        assert_eq!(stories[0].url, "https://example.org/story");
    }

    #[test]
    fn only_photo_metadata_and_bounded_images_are_candidates() {
        let bbc = checked("https://ichef.bbci.co.uk/ace/standard/240/news.jpg").unwrap();
        assert!(
            large_bbc_picture(&bbc)
                .unwrap()
                .as_str()
                .ends_with("/800/news.jpg")
        );
        assert!(large_bbc_picture(&checked("https://example.org/240/news.jpg").unwrap()).is_none());
        let html = r#"<meta name="twitter:title" content="ignored"><META content="front.jpg" property="og:image:secure_url"><meta name="twitter:image:src" content="/cover.webp">"#;
        assert_eq!(
            feed::image_candidates(html, true).collect::<Vec<_>>(),
            ["front.jpg", "/cover.webp"]
        );
        assert!(feed::image_candidates(html, false).next().is_none());
        assert!(picture(vec![0; 128]).is_none());
        assert!(picture(vec![0; 480_001]).is_none());
        let mut png = vec![0; 128];
        png[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        assert!(picture(png).is_some());
    }

    #[test]
    fn relayed_and_original_feeds_use_different_link_constraints() {
        let base = checked("https://example.org/feed").unwrap();
        let items = json!({"items":[{"link":"/one","pubDate":"2026-12-25 07:30:00",
            "title":"<span>Lead &amp; summary</span>","enclosure":{"thumbnail":"img.webp"}}]});
        let stories = story_list(&base, &items, None);
        assert_eq!(stories[0].title, "Lead & summary");
        assert_eq!(
            stories[0].published,
            local_time_label(feed::timestamp("2026-12-25T07:30Z", false).unwrap())
        );
        assert_eq!(stories[0].photo_url, "https://example.org/img.webp");
        assert!(story_list(&base, &items, Some(0)).is_empty());
        let wordpress = json!([{"link":"https://chelsea.news/one","title":{"rendered":"Post"},
            "date":"2026-12-25T10:30:00","date_gmt":"2026-12-25T09:30:00",
            "_embedded":{"wp:featuredmedia":[{"source_url":"original.jpg",
                "media_details":{"sizes":{"medium_large":{"source_url":"best.jpg"},
                    "medium":{"source_url":"small.jpg"}}}}]}}]);
        let stories = story_list(&base, &wordpress, Some(1));
        assert_eq!(stories[0].photo_url, "https://chelsea.news/best.jpg");
        assert_eq!(
            stories[0].photo_fallback.as_deref(),
            Some("https://chelsea.news/small.jpg")
        );
        assert_eq!(
            stories[0].published,
            local_time_label(feed::timestamp("2026-12-25T09:30Z", false).unwrap())
        );
    }

    #[test]
    fn matching_embedded_art_wins_before_any_network_lookup() {
        let mut current = Story {
            title: "News".into(),
            url: "https://example.org/news".into(),
            ..Story::default()
        };
        let mut previous = Story {
            photo: Some(Arc::from([1, 2, 3])),
            ..current.clone()
        };
        previous.remote_photo = true;
        reuse_artwork(&mut current, std::slice::from_ref(&previous));
        assert!(current.photo.is_none());
        previous.remote_photo = false;
        previous.url = "https://example.org/other".into();
        reuse_artwork(&mut current, std::slice::from_ref(&previous));
        assert!(current.photo.is_none());
        previous.url.clone_from(&current.url);
        reuse_artwork(&mut current, std::slice::from_ref(&previous));
        assert!(Arc::ptr_eq(
            current.photo.as_ref().unwrap(),
            previous.photo.as_ref().unwrap()
        ));
    }

    #[test]
    fn completed_fixtures_and_holidays_require_valid_complete_sets() {
        let team = json!({"team":{"shortDisplayName":"Club"},"score":{"displayValue":"1"}});
        let mut schedule = json!({"events":[
            {"competitions":[{"status":{"type":{"completed":false}}}]},
            {"date":"2027-01-01","links":[{"href":"https://other.org/match"}],"competitions":[
                {"status":{"type":{"completed":true}},"competitors":[team,team]}]}
        ]});
        let valid = results(&schedule).unwrap();
        assert_eq!(valid.len(), 1);
        assert_eq!(valid[0].goals, "1 – 1");
        assert!(valid[0].link.is_empty());
        schedule["events"][1]["competitions"][0]["competitors"] = json!([team]);
        assert!(results(&schedule).is_none());
        let region = json!({"events":[{"date":"2027-01-01","title":"Day"}]});
        let mut bank =
            json!({"england-and-wales":region,"scotland":region,"northern-ireland":region});
        assert_eq!(holidays(&bank).unwrap()[1]["2027-01-01"], "Day");
        bank["scotland"]["events"][0]["date"] = json!("2027-02-29");
        assert!(holidays(&bank).is_none());
    }
}
