use std::collections::BTreeMap;
use std::time::Duration;

use anyhow::anyhow;
use iroh_base::RelayUrl;
use rc_net::{net, select};
use rc_proto::proto::{
    REFUSE_BATCH_EXPIRED, REFUSE_BATCH_FULL, REFUSE_BATCH_INVALID, REFUSE_CODE_EXPIRED,
    REFUSE_CODE_UNKNOWN, REFUSE_CODE_USED, REFUSE_FORGOTTEN,
};
use serde::{Deserialize, Serialize};

pub const REDIAL_FIRST: Duration = Duration::from_secs(4);
pub const REDIAL_CAP: Duration = Duration::from_secs(120);

pub const KEEP_WAIT: Duration = Duration::from_secs(15);
pub const KEEP_WAIT_MAX: Duration = Duration::from_secs(300);

/// Origin of a trusted peer entry, reserved for deploy-manifest idempotent
/// revocation without disturbing manually paired peers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeerSource {
    #[default]
    Manual,
    Manifest,
}

/// Pending mutual-remember request state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ask {
    #[default]
    None,
    In,
    Out,
}

impl Ask {
    pub fn as_str(self) -> &'static str {
        match self {
            Ask::None => "none",
            Ask::In => "in",
            Ask::Out => "out",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathKind {
    None,
    Direct,
    Relay,
    Public,
}

impl PathKind {
    pub fn as_str(self) -> &'static str {
        match self {
            PathKind::None => "none",
            PathKind::Direct => "direct",
            PathKind::Relay => "relay",
            PathKind::Public => "public",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PeerStatus {
    Checking,
    Online { rtt_ms: i32, path: PathKind },
    Unreachable,
    Offline,
    Refused(String),
}

#[derive(Debug)]
pub enum PairingMeetError {
    RelayUnreachable,
    UnknownInvite,
    Other(anyhow::Error),
}

pub fn pairing_feedback(
    meet: Result<(), PairingMeetError>,
    has_direct: bool,
) -> anyhow::Result<&'static str> {
    match meet {
        Ok(()) => Ok("连接码已识别，正在与对方握手…"),
        Err(PairingMeetError::RelayUnreachable) => {
            if has_direct {
                Ok("连接码已识别。中转未响应，正在尝试直连电脑…")
            } else {
                Err(anyhow!(
                    "连接码已识别，但中转未响应，也没有可用的直连地址。请让两台设备连同一 Wi-Fi，或检查中转网络后重试。"
                ))
            }
        }
        Err(PairingMeetError::UnknownInvite) => Err(anyhow!(
            "中转未找到有效邀请，连接码可能已用过或过期。请在电脑上生成新码。"
        )),
        Err(PairingMeetError::Other(e)) => {
            Err(anyhow!("连接码已识别，但中转握手失败：{e:#}"))
        }
    }
}

pub fn refusal_text(reason: u8) -> &'static str {
    match reason {
        REFUSE_FORGOTTEN => "对方已把这台设备从设备列表中删除",
        REFUSE_CODE_EXPIRED => "连接码已过期（超过 1 小时），请在对方重新复制",
        REFUSE_CODE_USED => "连接码已被其他设备使用，请在对方重新复制",
        REFUSE_CODE_UNKNOWN => "连接码无效或对方软件已重启，请重新复制",
        REFUSE_BATCH_EXPIRED => "批量注册码已过期，请在控制端重新生成",
        REFUSE_BATCH_FULL => "批量注册码已达到设备上限，请在控制端重新生成",
        REFUSE_BATCH_INVALID => "批量注册码无效或已被撤销，请在控制端重新生成",
        _ => "对方尚未认识这台设备",
    }
}

/// Wait before the next redial after `fails` consecutive failed attempts:
/// 4, 8, 16, 32, 64, then capped at 120 s.
pub fn redial_wait(fails: u32) -> Duration {
    let n = fails.saturating_sub(1).min(16);
    REDIAL_FIRST.saturating_mul(1 << n).min(REDIAL_CAP)
}

/// Exponential backoff for failed keeper connections: doubles from 15 s up to 300 s.
pub fn keep_wait(current: Duration) -> Duration {
    current.saturating_mul(2).min(KEEP_WAIT_MAX)
}

/// The own relay group that `url` is an address of.
pub fn group_of<'a>(relays: &'a [Vec<RelayUrl>], url: &RelayUrl) -> Option<&'a Vec<RelayUrl>> {
    relays.iter().find(|g| g.contains(url))
}

