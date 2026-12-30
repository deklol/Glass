use super::{Arc, Instant, Result};
use serde_json::Value;

#[derive(Clone, Default)]
pub struct Snapshot {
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
            Some(v) => v.as_str().filter(|s| s.len() <= 34).unwrap_or_default(),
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
    pub(super) fn status(status: &'static str) -> Self {
        Self {
            status,
            ..Default::default()
        }
    }

    pub(super) fn selected(data: &Value, user: &str, old: &Self) -> Result<Self> {
        let mut next = Self {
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
            if let Some(mut member) = Member::parse(data, user, previous.get(id).copied()) {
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
