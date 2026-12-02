//! Wire formats consumed by AmneziaVPN, native AmneziaWG and Xray clients.
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use flate2::{write::ZlibEncoder, Compression};
use serde_json::{json, Value};
use std::{collections::BTreeMap, fmt::Write as _, io::Write};
use url::form_urlencoded;

pub const AWG_DEFAULTS: &[(&str, &str)] = &[
    ("Jc", "5"),
    ("Jmin", "10"),
    ("Jmax", "50"),
    ("S1", "12"),
    ("S2", "12"),
    ("S3", "12"),
    ("S4", "12"),
    ("H1", "1"),
    ("H2", "2"),
    ("H3", "3"),
    ("H4", "4"),
    ("ContentPaddingAddition", "16-64"),
    ("RekeyAfterTime", "105-125"),
    ("RekeyTimeout", "4-6"),
    ("RejectAfterTime", "170-190"),
    ("KeepaliveTimeout", "9-12"),
    ("MaxHandshakeAttempts", "16-20"),
    ("RandomTrailers", "on"),
    ("DisableCookies", "off"),
];
fn awg_option(key: &str) -> bool {
    AWG_DEFAULTS.iter().any(|(k, _)| *k == key)
        || matches!(
            key,
            "HeaderProtectionKey" | "I1" | "I2" | "I3" | "I4" | "I5"
        )
}
pub fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .with_context(|| format!("Missing field {key}"))
}
pub fn port(v: &Value, k: &str) -> Result<u16> {
    let n = v
        .get(k)
        .and_then(Value::as_u64)
        .with_context(|| format!("Missing port {k}"))?;
    u16::try_from(n)
        .ok()
        .filter(|&x| x > 0)
        .with_context(|| format!("Invalid port {k}"))
}