/// Returns `group` with `first` moved to the front.
pub fn first_of(group: &[RelayUrl], first: &RelayUrl) -> Vec<RelayUrl> {
    let mut v = vec![first.clone()];
    v.extend(group.iter().filter(|u| *u != first).cloned());
    v
}

/// The address currently used for relay group `group`: the last reachable
/// override from `active` if still in `group`, otherwise `group[0]`.
pub fn active_url(group: &[RelayUrl], active: &BTreeMap<String, RelayUrl>) -> Option<RelayUrl> {
    let key = group.first()?.to_string();
    if let Some(u) = active.get(&key)
        && group.contains(u)
    {
        return Some(u.clone());
    }
    group.first().cloned()
}

/// The primary relay group, if `primary` is enabled: the first group in `relays`.
pub fn primary_of(relays: &[Vec<RelayUrl>], primary: bool) -> Option<&Vec<RelayUrl>> {
    relays.first().filter(|_| primary)
}

/// Relay configuration for an endpoint.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Relays {
    pub own: Vec<RelayUrl>,
    pub public: bool,
    pub theirs: Vec<RelayUrl>,
    pub token: Option<String>,
    pub keep: bool,
}

/// Active reachable URL for each configured own relay group, or `None` if empty.
pub fn own_map(
    relays: &[Vec<RelayUrl>],
    active: &BTreeMap<String, RelayUrl>,
) -> Option<Vec<RelayUrl>> {
    let v: Vec<RelayUrl> = relays
        .iter()
        .filter_map(|g| active_url(g, active))
        .collect();
    (!v.is_empty()).then_some(v)
}

/// Own relay configuration for the endpoint: stays connected to every own relay
/// at its active reachable address, plus optional public relay fallback.
pub fn relays_of(
    relays: &[Vec<RelayUrl>],
    public_relays: bool,
    active: &BTreeMap<String, RelayUrl>,
) -> Relays {
    Relays {
        own: own_map(relays, active).unwrap_or_default(),
        public: public_relays,
        theirs: Vec::new(),
        token: None,
        keep: true,
    }
}

