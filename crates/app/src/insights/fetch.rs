//! Opt-in public data. The caller owns scheduling and cancellation. Each
//! request uses the public HTTPS client's destination, size and time limits.
use super::forecast::Outlook;
use crate::widgets::calendar::Date;
use glass_platform::public_web::{self, Kind, PublicUrl};
use serde::Deserialize;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

type Result<T> = std::result::Result<T, &'static str>;

const CANCELLED: &str = "Refresh cancelled.";
const TOWN: &str = "Enter a town or a town and country.";
const LOCATION: &str = "Town not found. Try adding a country.";
const WEATHER: &str = "Weather unavailable. Check the connection and try again.";
const USER: &str = "Enter a GitHub username, without a URL.";
const GITHUB: &str = "Check the GitHub username or try again later.";

#[derive(Clone, Debug)]
pub(crate) struct Weather {
    pub name: String,
    pub country: String,
    pub temperature: f32,
    pub wind: f32,
    pub condition: &'static str,
    pub(super) outlook: Outlook,
}

#[derive(Clone, Debug)]
pub(crate) struct Activity {
    pub count: usize,
    pub repo: String,
    pub event: &'static str,
    pub time: String,
    /// UTC days, oldest first. A zero means no event in this page of results.
    pub days: [u8; 126],
}

fn request(url: &PublicUrl, cancel: &AtomicBool, error: &'static str) -> Result<Vec<u8>> {
    if cancel.load(Ordering::Acquire) {
        return Err(CANCELLED);
    }
    let bytes = public_web::get(url, Kind::Data, cancel);
    if cancel.load(Ordering::Acquire) {
        return Err(CANCELLED);
    }
    bytes.map_err(|_| error)
}

fn geocoder(town: &str) -> Result<PublicUrl> {
    let town = town.trim();
    if town.len() > 192
        || town.chars().filter(|c| c.is_alphanumeric()).take(2).count() < 2
        || !town
            .chars()
            .all(|c| c.is_alphanumeric() || " .,'’-".contains(c))
    {
        return Err(TOWN);
    }
    // PublicUrl percent-encodes UTF-8 and spaces. Separators are rejected above.
    PublicUrl::parse(&format!(
        "https://geocoding-api.open-meteo.com/v1/search?name={town}&count=1&language=en&format=json"
    ))
    .ok_or(TOWN)
}

#[derive(Deserialize)]
struct Place {
    name: String,
    country: String,
    latitude: f64,
    longitude: f64,
}

fn plain(text: &str) -> bool {
    !text.trim().is_empty()
        && text.len() <= 256
        && !text.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

fn location(bytes: &[u8]) -> Result<Place> {
    #[derive(Deserialize)]
    struct Matches {
        #[serde(default)]
        results: Vec<Place>,
    }
    let results = serde_json::from_slice::<Matches>(bytes)
        .map_err(|_| WEATHER)?
        .results;
    let place = results.into_iter().next().ok_or(LOCATION)?;
    if !plain(&place.name)
        || !plain(&place.country)
        || !(-90.0..=90.0).contains(&place.latitude)
        || !(-180.0..=180.0).contains(&place.longitude)
    {
        return Err(WEATHER);
    }
    Ok(place)
}

fn conditions(place: Place, bytes: &[u8]) -> Result<Weather> {
    #[derive(Deserialize)]
    struct Forecast {
        current: Current,
        #[serde(default)]
        daily: serde_json::Value,
        #[serde(default)]
        hourly: serde_json::Value,
    }
    #[derive(Deserialize)]
    struct Current {
        #[serde(default)]
        time: Option<String>,
        temperature_2m: f32,
        wind_speed_10m: f32,
        weather_code: u8,
    }
    let Forecast {
        current,
        daily,
        hourly,
    } = serde_json::from_slice(bytes).map_err(|_| WEATHER)?;
    if !(-110.0..=70.0).contains(&current.temperature_2m)
        || !(0.0..=600.0).contains(&current.wind_speed_10m)
    {
        return Err(WEATHER);
    }
    Ok(Weather {
        name: place.name,
        country: place.country,
        temperature: current.temperature_2m,
        wind: current.wind_speed_10m,
        condition: condition(current.weather_code).ok_or(WEATHER)?,
        outlook: Outlook::read(&daily, &hourly, current.time.as_deref()),
    })
}

pub(super) fn condition(code: u8) -> Option<&'static str> {
    Some(match code {
        0 => "Clear",
        1 => "Mainly clear",
        2 => "Partly cloudy",
        3 => "Overcast",
        45 | 48 => "Fog",
        51 | 53 | 55 => "Drizzle",
        56 | 57 => "Freezing drizzle",
        61 => "Light rain",
        63 => "Rain",
        65 => "Heavy rain",
        66 | 67 => "Freezing rain",
        71 | 73 | 75 => "Snow",
        77 => "Snow grains",
        80..=82 => "Rain showers",
        85 | 86 => "Snow showers",
        95 => "Thunderstorm",
        96 | 99 => "Thunderstorm with hail",
        _ => return None,
    })
}

