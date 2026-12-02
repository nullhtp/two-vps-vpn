use flate2::read::ZlibDecoder;
use std::{io::Read, path::PathBuf};
use vpn_domain::{
    batch_names, compose,
    deployment::{Deployment, Device, PublicNode, FORMAT},
    keys::KeyPair,
    profile, DeviceName, Hosts, Role,
};
#[test]
fn device_traffic_is_optional_on_the_wire() {
    let legacy = serde_json::json!({"name":"Phone","public":"key","owner":false,"seen":3});
    let device: Device = serde_json::from_value(legacy.clone()).unwrap();
    assert_eq!((device.rx_bytes, device.tx_bytes), (None, None));
    assert_eq!(serde_json::to_value(device).unwrap(), legacy);

    let mut current = legacy;
    current["rx_bytes"] = 0.into();
    current["tx_bytes"] = u64::MAX.into();
    let device: Device = serde_json::from_value(current.clone()).unwrap();
    assert_eq!(
        (device.rx_bytes, device.tx_bytes),
        (Some(0), Some(u64::MAX))
    );
    assert_eq!(serde_json::to_value(device).unwrap(), current);
}
#[test]
fn v1_names_and_fingerprints() {
    let hosts = Hosts {
        a: "admin@a".into(),
        b: "root@b".into(),
        a_port: Some(2201),
        ssh_config: Some(PathBuf::from("/x/путь")),
        ..Default::default()
    };
    assert_eq!(hosts.fingerprint(), "31dc057274bc419a5262c1ae");
    let names = batch_names("\u{feff} Straße Phone\nSTRASSE  Phone \nМама\nＭａｍａ\n").unwrap();
    assert_eq!(names.len(), 3);
    assert_eq!(DeviceName::parse("COM1").unwrap().filename(true), "_COM1");
    assert!(DeviceName::parse("../a").is_err());
}
#[test]
fn amnezia_wire_format() {
    let k = KeyPair::generate().unwrap();
    let other = KeyPair::generate().unwrap();
    assert_ne!(k.public, other.public);
    let conf = profile::AwgProfile {
        address: "10.20.0.2/32",
        private: &k.private,
        dns: "1.1.1.1, 8.8.8.8",
        server_public: &other.public,
        psk: &vpn_domain::keys::psk().unwrap(),
        endpoint: "192.0.2.10:1234",
        options: profile::defaults(&vpn_domain::keys::psk().unwrap()),
    }
    .render()
    .unwrap();
    let payload = profile::amnezia_payload("Тест", &conf).unwrap();
    let mut json = Vec::new();
    ZlibDecoder::new(&payload[4..])
        .read_to_end(&mut json)
        .unwrap();
    assert_eq!(
        u32::from_be_bytes(payload[..4].try_into().unwrap()) as usize,
        json.len()
    );
    let data: serde_json::Value = serde_json::from_slice(&json).unwrap();
    let embedded: serde_json::Value = serde_json::from_str(
        data["containers"][0]["awg"]["last_config"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(embedded["config"], conf);
    assert_eq!(embedded["client_priv_key"], k.private);
    assert_eq!(embedded["server_pub_key"], other.public);
    assert!(profile::share_link(&payload).starts_with("vpn://"));
    assert!(!profile::qr_chunks(&payload).unwrap().is_empty());
}
#[test]
fn container_boundaries() {
    let p = Deployment {
        format: FORMAT,
        pair: "1234567890abcdef00".into(),
        a: PublicNode {
            v4: "192.0.2.10".parse().unwrap(),
            v6: "2001:db8::10".parse().unwrap(),
            tcp: 443,
            udp: 1234,
        },
        b: PublicNode {
            v4: "192.0.2.20".parse().unwrap(),
            v6: "2001:db8::20".parse().unwrap(),
            tcp: 444,
            udp: 1235,
        },
        relay_tcp: 8443,
        relay_udp: 1236,
        transit: 51873,
        sni: "example.org".into(),
        direct_sni: None,
        dedicated_bridge: false,
    };
    for role in [Role::A, Role::B] {
        let doc = compose::project(&p, role).unwrap();
        let svc = &doc["services"];
        let gateway = &svc["gateway"];
        assert_eq!(gateway["cap_add"], serde_json::json!(["NET_ADMIN"]));
        assert_eq!(gateway["ports"].as_array().unwrap().len(), 5);
        for service in svc.as_object().unwrap().values() {
            assert_eq!(service["read_only"], true);
            assert_eq!(service["cap_drop"], serde_json::json!(["ALL"]));
            assert!(service.get("privileged").is_none());
        }
        assert_eq!(svc["xray"]["network_mode"], "service:gateway");
        let nginx = compose::relay_config(&p, role);
        assert!(nginx.contains("listen 127.0.0.1:"));
        assert_eq!(nginx.contains("[2001:db8::20]:444"), role == Role::A);
        assert_eq!(
            doc["networks"]["uplink"]["driver_opts"]["com.docker.network.host_ipv6"],
            p.node(role).v6.to_string()
        );
    }
    let legacy = serde_json::to_value(&p).unwrap();
    assert!(legacy.get("direct_sni").is_none());
    assert!(legacy.get("dedicated_bridge").is_none());
    let mut adopted: Deployment = serde_json::from_value(legacy).unwrap();
    adopted.direct_sni = Some("entry.example.org".into());
    adopted.dedicated_bridge = true;
    for (role, expected) in [(Role::A, "entry.example.org"), (Role::B, "example.org")] {
        assert_eq!(adopted.node_config(role).deployment.sni, expected);
        assert!(compose::relay_config(&adopted, role).contains(&format!("{expected}:443")));
        let doc = compose::project(&adopted, role).unwrap();
        assert_eq!(
            doc["networks"]["uplink"]["driver_opts"]["com.docker.network.bridge.name"],
            "br-vpnaccess"
        );
        let stored = serde_json::to_value(adopted.node_config(role)).unwrap();
        assert!(stored["deployment"].get("direct_sni").is_none());
        assert!(stored["deployment"].get("dedicated_bridge").is_none());
    }
    adopted.direct_sni = Some("127.0.0.1".into());
    assert!(adopted.validate().is_err());
}
