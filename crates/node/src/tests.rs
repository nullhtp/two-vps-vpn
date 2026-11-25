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
    assert!(grant["reality"].is_null());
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
    assert!(issue("Телефон", &k.public, false).is_err());
    assert!(issue("Телефон", &replacement.public, false).is_ok());
    assert!(revoke("Телефон", &k.public).is_err());
    let owner = KeyPair::generate().unwrap();
    assert!(issue("Owner", &owner.public, false).unwrap()["reality"].is_object());
    assert!(revoke("Owner", &owner.public).is_err());
    assert!(dispatch(
        &disk,
        Request::Initialize {
            config: config(Role::A)
        }
    )
    .is_err());
}
