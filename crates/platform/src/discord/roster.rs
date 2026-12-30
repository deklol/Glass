use super::{Arc, Instant, Result};
use serde_json::Value;

#[derive(Clone, Default)]
pub struct Snapshot {
    /// Process owning the authenticated local IPC connection.
    pub(crate) desktop_pid: Option<u32>,
    pub profile: Option<Arc<Profile>>,
    pub presence: Option<super::Presence>,
    pub channel: String,
    pub members: Vec<Member>,
    pub connected: bool,
    pub connecting: bool,
    pub retrying: bool,
    pub in_voice: bool,
    pub muted: bool,
    pub deafened: bool,
    pub status: &'static str,
    pub(super) channel_id: String,
    pub(super) start: Option<Instant>,
}

#[derive(Clone, Default)]
pub struct Member {
    pub id: String,
    pub name: String,
    pub avatar: Option<Arc<[u8]>>,
    pub speaking: bool,
    pub muted: bool,
    pub deafened: bool,
    pub me: bool,
    pub volume: u16,
    pub local_mute: bool,
    pub(super) hash: String,
}

#[derive(Clone, Default)]
pub struct Profile {
    pub user: Member,
    pub username: String,
    pub tag: Option<String>,
    pub accent: Option<u32>,
    pub public_flags: u64,
    pub banner: Option<Arc<[u8]>>,
    pub(super) banner_hash: String,
    pub(super) default_avatar: Option<u8>,
}

impl Profile {
    pub(super) fn parse(data: &Value, user: &str, old: Option<&Self>) -> Option<Self> {
        if snowflake(&data["id"])? != user {
            return None;
        }
        let mut next = old
            .filter(|p| p.user.id == user)
            .cloned()
            .unwrap_or_default();
        next.user.id = user.to_owned();
        next.user.me = true;
        if let Some(username) = display_name(data["username"].as_str()) {
            next.username = username;
        }
        if data.get("global_name").is_some() || next.user.name.is_empty() {
            next.user.name =
                display_name(data["global_name"].as_str()).unwrap_or_else(|| next.username.clone());
        }
        if next.user.name.is_empty() {
            return None;
        }
        if let Some(avatar) = data.get("avatar") {
            let hash = image_hash(avatar);
            let default_avatar = avatar
                .is_null()
                .then(|| match data["discriminator"].as_str().unwrap_or("0") {
                    "0" => Some(((user.parse::<u64>().ok()? >> 22) % 6) as u8),
                    digits => Some((digits.parse::<u16>().ok()? % 5) as u8),
                })
                .flatten();
            if next.user.hash != hash || next.default_avatar != default_avatar {
                next.user.avatar = None;
                next.user.hash = hash.into();
                next.default_avatar = default_avatar;
            }
        }
        if let Some(banner) = data.get("banner") {
            let hash = image_hash(banner);
            if hash != next.banner_hash {
                next.banner_hash = hash.into();
                next.banner = None;
            }
        }
        if let Some(accent) = data.get("accent_color") {
            next.accent = accent.as_u64().filter(|c| *c <= 0xffffff).map(|c| c as u32);
        }
        if let Some(guild) = data.get("primary_guild") {
            next.tag = display_name(guild["tag"].as_str())
                .filter(|s| guild["identity_enabled"] == true && s.chars().count() <= 4);
        }
        if let Some(flags) = data["public_flags"].as_u64() {
            next.public_flags = flags;
        }
        Some(next)
    }
}

fn image_hash(value: &Value) -> &str {
    value.as_str().filter(|s| s.len() <= 34).unwrap_or_default()
}

pub(super) fn snowflake(value: &Value) -> Option<&str> {
    value
        .as_str()
        .filter(|id| !id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit()))
}

fn display_name(text: Option<&str>) -> Option<String> {
    let text = text?.trim();
    let result: String = text
        .chars()
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .take(100)
        .collect();
    (!result.is_empty()).then_some(result)
}