fn forecast_url(place: &Place) -> Result<PublicUrl> {
    PublicUrl::parse(&format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.5}&longitude={:.5}\
        &current=temperature_2m,wind_speed_10m,weather_code\
        &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max,uv_index_max,sunrise,sunset\
        &hourly=temperature_2m,weather_code,precipitation_probability\
        &temperature_unit=celsius&wind_speed_unit=kmh&timezone=auto&forecast_days=7",
        place.latitude, place.longitude
    )).ok_or(WEATHER)
}

pub(super) fn weather(town: &str, cancel: &AtomicBool) -> Result<Weather> {
    let place = location(&request(&geocoder(town)?, cancel, WEATHER)?)?;
    let url = forecast_url(&place)?;
    conditions(place, &request(&url, cancel, WEATHER)?)
}

fn events_url(user: &str) -> Result<PublicUrl> {
    let user = user.trim();
    let user = user.strip_prefix('@').unwrap_or(user);
    if !(1..=39).contains(&user.len())
        || user.starts_with('-')
        || user.ends_with('-')
        || user.contains("--")
        || !user.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err(USER);
    }
    PublicUrl::parse(&format!(
        "https://api.github.com/users/{user}/events/public?per_page=100"
    ))
    .ok_or(USER)
}

fn event_name(kind: &str) -> &'static str {
    match kind {
        "PushEvent" => "Push",
        "PullRequestEvent" => "Pull request",
        "PullRequestReviewEvent" => "Pull request review",
        "IssuesEvent" => "Issue",
        "IssueCommentEvent" | "PullRequestReviewCommentEvent" | "CommitCommentEvent" => "Comment",
        "CreateEvent" => "Creation",
        "DeleteEvent" => "Deletion",
        "ForkEvent" => "Fork",
        "ReleaseEvent" => "Release",
        "WatchEvent" => "Star",
        "GollumEvent" => "Wiki update",
        _ => "Public event",
    }
}

fn activity(bytes: &[u8], today: i32) -> Result<Activity> {
    // Deserialize just the three public summary fields. Do not retain payloads.
    #[derive(Deserialize)]
    struct Repo<'a> {
        name: &'a str,
    }
    #[derive(Deserialize)]
    struct Event<'a> {
        #[serde(rename = "type")]
        kind: &'a str,
        created_at: &'a str,
        #[serde(borrow)]
        repo: Repo<'a>,
    }
    let events: Vec<Event<'_>> = serde_json::from_slice(bytes).map_err(|_| GITHUB)?;
    if events.len() > 100 {
        return Err(GITHUB);
    }
    let mut days = [0; 126];
    for event in &events {
        let stamp = event.created_at;
        let date = stamp.get(..10).and_then(Date::parse).ok_or(GITHUB)?;
        if stamp.len() != 20
            || stamp.as_bytes()[10] != b'T'
            || !stamp.ends_with('Z')
            || stamp.as_bytes()[13] != b':'
            || stamp.as_bytes()[16] != b':'
            || ![(11, 24), (14, 60), (17, 60)]
                .into_iter()
                .all(|(i, limit)| {
                    stamp
                        .get(i..i + 2)
                        .and_then(|s| s.parse::<u8>().ok())
                        .is_some_and(|v| v < limit)
                })
        {
            return Err(GITHUB);
        }
        let age = today - date.epoch_days();
        if (0..126).contains(&age) {
            days[125 - age as usize] += 1;
        }
    }
    let mut result = Activity {
        count: events.len(),
        days,
        repo: String::new(),
        event: "No recent public activity",
        time: String::new(),
    };
    if let Some(last) = events.iter().max_by_key(|e| e.created_at) {
        if !plain(last.repo.name) || !plain(last.kind) {
            return Err(GITHUB);
        }
        result.repo = last.repo.name.into();
        result.event = event_name(last.kind);
        result.time = format!("{} UTC", last.created_at[..16].replace('T', " "));
    }
    Ok(result)
}

