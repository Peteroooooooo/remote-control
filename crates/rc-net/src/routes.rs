//! Zero-cost future network routing configuration slots.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PeerRoutes {
    pub static_endpoints: Vec<String>,
    pub dynamic_addrs: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoutePolicy {
    pub strict_direct: bool,
    pub allow_public_relay: bool,
}

impl Default for RoutePolicy {
    fn default() -> Self {
        Self {
            strict_direct: false,
            allow_public_relay: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EndpointConfig {
    pub listen_port: Option<u16>,
    pub route_policy: RoutePolicy,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_policy_defaults_allow_public_relay_and_not_strict_direct() {
        let policy = RoutePolicy::default();
        assert!(!policy.strict_direct);
        assert!(policy.allow_public_relay);

        let cfg = EndpointConfig::default();
        assert_eq!(cfg.listen_port, None);
        assert_eq!(cfg.route_policy, policy);
    }

    #[test]
    fn serde_defaults_populate_missing_fields() {
        let routes: PeerRoutes = serde_json::from_str("{}").unwrap();
        assert_eq!(routes, PeerRoutes::default());

        let policy: RoutePolicy = serde_json::from_str("{}").unwrap();
        assert_eq!(policy, RoutePolicy::default());

        let cfg: EndpointConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(cfg, EndpointConfig::default());
    }

    #[test]
    fn serde_roundtrip_preserves_values() {
        let routes = PeerRoutes {
            static_endpoints: vec!["203.0.113.1:47820".into(), "home.example.com:47820".into()],
            dynamic_addrs: vec!["192.168.1.10:51234".into()],
        };
        let encoded = serde_json::to_string(&routes).unwrap();
        assert_eq!(serde_json::from_str::<PeerRoutes>(&encoded).unwrap(), routes);

        let cfg = EndpointConfig {
            listen_port: Some(47820),
            route_policy: RoutePolicy {
                strict_direct: true,
                allow_public_relay: false,
            },
        };
        let encoded = serde_json::to_string(&cfg).unwrap();
        assert_eq!(serde_json::from_str::<EndpointConfig>(&encoded).unwrap(), cfg);
    }
}
