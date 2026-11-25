use crate::disk::{write, Disk};
use anyhow::{ensure, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::json;
use vpn_domain::{
    deployment::{LinkOffer, NodeConfig, PeerLink, Reality, XRAY_PORT},
    keys::{self, KeyPair},
    Role,
};
#[derive(Serialize, Deserialize)]
pub struct Identity {
    pub tunnel: KeyPair,
    pub client: KeyPair,
    pub header: String,
    pub link_psk: Option<String>,
    pub link_header: Option<String>,
    reality: KeyPair,
    uuid: String,
    sid: String,
    path: String,
}
impl Identity {
    fn new(role: Role) -> Result<Self> {
        Ok(Self {
            tunnel: KeyPair::generate()?,
            client: KeyPair::generate()?,
            header: keys::psk()?,
            link_psk: (role == Role::B).then(keys::psk).transpose()?,
            link_header: (role == Role::B).then(keys::psk).transpose()?,
            reality: KeyPair::reality()?,
            uuid: keys::uuid()?,
            sid: hex::encode(keys::random::<8>()?),
            path: format!("/{}", URL_SAFE_NO_PAD.encode(keys::random::<16>()?)),
        })
    }
    pub fn reality(&self) -> Reality {
        Reality {
            uuid: self.uuid.clone(),
            reality_public: self.reality.public.clone(),
            sid: self.sid.clone(),
            path: self.path.clone(),
        }
    }
    fn xray(&self, cfg: &NodeConfig) -> serde_json::Value {
        let sni = &cfg.deployment.sni;
        json!({
        "log":{"loglevel":"warning","access":"none"},
        "inbounds":[{"listen":"::","port":XRAY_PORT,"protocol":"vless","settings":{"clients":[{"id":self.uuid}],"decryption":"none"},
            "streamSettings":{"network":"xhttp","security":"reality","realitySettings":{"target":format!("127.0.0.1:{}",vpn_domain::deployment::REALITY_TARGET_PORT),"serverNames":[sni],"privateKey":self.reality.private,"shortIds":[self.sid]},
            "xhttpSettings":{"mode":"auto","path":self.path}}}],"routing":{"domainStrategy":"IPIfNonMatch","rules":[{"type":"field","ip":["127.0.0.0/8","::1/128"],"outboundTag":"blocked"}]},"outbounds":[{"protocol":"freedom"},{"tag":"blocked","protocol":"blackhole"}]})
    }
}
pub fn initialize(d: &Disk, cfg: NodeConfig) -> Result<LinkOffer> {
    cfg.deployment.validate()?;
    if let Some(old) = d.maybe::<NodeConfig>("config.json")? {
        ensure!(
            old.role == cfg.role && old.deployment == cfg.deployment,
            "This volume is already bound to a different deployment"
        );
    }
    let identity = match d.maybe::<Identity>("identity.json")? {
        Some(v) => v,
        None => {
            let v = Identity::new(cfg.role)?;
            d.put("identity.json", &v)?;
            v
        }
    };
    d.put("config.json", &cfg)?;
    write(
        &d.xray.join("config.json"),
        &serde_json::to_vec(&identity.xray(&cfg))?,
        0o640,
    )?;
    Ok(LinkOffer {
        public: identity.tunnel.public,
        header: identity.link_header,
        psk: identity.link_psk,
    })
}
pub fn link(d: &Disk, peer: PeerLink) -> Result<()> {
    ensure!(
        [&peer.public, &peer.header, &peer.psk]
            .iter()
            .all(|k| keys::valid_key(k)),
        "Invalid inter-server keys"
    );
    if let Some(old) = d.maybe::<PeerLink>("link.json")? {
        ensure!(
            old.public == peer.public && old.header == peer.header && old.psk == peer.psk,
            "A different peer is already registered"
        );
    }
    d.put("link.json", &peer)
}
