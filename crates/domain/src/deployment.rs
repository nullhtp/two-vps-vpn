use crate::{
    hosts::{hex_id, Group, Role},
    routing::destination,
};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::net::{Ipv4Addr, Ipv6Addr};

pub const FORMAT: u32 = 2;
pub const IMAGE: &str = concat!("vpn-access-node:", env!("CARGO_PKG_VERSION"));
pub const PROJECT: &str = "vpn-access-v2";
pub const REALITY_TARGET_PORT: u16 = 24114;
pub const XRAY_PORT: u16 = 24443;
pub const AWG_PORT: u16 = 21234;
pub const RELAY_TCP: u16 = 25443;
pub const RELAY_UDP: u16 = 21235;
pub const LINK_PORT: u16 = 51873;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PublicNode {
    pub v4: Ipv4Addr,
    pub v6: Ipv6Addr,
    pub tcp: u16,
    pub udp: u16,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Deployment {
    pub format: u32,
    pub pair: String,
    pub a: PublicNode,
    pub b: PublicNode,
    pub relay_tcp: u16,
    pub relay_udp: u16,
    pub transit: u16,
    pub sni: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direct_sni: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dedicated_bridge: bool,
}
pub fn valid_server_name(name: &str) -> bool {
    destination(name).is_ok_and(|normalized| normalized == name)
        && name.contains('.')
        && name.parse::<std::net::IpAddr>().is_err()
}
impl Deployment {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.format == FORMAT && hex_id(&self.pair, 18),
            "Invalid container deployment identity"
        );
        ensure!(
            self.a.v4 != self.b.v4 && self.a.v6 != self.b.v6,
            "A and B require different addresses"
        );
        for n in [&self.a, &self.b] {
            ensure!(
                !n.v4.is_unspecified()
                    && !n.v4.is_loopback()
                    && !n.v4.is_multicast()
                    && !n.v6.is_unspecified()
                    && !n.v6.is_loopback()
                    && !n.v6.is_multicast(),
                "Invalid server address"
            );
            ensure!(
                n.tcp != 0 && n.udp != 0 && self.transit != n.udp,
                "Invalid endpoint ports"
            );
        }
        ensure!(
            self.relay_tcp != 0
                && self.relay_udp != 0
                && self.transit != 0
                && self.a.tcp != self.relay_tcp
                && self.a.udp != self.relay_udp
                && self.transit != self.relay_udp,
            "Conflicting entry ports"
        );
        for name in [&self.sni, self.server_name(Role::A)] {
            ensure!(valid_server_name(name), "Invalid REALITY server name");
        }
        Ok(())
    }
    pub fn server_name(&self, role: Role) -> &str {
        match role {
            Role::A => self.direct_sni.as_deref().unwrap_or(&self.sni),
            Role::B => &self.sni,
        }
    }
    pub fn node_config(&self, role: Role) -> NodeConfig {
        let mut deployment = self.clone();
        deployment.sni = self.server_name(role).to_owned();
        deployment.direct_sni = None;
        deployment.dedicated_bridge = false;
        NodeConfig { role, deployment }
    }
    pub fn node(&self, r: Role) -> &PublicNode {
        match r {
            Role::A => &self.a,
            Role::B => &self.b,
        }
    }
    pub fn entry(&self, g: Group, backup: bool) -> (Ipv4Addr, u16, u16) {
        if backup {
            (self.b.v4, self.b.tcp, self.b.udp)
        } else {
            match g {
                Group::Direct => (self.a.v4, self.a.tcp, self.a.udp),
                Group::Original => (self.a.v4, self.relay_tcp, self.relay_udp),
            }
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct NodeConfig {
    pub role: Role,
    pub deployment: Deployment,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct LinkOffer {
    pub public: String,
    pub header: Option<String>,
    pub psk: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct PeerLink {
    pub public: String,
    pub header: String,
    pub psk: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Device {
    pub name: String,
    pub public: String,
    pub owner: bool,
    pub seen: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rx_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tx_bytes: Option<u64>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Access {
    pub name: String,
    pub address: String,
    pub public: String,
    pub header: String,
    pub psk: String,
    pub reopened: bool,
    pub reality: Option<Reality>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Reality {
    pub uuid: String,
    pub reality_public: String,
    pub sid: String,
    pub path: String,
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Request {
    Initialize {
        config: NodeConfig,
    },
    Link {
        pair: String,
        peer: PeerLink,
    },
    Issue {
        pair: String,
        name: String,
        public: String,
        existing: bool,
    },
    Revoke {
        pair: String,
        name: String,
        public: String,
    },
    Devices {
        pair: String,
    },
    Route {
        pair: String,
        destination: String,
    },
    Status {
        pair: String,
    },
    Alerts {
        pair: String,
        enabled: Option<bool>,
        webhook: Option<String>,
    },
}
#[derive(Clone, Serialize, Deserialize)]
pub struct SiteRoute {
    pub ip: std::net::IpAddr,
    pub exit: Option<Role>,
}
