use base64::{engine::general_purpose::STANDARD, Engine};
use std::fs;
use vpn_domain::{DeviceName, Group, Hosts, Language};
use vpn_platform::{
    backup, sharing,
    store::{self, Store},
};
#[test]
fn restore_v1_backup_and_preserve_conflicts() {
    // Cross-implementation AES-GCM/scrypt fixture with fictional SSH aliases.
    let fixture=STANDARD.decode("VFZQTi1CQUNLVVABMDEyMzQ1Njc4OUFCQ0RFRmZpeHR1cmVOb25jZVpP1p0aePD7fNNguzAFYAhQUIlKLlJa5TrkDlRpM1M7M+y0F0Jj8TMR2bcn7RcBXBQ97ikyZBuSk2F/gPalWxYQ").unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("old.tvpn");
    fs::write(&p, fixture).unwrap();
    let store = Store::new(tmp.path().join("private"));
    assert!(backup::restore(&store, &p, "wrong-password").is_err());
    assert!(!store.root().join("hosts.json").exists());
    assert_eq!(backup::restore(&store, &p, "fixtures-only").unwrap(), 1);
    assert_eq!(store.hosts().unwrap().unwrap().b, "qa-b");
    let mut h = store.hosts().unwrap().unwrap();
    h.b = "changed".into();
    store.save_hosts(&h).unwrap();
    assert!(backup::restore(&store, &p, "fixtures-only").is_err());
    assert_eq!(store.hosts().unwrap().unwrap().b, "changed");
}

#[test]
fn portable_profiles_follow_the_pair_when_the_ssh_file_moves() {
    let tmp = tempfile::tempdir().unwrap();
    let source = Store::new(tmp.path().join("source"));
    let h = Hosts {
        a: "qa-a".into(),
        b: "qa-b".into(),
        ssh_config: Some(tmp.path().join("old-ssh.conf")),
        ..Default::default()
    };
    source.save_hosts(&h).unwrap();
    source.set_language(Language::Ru).unwrap();
    let id = h.storage_id();
    let root = source.root().join("containers").join(&id);
    let plan = serde_json::json!({
        "format":2,"pair":"1234567890abcdef00",
        "a":{"v4":"192.0.2.10","v6":"2001:db8::10","tcp":443,"udp":1234},
        "b":{"v4":"192.0.2.20","v6":"2001:db8::20","tcp":443,"udp":1234},
        "relay_tcp":8443,"relay_udp":1236,"transit":51873,"sni":"example.org"
    });
    store::write_json(&root.join("deployment.json"), &plan).unwrap();
    store::write_json(&root.join("group.json"), &Group::Original).unwrap();
    let phone = DeviceName::parse("Семья-01").unwrap();
    let profile = root.join("original/guests").join(phone.key_id());
    store::write_json(&profile.join("name.json"), &phone.as_str()).unwrap();
    store::atomic(&profile.join("VPN.conf"), b"test profile").unwrap();
    let xray = b"vless://guest@vpn.example:443?security=reality\n";
    store::atomic(&profile.join("Xray.txt"), xray).unwrap();
    store::write_json(&root.join("dns.json"), &"94.140.14.14, 94.140.15.15").unwrap();
    source.remember_export_folder(tmp.path()).unwrap();
    source.remember_backup_folder(tmp.path()).unwrap();
    let archive = tmp.path().join("move.tvpn");
    backup::export(&source, &archive, "test-password", None).unwrap();
    backup::check_archive(&archive, Language::Ru).unwrap();
    let dest = Store::new(tmp.path().join("restored"));
    backup::restore(&dest, &archive, "test-password").unwrap();
    let restored = dest.hosts().unwrap().unwrap();
    assert_eq!(dest.language(), Language::Ru);
    assert_eq!(restored.storage_id(), id);
    assert!(restored.ssh_config.is_none());
    assert!(!dest.root().join("export-folder.json").exists());
    assert!(!dest.root().join("backup-folder.json").exists());
    let saved = dest
        .root()
        .join("containers")
        .join(&id)
        .join("original/guests")
        .join(phone.key_id());
    assert_eq!(
        store::load::<String>(&saved.join("name.json"))
            .unwrap()
            .as_deref(),
        Some(phone.as_str())
    );
    assert_eq!(fs::read(saved.join("VPN.conf")).unwrap(), b"test profile");
    assert_eq!(fs::read(saved.join("Xray.txt")).unwrap(), xray);
    assert_eq!(
        store::load::<String>(&dest.root().join("containers").join(&id).join("dns.json"))
            .unwrap()
            .as_deref(),
        Some("94.140.14.14, 94.140.15.15")
    );
    let replacement = tmp.path().join("new-ssh.conf");
    fs::write(&replacement, b"").unwrap();
    // Simulate the hosts.json an older controller left after importing this archive.
    dest.save_hosts(&Hosts {
        a: h.a.clone(),
        b: h.b.clone(),
        ..Default::default()
    })
    .unwrap();
    dest.set_language(Language::En).unwrap();
    backup::restore_with(&dest, &archive, "test-password", Some(&replacement), |_| {
        panic!("bound archive")
    })
    .unwrap();
    let restored = dest.hosts().unwrap().unwrap();
    assert_eq!(restored.ssh_config, Some(replacement));
    assert_eq!(dest.language(), Language::En);
    assert_eq!(restored.storage_id(), id);
    assert_eq!(
        store::load::<Group>(&dest.root().join("containers").join(id).join("group.json")).unwrap(),
        Some(Group::Original)
    );
}

#[test]
fn exporting_the_same_profile_is_repeatable_and_preserves_other_files() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("source.conf");
    let target = tmp.path().join("chosen folder").join("Телефон.conf");
    fs::write(&source, b"device one").unwrap();
    sharing::copy_profile(&source, &target).unwrap();
    sharing::copy_profile(&source, &target).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::{symlink, PermissionsExt};
        assert_eq!(
            fs::metadata(&target).unwrap().permissions().mode() & 0o077,
            0
        );
        let alias = tmp.path().join("my export folder");
        symlink(target.parent().unwrap(), &alias).unwrap();
        sharing::copy_profile(&source, &alias.join("copy.conf")).unwrap();
    }
    fs::write(&source, b"device two").unwrap();
    assert!(sharing::copy_profile(&source, &target).is_err());
    assert_eq!(fs::read(&target).unwrap(), b"device one");
}
