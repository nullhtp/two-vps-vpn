use super::*;
use vpn_domain::{
    deployment::{LinkOffer, PeerLink, PublicNode, FORMAT},
    keys::KeyPair,
};
fn config(role: Role) -> NodeConfig {
    let a = PublicNode {
        v4: "192.0.2.1".parse().unwrap(),
        v6: "2001:db8::a".parse().unwrap(),
        tcp: 443,
        udp: 1234,
    };
    let b = PublicNode {
        v4: "192.0.2.2".parse().unwrap(),
        v6: "2001:db8::b".parse().unwrap(),
        tcp: 443,
        udp: 1234,
    };
    NodeConfig {
        role,
        deployment: vpn_domain::deployment::Deployment {
            format: FORMAT,
            pair: "abcdef123456789000".into(),
            a,
            b,
            relay_tcp: 8443,
            relay_udp: 1235,
            transit: 51873,
            sni: "example.org".into(),
            direct_sni: None,
            dedicated_bridge: false,
        },
    }
}
#[test]
fn peer_dump_skips_interface_and_preserves_partial_counters() {
    let dump = concat!(
        "interface-private\tinterface-public\t1234\t0\textra\t1\t2\n",
        "active\tpsk\tendpoint\t10.0.0.3/32\t1234\t0\t18446744073709551615\toff\n",
        "partial\tpsk\t(none)\t(none)\t0\tbroken\t2\n",
        "short\tpsk\t(none)\t(none)\t31\n",
        "malformed\n\n"
    );
    let stats = peers::parse_dump(dump);
    assert_eq!(stats.len(), 3);
    let active = stats["active"];
    assert_eq!(
        (active.seen, active.rx_bytes, active.tx_bytes),
        (1234, Some(0), Some(u64::MAX))
    );
    let partial = stats["partial"];
    assert_eq!(
        (partial.seen, partial.rx_bytes, partial.tx_bytes),
        (0, None, Some(2))
    );
    let short = stats["short"];
    assert_eq!(
        (short.seen, short.rx_bytes, short.tx_bytes),
        (31, None, None)
    );
    assert!(peers::parse_dump("").is_empty());
}
#[test]
fn retries_reuse_keys_and_a_revoked_profile_cannot_register_itself() {
    let dir = tempfile::tempdir().unwrap();
    let disk = Disk {
        root: dir.path().join("state"),
        xray: dir.path().join("xray"),
        run: dir.path().join("run"),
    };
    let c = config(Role::B);
    let init = || {
        serde_json::from_value::<LinkOffer>(
            dispatch(&disk, Request::Initialize { config: c.clone() }).unwrap(),
        )
        .unwrap()
    };
    let identity = init();
    let next = init();
    assert_eq!(identity.public, next.public);
    assert_eq!(identity.header, next.header);
    let pair = c.deployment.pair.clone();
    let peer = PeerLink {
        public: KeyPair::generate().unwrap().public,
        psk: identity.psk.unwrap(),
        header: identity.header.unwrap(),
    };
    for _ in 0..2 {
        dispatch(
            &disk,
            Request::Link {
                pair: pair.clone(),
                peer: peer.clone(),
            },
        )
        .unwrap();
    }
    let issue = |name: &str, key: &str, existing| {
        dispatch(
            &disk,
            Request::Issue {
                pair: pair.clone(),
                name: name.into(),
                public: key.into(),
                existing,
            },
        )
    };
    let k = KeyPair::generate().unwrap();
    let grant = issue("Телефон", &k.public, false).unwrap();
    let copy = issue("телефон", &k.public, true).unwrap();
    assert_eq!(grant["psk"], copy["psk"]);
    assert_eq!(grant["address"], copy["address"]);
    let guest_uuid = grant["reality"]["uuid"].as_str().unwrap();
    assert_eq!(grant["reality"], copy["reality"]);
    let owner = KeyPair::generate().unwrap();
    let owner_grant = issue("Owner", &owner.public, false).unwrap();
    let owner_uuid = owner_grant["reality"]["uuid"].as_str().unwrap();
    assert_ne!(guest_uuid, owner_uuid);
    let other = KeyPair::generate().unwrap();
    let other_grant = issue("Laptop", &other.public, false).unwrap();
    let other_uuid = other_grant["reality"]["uuid"].as_str().unwrap();
    let clients = || {
        let config: Value =
            serde_json::from_slice(&std::fs::read(disk.xray.join("config.json")).unwrap()).unwrap();
        config["inbounds"][0]["settings"]["clients"]
            .as_array()
            .unwrap()
            .iter()
            .map(|client| client["id"].as_str().unwrap().to_owned())
            .collect::<BTreeSet<_>>()
    };
    init();
    assert_eq!(
        clients(),
        BTreeSet::from([
            guest_uuid.to_owned(),
            owner_uuid.to_owned(),
            other_uuid.to_owned()
        ])
    );
    let replacement = KeyPair::generate().unwrap();
    assert!(issue("Телефон", &replacement.public, false).is_err());
    let revoke = |name: &str, key: &str| {
        dispatch(
            &disk,
            Request::Revoke {
                pair: pair.clone(),
                name: name.to_string(),
                public: key.into(),
            },
        )
    };
    assert!(revoke("Телефон", &replacement.public).is_err());
    revoke("Телефон", &k.public).unwrap();
    assert_eq!(
        clients(),
        BTreeSet::from([owner_uuid.to_owned(), other_uuid.to_owned()])
    );
    assert!(issue("Телефон", &k.public, false).is_err());
    let new_grant = issue("Телефон", &replacement.public, false).unwrap();
    assert_ne!(grant["reality"]["uuid"], new_grant["reality"]["uuid"]);
    assert!(revoke("Телефон", &k.public).is_err());
    // A pre-upgrade peer keeps its WG key and receives an individual UUID on reopen.
    let mut legacy: Value = disk.read("devices.json").unwrap();
    legacy["active"]["laptop"]
        .as_object_mut()
        .unwrap()
        .remove("uuid");
    disk.put("devices.json", &legacy).unwrap();
    peers::recover(&disk, &c, &disk.read("identity.json").unwrap()).unwrap();
    assert!(!clients().contains(other_uuid));
    let migrated = issue("Laptop", &other.public, true).unwrap();
    assert_eq!(migrated["psk"], other_grant["psk"]);
    assert!(clients().contains(migrated["reality"]["uuid"].as_str().unwrap()));
    assert_eq!(
        migrated["reality"],
        issue("Laptop", &other.public, true).unwrap()["reality"]
    );
    assert!(revoke("Owner", &owner.public).is_err());
    assert!(dispatch(
        &disk,
        Request::Initialize {
            config: config(Role::A)
        }
    )
    .is_err());
}