pub struct AwgProfile<'a> {
    pub address: &'a str,
    pub private: &'a str,
    pub dns: &'a str,
    pub server_public: &'a str,
    pub psk: &'a str,
    pub endpoint: &'a str,
    pub options: BTreeMap<String, String>,
}
impl AwgProfile<'_> {
    pub fn render(&self) -> Result<String> {
        let mut out = String::from("[Interface]\n");
        let mut fields = vec![
            ("Address", self.address),
            ("PrivateKey", self.private),
            ("DNS", self.dns),
            ("MTU", "1280"),
        ];
        fields.extend(
            self.options
                .iter()
                .filter(|(k, _)| awg_option(k))
                .map(|(k, v)| (k.as_str(), v.as_str())),
        );
        fn line(out: &mut String, k: &str, v: &str) -> Result<()> {
            ensure!(
                !v.is_empty() && !v.chars().any(char::is_control),
                "Invalid configuration field {k}"
            );
            writeln!(out, "{k} = {v}")?;
            Ok(())
        }
        for (k, v) in fields {
            line(&mut out, k, v)?
        }
        out.push_str("\n[Peer]\n");
        for (k, v) in [
            ("PublicKey", self.server_public),
            ("PresharedKey", self.psk),
            ("Endpoint", self.endpoint),
            ("AllowedIPs", "0.0.0.0/0, ::/0"),
            ("PersistentKeepalive", "25"),
        ] {
            line(&mut out, k, v)?
        }
        Ok(out)
    }
}
pub fn defaults(header: &str) -> BTreeMap<String, String> {
    AWG_DEFAULTS
        .iter()
        .copied()
        .chain([("HeaderProtectionKey", header)])
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

pub fn reality_link(endpoint: &str, sni: &str, server: &Value, tag: &str) -> Result<String> {
    let query = form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("encryption", "none"),
            ("security", "reality"),
            ("type", "xhttp"),
            ("sni", sni),
            ("fp", "chrome"),
            ("pbk", text(server, "reality_public")?),
            ("sid", text(server, "sid")?),
            ("path", text(server, "path")?),
            ("mode", "auto"),
        ])
        .finish();
    let tag = form_urlencoded::byte_serialize(tag.as_bytes())
        .collect::<String>()
        .replace('+', "%20");
    Ok(format!(
        "vless://{}@{endpoint}?{query}#{tag}\n",
        text(server, "uuid")?
    ))
}
pub fn vless_uri(text: &str) -> Result<&str> {
    let link = text
        .strip_suffix("\r\n")
        .or_else(|| text.strip_suffix('\n'))
        .unwrap_or(text);
    ensure!(
        link.starts_with("vless://") && !link.chars().any(|c| c.is_whitespace() || c.is_control()),
        "Invalid VLESS link"
    );
    let parsed = url::Url::parse(link).context("Invalid VLESS link")?;
    ensure!(
        parsed.has_host() && !parsed.username().is_empty() && parsed.port().is_some(),
        "Invalid VLESS endpoint"
    );
    Ok(link)
}
pub const DEFAULT_DNS: &str = "1.1.1.1, 8.8.8.8";
pub fn client_dns(input: &str) -> Result<String> {
    let fields: Vec<_> = input.split(',').collect();
    ensure!(
        (1..=3).contains(&fields.len()),
        "Enter one to three IPv4 DNS addresses"
    );
    fields
        .iter()
        .map(|s| {
            s.trim()
                .parse::<std::net::Ipv4Addr>()
                .map(|ip| ip.to_string())
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|ips| ips.join(", "))
        .context("Invalid IPv4 DNS address")
}
pub fn sections(conf: &str) -> Result<BTreeMap<String, BTreeMap<String, String>>> {
    let mut result = BTreeMap::<String, BTreeMap<String, String>>::new();
    let mut section = String::new();
    for raw in conf.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            ensure!(
                result.insert(name.to_string(), BTreeMap::new()).is_none(),
                "Duplicate configuration section"
            );
            section = name.to_string();
            continue;
        }
        let (k, v) = line.split_once('=').context("Invalid profile line")?;
        ensure!(
            result
                .get_mut(&section)
                .context("Expected a profile section")?
                .insert(k.trim().to_owned(), v.trim().to_owned())
                .is_none(),
            "Duplicate configuration field"
        );
    }
    Ok(result)
}
pub fn amnezia_payload(name: &str, conf: &str) -> Result<Vec<u8>> {
    let parsed = sections(conf)?;
    let interface = parsed.get("Interface").context("Missing Interface")?;
    let peer = parsed.get("Peer").context("Missing Peer")?;
    let get = |section: &BTreeMap<String, String>, key: &str| {
        section
            .get(key)
            .cloned()
            .with_context(|| format!("Missing {key}"))
    };
    let endpoint = get(peer, "Endpoint")?;
    let (host, port) = endpoint.rsplit_once(':').context("Invalid Endpoint")?;
    let number = port.parse::<u16>()?;
    ensure!(number > 0 && !host.is_empty(), "Invalid Endpoint");
    let dns = get(interface, "DNS")?;
    let dns: Vec<_> = dns.split(',').map(str::trim).collect();
    let allowed = get(peer, "AllowedIPs")?;
    let mut client = json!({"config":conf,"hostName":host,"port":number,"client_priv_key":get(interface,"PrivateKey")?,
        "client_ip":get(interface,"Address")?,"server_pub_key":get(peer,"PublicKey")?,"psk_key":get(peer,"PresharedKey")?,
        "allowed_ips":allowed.split(',').map(str::trim).collect::<Vec<_>>(),"mtu":get(interface,"MTU")?,"persistent_keep_alive":get(peer,"PersistentKeepalive")?});
    for (k, v) in interface.iter().filter(|(k, _)| awg_option(k)) {
        client[k] = json!(v);
    }
    let guest = json!({"containers":[{"container":"amnezia-awg","awg":{"last_config":client.to_string(),"isThirdPartyConfig":true,"port":port,"transport_proto":"udp"}}],
        "defaultContainer":"amnezia-awg","description":name,"hostName":host,"dns1":dns.first(),"dns2":dns.last()});
    let bytes = serde_json::to_vec(&guest)?;
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::new(8));
    encoder.write_all(&bytes)?;
    let mut out = u32::try_from(bytes.len())?.to_be_bytes().to_vec();
    out.extend(encoder.finish()?);
    Ok(out)
}
pub fn share_link(payload: &[u8]) -> String {
    format!("vpn://{}", URL_SAFE_NO_PAD.encode(payload))
}
pub fn qr_chunks(payload: &[u8]) -> Result<Vec<String>> {
    let count = u8::try_from(payload.chunks(850).len())?;
    ensure!(count > 0, "Empty QR payload");
    Ok(payload
        .chunks(850)
        .enumerate()
        .map(|(index, chunk)| {
            let mut out = 1984i16.to_be_bytes().to_vec();
            out.extend([count, index as u8]);
            out.extend((chunk.len() as u32).to_be_bytes());
            out.extend(chunk);
            URL_SAFE_NO_PAD.encode(out)
        })
        .collect())
}
