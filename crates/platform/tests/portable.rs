use base64::{engine::general_purpose::STANDARD, Engine};
use std::fs;
use vpn_platform::{backup, store::Store};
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