impl Member {
    fn parse(data: &Value, user: &str, previous: Option<&Self>) -> Option<Self> {
        let profile = &data["user"];
        let id = snowflake(&profile["id"])?;
        let flags = &data["voice_state"];
        let name = [&data["nick"], &profile["global_name"], &profile["username"]]
            .into_iter()
            .find_map(|v| display_name(v.as_str()))
            .or_else(|| previous.map(|p| p.name.clone()))
            .unwrap_or_else(|| "Participant".into());
        let hash = match profile.get("avatar") {
            Some(v) => image_hash(v),
            None => previous.map_or("", |m| &m.hash),
        };
        let muted =
            flags["mute"] == true || flags["self_mute"] == true || flags["suppress"] == true;
        let deafened = flags["deaf"] == true || flags["self_deaf"] == true;
        Some(Self {
            id: id.into(),
            name,
            hash: hash.into(),
            me: id == user,
            muted,
            deafened,
            avatar: previous
                .filter(|p| p.hash == hash)
                .and_then(|p| p.avatar.clone()),
            speaking: previous.is_some_and(|p| p.speaking) && !muted && !deafened,
            local_mute: data["mute"]
                .as_bool()
                .unwrap_or_else(|| previous.is_some_and(|p| p.local_mute)),
            volume: data["volume"].as_f64().map_or_else(
                || previous.map_or(100, |p| p.volume),
                |v| v.round().clamp(0., 200.) as u16,
            ),
        })
    }
}

impl Snapshot {
    pub fn receiving_speech(&self) -> bool {
        self.connected
            && self.in_voice
            && !self.deafened
            && self
                .members
                .iter()
                .any(|m| m.speaking && !m.me && !m.muted && !m.local_mute && m.volume > 0)
    }

    pub(super) fn status(status: &'static str) -> Self {
        Self {
            status,
            ..Default::default()
        }
    }

    pub(super) fn selected(data: &Value, user: &str, old: &Self) -> Result<Self> {
        let profile = old.profile.as_ref().filter(|p| p.user.id == user).cloned();
        let mut next = Self {
            presence: old
                .presence
                .filter(|_| profile.is_some() && data.is_null() && !old.in_voice),
            profile,
            connected: true,
            ..Default::default()
        };
        if data.is_null() {
            return Ok(next);
        }
        let id = snowflake(&data["id"]).ok_or("Discord did not provide a voice channel.")?;
        let list = data["voice_states"]
            .as_array()
            .ok_or("Discord did not provide a participant list.")?;
        next.channel_id = id.into();
        next.channel = display_name(data["name"].as_str()).unwrap_or_else(|| "Voice call".into());
        next.in_voice = true;
        next.start = Some(if id == old.channel_id {
            old.start.unwrap_or_else(Instant::now)
        } else {
            Instant::now()
        });
        let previous: std::collections::HashMap<_, _> =
            old.members.iter().map(|m| (m.id.as_str(), m)).collect();
        for data in list {
            let id = snowflake(&data["user"]["id"]).unwrap_or_default();
            let prior = previous.get(id).copied().or_else(|| {
                next.profile
                    .as_deref()
                    .filter(|p| p.user.id == id)
                    .map(|p| &p.user)
            });
            if let Some(mut member) = Member::parse(data, user, prior) {
                if old.channel_id != next.channel_id {
                    member.speaking = false
                }
                if member.me {
                    next.my_flags(data);
                }
                next.members.push(member);
            }
        }
        next.members.sort_by_key(|p| p.me);
        Ok(next)
    }

    fn my_flags(&mut self, data: &Value) {
        self.muted = data["voice_state"]["self_mute"] == true;
        self.deafened = data["voice_state"]["self_deaf"] == true;
    }