pub(super) fn github(user: &str, cancel: &AtomicBool) -> Result<Activity> {
    let bytes = request(&events_url(user)?, cancel, GITHUB)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "Check your PC clock.")?;
    activity(&bytes, (now.as_secs() / 86_400) as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_hosts_reject_extra_parameters_and_cancel_before_io() {
        let place = geocoder("São Paulo, Brazil").unwrap();
        assert_eq!(place.host(), "geocoding-api.open-meteo.com");
        assert!(place.as_str().contains("S%C3%A3o%20Paulo,%20Brazil"));
        for city in ["", "A", "Town&count=100", "A/B", "A%20B", "Town#fragment"] {
            assert_eq!(geocoder(city), Err(TOWN));
        }
        let account = events_url("@a-user").unwrap();
        assert_eq!(
            account.as_str(),
            "https://api.github.com/users/a-user/events/public?per_page=100"
        );
        for user in ["", "@", "a?b", "../user", "a--b", "x-", "name@example.org"] {
            assert_eq!(events_url(user), Err(USER));
        }
        let stop = AtomicBool::new(true);
        assert_eq!(weather("Madrid", &stop).unwrap_err(), CANCELLED);
        assert_eq!(github("a-user", &stop).unwrap_err(), CANCELLED);
    }

    #[test]
    fn geocoding_uses_the_returned_location_and_weather_requires_real_readings() {
        let place = || {
            location(br#"{"results":[{"name":"Town","country":"Country","latitude":51.3,"longitude":-0.7}]}"#).unwrap()
        };
        let url = forecast_url(&place()).unwrap();
        assert_eq!(url.host(), "api.open-meteo.com");
        for field in [
            "current=",
            "hourly=",
            "daily=",
            "timezone=auto",
            "forecast_days=7",
        ] {
            assert!(url.as_str().contains(field));
        }
        let weather = conditions(
            place(),
            br#"{"current":{"temperature_2m":-5.1,"wind_speed_10m":7,"weather_code":71}}"#,
        )
        .unwrap();
        assert_eq!(weather.outlook.height(300.), 0.);
        assert_eq!(
            (weather.name.as_str(), weather.country.as_str()),
            ("Town", "Country")
        );
        assert_eq!(
            (weather.temperature, weather.wind, weather.condition),
            (-5.1, 7., "Snow")
        );
        assert!(location(br#"{"results":[]}"#).is_err());
        assert!(
            location(br#"{"results":[{"name":"x","country":"y","latitude":91,"longitude":0}]}"#)
                .is_err()
        );
        assert!(conditions(place(), br#"{"current":{"weather_code":0}}"#).is_err());
        assert!(
            conditions(
                place(),
                br#"{"current":{"temperature_2m":10,"wind_speed_10m":1,"weather_code":42}}"#
            )
            .is_err()
        );
    }

    #[test]
    fn utc_counts_cross_leap_day_and_return_the_latest_event_without_inventing_history() {
        let day = Date::parse("2024-03-01").unwrap().epoch_days();
        let events = br#"[
          {"type":"IssuesEvent","created_at":"2024-02-29T23:59:59Z","repo":{"name":"a/one"}},
          {"type":"PushEvent","created_at":"2024-03-01T00:01:17Z","repo":{"name":"a/two"}},
          {"type":"WatchEvent","created_at":"2024-03-01T00:00:00Z","repo":{"name":"a/three"}}
        ]"#;
        let reading = activity(events, day).unwrap();
        assert_eq!(reading.count, 3);
        assert_eq!(reading.days[..124], [0; 124]);
        assert_eq!(reading.days[124..], [1, 2]);
        assert_eq!(
            (reading.repo.as_str(), reading.time.as_str(), reading.event),
            ("a/two", "2024-03-01 00:01 UTC", "Push")
        );
        assert_eq!(activity(b"[]", day).unwrap().count, 0);
        assert!(activity(br#"{"message":"limited"}"#, day).is_err());
        assert!(activity(br#"[{"type":"PushEvent","created_at":"2024-02-30T00:00:00Z","repo":{"name":"a/b"}}]"#, day).is_err());
    }
}