/// Computes the deduplicated relay list for a lobby dial: peer's home/invite
/// relays + own self-hosted relays, with public relays added on `net::public_round`
/// when `public_ok` is enabled. Unlisted LAN-only temporary peers return empty.
pub fn dial_relays(
    is_lan_only_temp: bool,
    home: &[RelayUrl],
    own: &[RelayUrl],
    round: u32,
    public_ok: bool,
) -> Vec<RelayUrl> {
    if is_lan_only_temp {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut push = |u: &RelayUrl| {
        if !out.iter().any(|x| select::same_relay(x, u)) {
            out.push(u.clone());
        }
    };
    for u in home.iter().chain(own) {
        if public_ok || net::public_index(u).is_none() {
            push(u);
        }
    }
    if public_ok && net::public_round(home, round) {
        for u in net::public_relays() {
            push(&u);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(s: &str) -> RelayUrl {
        s.parse().expect("valid relay url")
    }

    #[test]
    fn peer_source_serde_default_and_variants() {
        #[derive(Deserialize, Serialize)]
        struct Entry {
            #[serde(default)]
            source: PeerSource,
        }

        let defaulted: Entry = serde_json::from_str("{}").unwrap();
        assert_eq!(defaulted.source, PeerSource::Manual);

        let manifest: Entry = serde_json::from_str(r#"{"source":"manifest"}"#).unwrap();
        assert_eq!(manifest.source, PeerSource::Manifest);
        assert_eq!(
            serde_json::to_string(&manifest).unwrap(),
            r#"{"source":"manifest"}"#
        );
    }

    #[test]
    fn redial_and_keep_wait_backoff() {
        assert_eq!(redial_wait(0), Duration::from_secs(4));
        assert_eq!(redial_wait(1), Duration::from_secs(4));
        assert_eq!(redial_wait(2), Duration::from_secs(8));
        assert_eq!(redial_wait(3), Duration::from_secs(16));
        assert_eq!(redial_wait(4), Duration::from_secs(32));
        assert_eq!(redial_wait(5), Duration::from_secs(64));
        assert_eq!(redial_wait(6), Duration::from_secs(120));
        assert_eq!(redial_wait(20), Duration::from_secs(120));

        let mut w = KEEP_WAIT;
        let mut seen = vec![w.as_secs()];
        for _ in 0..6 {
            w = keep_wait(w);
            seen.push(w.as_secs());
        }
        assert_eq!(seen, [15, 30, 60, 120, 240, 300, 300]);
    }

    #[test]
    fn pairing_feedback_and_refusal_text() {
        assert!(pairing_feedback(Ok(()), false).is_ok());
        assert!(
            pairing_feedback(Err(PairingMeetError::RelayUnreachable), true)
                .unwrap()
                .contains("尝试直连")
        );
        assert!(pairing_feedback(Err(PairingMeetError::RelayUnreachable), false).is_err());
        assert!(pairing_feedback(Err(PairingMeetError::UnknownInvite), true).is_err());
        assert!(pairing_feedback(Err(PairingMeetError::Other(anyhow!("boom"))), true).is_err());

        assert!(refusal_text(REFUSE_FORGOTTEN).contains("删除"));
        assert!(refusal_text(REFUSE_CODE_EXPIRED).contains("过期"));
        assert!(refusal_text(REFUSE_CODE_USED).contains("使用"));
        assert!(refusal_text(REFUSE_CODE_UNKNOWN).contains("无效"));
        assert!(refusal_text(REFUSE_BATCH_EXPIRED).contains("批量注册码"));
        assert!(refusal_text(REFUSE_BATCH_FULL).contains("上限"));
        assert!(refusal_text(REFUSE_BATCH_INVALID).contains("无效"));
        assert!(refusal_text(255).contains("认识"));
    }

    #[test]
    fn relay_group_helpers_and_dial_relays() {
        let a1 = url("https://relay-a1.example.com/");
        let a2 = url("https://relay-a2.example.com/");
        let b1 = url("https://relay-b1.example.com/");
        let relays = vec![vec![a1.clone(), a2.clone()], vec![b1.clone()]];

        assert_eq!(group_of(&relays, &a2), Some(&relays[0]));
        assert_eq!(group_of(&relays, &url("https://other.example.com/")), None);
        assert_eq!(first_of(&relays[0], &a2), vec![a2.clone(), a1.clone()]);

        let mut active = BTreeMap::new();
        assert_eq!(active_url(&relays[0], &active), Some(a1.clone()));
        active.insert(a1.to_string(), a2.clone());
        assert_eq!(active_url(&relays[0], &active), Some(a2.clone()));

        assert_eq!(primary_of(&relays, false), None);
        assert_eq!(primary_of(&relays, true), Some(&relays[0]));

        let built = relays_of(&relays, true, &active);
        assert_eq!(built.own, vec![a2.clone(), b1.clone()]);
        assert!(built.public);
        assert!(built.keep);

        assert!(dial_relays(true, &[a1.clone()], &[b1.clone()], 0, true).is_empty());

        let pub_u = net::public_relay(0).unwrap();
        let r0 = dial_relays(false, &[pub_u.clone()], &[b1.clone()], 0, true);
        assert_eq!(r0, vec![pub_u.clone(), b1.clone()]);

        let r1 = dial_relays(false, &[pub_u.clone()], &[b1.clone()], 1, true);
        assert!(r1.len() > 2);
        assert!(r1.contains(&b1));
    }
}