    pub(super) fn apply(
        &mut self,
        event: &str,
        data: &Value,
        user: &str,
    ) -> Option<Option<String>> {
        if !self.in_voice || snowflake(&data["channel_id"]).is_some_and(|id| id != self.channel_id)
        {
            return None;
        }
        let id = snowflake(&data["user"]["id"]).or_else(|| snowflake(&data["user_id"]))?;
        let index = self.members.iter().position(|p| p.id == id);
        match event {
            "SPEAKING_START" | "SPEAKING_STOP" => {
                let member = &mut self.members[index?];
                let speaking = event == "SPEAKING_START" && !member.muted && !member.deafened;
                if member.speaking == speaking {
                    return None;
                }
                member.speaking = speaking;
            }
            "VOICE_STATE_DELETE" => {
                let old = self.members.remove(index?);
                return Some((!old.me).then(|| format!("{} left", old.name)));
            }
            "VOICE_STATE_CREATE" | "VOICE_STATE_UPDATE" => {
                let member = Member::parse(data, user, index.map(|i| &self.members[i]))?;
                if member.me {
                    self.my_flags(data);
                }
                if let Some(index) = index {
                    self.members[index] = member;
                } else {
                    let label = (!member.me && event == "VOICE_STATE_CREATE")
                        .then(|| format!("{} joined", member.name));
                    let at = self.members.len()
                        - usize::from(!member.me && self.members.last().is_some_and(|m| m.me));
                    self.members.insert(at, member);
                    return Some(label);
                }
            }
            _ => return None,
        }
        Some(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn participant(id: &str, name: &str) -> Value {
        json!({"user":{"id":id,"username":name},"voice_state":{"self_mute":false}})
    }
    #[test]
    fn profile_survives_calls_but_never_leaks_between_accounts() {
        let data = json!({"id":"12", "username":"test", "global_name":"Sky", "avatar":null,
            "public_flags":64,"accent_color":0x3366ff,"primary_guild":{"tag":"SKY","identity_enabled":true}});
        let mut profile = Profile::parse(&data, "12", None).unwrap();
        assert_eq!(profile.default_avatar, Some(0));
        assert_eq!(profile.tag.as_deref(), Some("SKY"));
        assert_eq!(profile.accent, Some(0x3366ff));
        profile.user.avatar = Some(Arc::from([42u8]));
        let patch = json!({"id":"12","global_name":null,"avatar":"changed","primary_guild":{"tag":"SKY","identity_enabled":false}});
        assert!(Profile::parse(&patch, "13", Some(&profile)).is_none());
        let changed = Profile::parse(&patch, "12", Some(&profile)).unwrap();
        assert_eq!(changed.user.name, "test");
        assert!(changed.user.avatar.is_none() && changed.tag.is_none());
        let idle = Snapshot {
            connected: true,
            profile: Some(Arc::new(profile)),
            presence: Some(super::super::Presence::Busy),
            ..Default::default()
        };
        let call = Snapshot::selected(&json!({"id":"4","voice_states":[]}), "12", &idle).unwrap();
        assert!(call.in_voice && call.presence.is_none());
        let left = Snapshot::selected(&Value::Null, "12", &call).unwrap();
        assert_eq!(left.profile.unwrap().user.name, "Sky");
        assert!(
            Snapshot::selected(&Value::Null, "42", &idle)
                .unwrap()
                .profile
                .is_none()
        );
    }

    #[test]
    fn joined_left_overlap_and_duplicate_events() {
        let mut call = Snapshot::selected(
            &json!({"id":"123","voice_states":[participant("1","Self")]}),
            "1",
            &Snapshot::default(),
        )
        .unwrap();
        let other = participant("2", "Nova");
        assert_eq!(
            call.apply("VOICE_STATE_CREATE", &other, "1"),
            Some(Some("Nova joined".into()))
        );
        assert_eq!(call.apply("VOICE_STATE_CREATE", &other, "1"), Some(None));
        for id in ["1", "2"] {
            call.apply("SPEAKING_START", &json!({"user_id":id}), "1");
        }
        assert!(call.members.iter().all(|m| m.speaking));
        call.apply("SPEAKING_STOP", &json!({"user_id":"1"}), "1");
        assert!(call.members[0].speaking && !call.members[1].speaking);
        assert_eq!(
            call.apply("VOICE_STATE_DELETE", &json!({"user":{"id":"2"}}), "1"),
            Some(Some("Nova left".into()))
        );
        assert_eq!(call.apply("VOICE_STATE_DELETE", &other, "1"), None);
        assert_eq!(call.members.len(), 1);
    }
    #[test]
    fn clock_resets_only_on_channel_change() {
        let mut data = json!({"id":"2","voice_states":[]});
        let mut old = Snapshot::selected(&data, "1", &Snapshot::default()).unwrap();
        old.start = Some(Instant::now() - std::time::Duration::from_secs(60));
        assert_eq!(
            Snapshot::selected(&data, "1", &old).unwrap().start,
            old.start
        );
        data["id"] = json!("3");
        assert_ne!(
            Snapshot::selected(&data, "1", &old).unwrap().start,
            old.start
        );
        assert!(
            Snapshot::selected(&Value::Null, "1", &old)
                .unwrap()
                .start
                .is_none()
        );
    }
}
