//! v1/v2 encrypted backups. The entire manifest is authenticated before any restore write.
use crate::store::{atomic, private_dir, Store};
use aes_gcm::{
    aead::{Aead, KeyInit, Payload},
    Aes256Gcm, Nonce,
};
use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use scrypt::{scrypt, Params};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};
use vpn_domain::{deployment::Deployment, digest, hosts::hex_id, DeviceName, Hosts, Language};
use walkdir::WalkDir;
use zeroize::Zeroizing;

const MAGIC: &[u8] = b"TVPN-BACKUP";
const LIMIT: u64 = 48 << 20;
type Files = BTreeMap<String, String>;
fn owner(s: &str) -> bool {
    matches!(
        s,
        "A-AmneziaVPN.conf"
            | "A-AWG31.conf"
            | "A-Xray.txt"
            | "B-AmneziaVPN.conf"
            | "B-AWG31.conf"
            | "B-Xray.txt"
    )
}
fn idfile(s: &str, n: usize) -> bool {
    s.strip_suffix(".json").is_some_and(|v| hex_id(v, n))
}
fn allowed(s: &str) -> bool {
    if s.len() > 240
        || s.contains(['\\', ':', '\0'])
        || s.split('/').any(|p| p.is_empty() || p == "." || p == "..")
    {
        return false;
    }
    let parts: Vec<_> = s.split('/').collect();
    match parts.as_slice() {
        ["hosts.json" | "language.json"] => true,
        ["direct-entry", id] => idfile(id, 24),
        ["entry-keys", pair, id] => hex_id(pair, 18) && idfile(id, 64),
        ["owner-profiles", file] => owner(file),
        [pair, "device.json"] => hex_id(pair, 18),
        [pair, "profiles", file] => hex_id(pair, 18) && owner(file),
        [pair, "direct-profiles", file] => {
            hex_id(pair, 18) && (*file == ".vpn-entry-pair" || owner(file))
        }
        ["access", machine, "keys", id] => hex_id(machine, 18) && idfile(id, 64),
        ["access", machine, "profiles", device, "VPN.conf"] => {
            hex_id(machine, 18)
                && DeviceName::parse(device.trim_start_matches('_'))
                    .is_ok_and(|n| n.filename(true) == *device || n.as_str() == *device)
        }
        ["containers", pair, "deployment.json" | "group.json" | "dns.json"] => hex_id(pair, 24),
        ["containers", pair, "direct" | "original", "keys", id] => {
            hex_id(pair, 24) && idfile(id, 64)
        }
        ["containers", pair, "direct" | "original", "profiles", file] => {
            hex_id(pair, 24) && owner(file)
        }
        ["containers", pair, "direct" | "original", "guests", id, "VPN.conf" | "name.json" | "Xray.txt"] => {
            hex_id(pair, 24) && hex_id(id, 64)
        }
        _ => false,
    }
}
fn safe(root: &Path, name: &str) -> Result<PathBuf> {
    ensure!(allowed(name), "Unrecognized file in backup: {name}");
    let mut p = root.to_owned();
    for part in name.split('/') {
        p.push(part);
        if let Ok(md) = fs::symlink_metadata(&p) {
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                ensure!(
                    md.file_attributes() & 0x400 == 0,
                    "A backup path contains a link."
                );
            }
            ensure!(
                !md.file_type().is_symlink(),
                "A backup path contains a link."
            );
        }
    }
    Ok(p)
}
fn sanitized(name: &str, bytes: Vec<u8>) -> Result<Vec<u8>> {
    if name.ends_with("/dns.json") {
        let dns: String = serde_json::from_slice(&bytes)?;
        return Ok(serde_json::to_vec(&vpn_domain::profile::client_dns(&dns)?)?);
    }
    if name.ends_with("/Xray.txt") {
        vpn_domain::profile::vless_uri(std::str::from_utf8(&bytes)?)?;
    }
    if name.ends_with("/name.json") {
        let label: String = serde_json::from_slice(&bytes)?;
        let device = DeviceName::parse(&label)?;
        ensure!(
            name.rsplit('/').nth(1) == Some(device.key_id().as_str()),
            "Invalid saved device name"
        );
        return Ok(serde_json::to_vec(device.as_str())?);
    }
    if name == "language.json" {
        return Ok(serde_json::to_vec(&serde_json::from_slice::<Language>(
            &bytes,
        )?)?);
    }
    if name == "hosts.json" {
        let mut h: Hosts = serde_json::from_slice(&bytes)?;
        h.validate()?;
        let id = h.storage_id();
        h.ssh_config = None;
        h.profile_store = (id != h.fingerprint()).then_some(id);
        let mut out = serde_json::to_value(h)?;
        out.as_object_mut().unwrap().remove("ssh_config");
        return Ok(serde_json::to_vec(&out)?);
    }
    if name.starts_with("direct-entry/") {
        let obj: Value = serde_json::from_slice(&bytes)?;
        let mut v = json!({});
        let pair = obj["pair"].as_str().unwrap_or("");
        ensure!(hex_id(pair, 18), "Invalid direct entry identity");
        v["pair"] = json!(pair);
        v["primary"] = json!(match obj.get("primary") {
            Some(p) => p.as_bool().context("Invalid profile selection")?,
            None => true,
        });
        for k in ["a4", "b4", "a6", "b6"] {
            let ip = obj[k]
                .as_str()
                .context("Invalid IP address")?
                .parse::<std::net::IpAddr>()?;
            ensure!(ip.is_ipv4() == k.ends_with('4'), "Invalid IP family");
            v[k] = json!(ip);
        }
        for k in ["site", "usertcp", "userudp"] {
            v[k] = json!(vpn_domain::profile::port(&obj, k)?);
        }
        let sni = obj["sni"].as_str().context("Invalid SNI")?;
        ensure!(vpn_domain::routing::destination(sni)? == sni, "Invalid SNI");
        v["sni"] = json!(sni);
        return Ok(serde_json::to_vec(&v)?);
    }
    if name.ends_with("/deployment.json") {
        let p: Deployment = serde_json::from_slice(&bytes)?;
        p.validate()?;
    }
    Ok(bytes)
}
fn gather(store: &Store, extra: Option<&Path>) -> Result<Files> {
    let root = store.root();
    let mut found = BTreeMap::<String, PathBuf>::new();
    for entry in WalkDir::new(root)
        .follow_links(false)
        .max_depth(7)
        .into_iter()
        .filter_entry(|e| {
            e.depth() != 1
                || !matches!(
                    e.file_name().to_str(),
                    Some("cache" | "app-updates" | ".restore-pending")
                )
        })
    {
        let e = entry?;
        let name = e
            .path()
            .strip_prefix(root)?
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        if allowed(&name) {
            let p = safe(root, &name)?;
            if e.file_type().is_file() {
                found.insert(name, p);
            }
        } else if e.depth() == 2
            && !e.file_type().is_symlink()
            && e.file_name() == "owner-location.json"
        {
            let pair = e
                .path()
                .parent()
                .unwrap()
                .file_name()
                .unwrap()
                .to_string_lossy();
            if hex_id(&pair, 18) {
                let path: PathBuf = serde_json::from_slice(&fs::read(e.path())?)?;
                add_owner(&mut found, &path, &format!("{pair}/profiles"))?;
            }
        }
    }
    let pointers: Vec<_> = found
        .iter()
        .filter(|(k, _)| k.starts_with("direct-entry/"))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    for (name, path) in pointers {
        let raw = fs::read(path)?;
        let obj: Value = serde_json::from_slice(&raw)?;
        let clean: Value = serde_json::from_slice(&sanitized(&name, raw)?)?;
        let pair = clean["pair"].as_str().unwrap();
        let dir = obj["folder"]
            .as_str()
            .map(PathBuf::from)
            .unwrap_or_else(|| root.join(pair).join("direct-profiles"));
        let marker = dir.join(".vpn-entry-pair");
        if fs::symlink_metadata(&marker).is_ok_and(|m| m.is_file())
            && fs::read_to_string(&marker)? == pair
        {
            found.insert(format!("{pair}/direct-profiles/.vpn-entry-pair"), marker);
            add_owner(&mut found, &dir, &format!("{pair}/direct-profiles"))?;
        }
    }
    if let Some(path) = extra {
        ensure!(
            add_owner(&mut found, path, "owner-profiles")? > 0,
            "The selected folder contains no owner profiles."
        );
    }
    ensure!(
        !found.is_empty() && found.len() <= 10_000,
        "Invalid number of backup files"
    );
    let mut bytes = 0;
    let mut files = Files::new();
    for (name, path) in found {
        bytes += fs::metadata(&path)?.len();
        ensure!(bytes <= LIMIT / 2, "Backup exceeds size limit");
        files.insert(
            name.clone(),
            STANDARD.encode(sanitized(&name, fs::read(path)?)?),
        );
    }
    Ok(files)
}
fn add_owner(files: &mut BTreeMap<String, PathBuf>, dir: &Path, prefix: &str) -> Result<usize> {
    if !dir.is_dir() {
        return Ok(0);
    }
    ensure!(
        !fs::symlink_metadata(dir)?.is_symlink(),
        "Linked profile folder"
    );
    let mut n = 0;
    for e in fs::read_dir(dir)? {
        let e = e?;
        let name = e.file_name().to_string_lossy().to_string();
        if owner(&name) {
            ensure!(e.file_type()?.is_file(), "Linked owner profile");
            files.entry(format!("{prefix}/{name}")).or_insert(e.path());
            n += 1;
        }
    }
    Ok(n)
}
fn cipher(pass: &str, salt: &[u8]) -> Result<Aes256Gcm> {
    let mut key = Zeroizing::new([0u8; 32]);
    scrypt(
        pass.as_bytes(),
        salt,
        &Params::new(16, 8, 1, 32).map_err(|_| anyhow::anyhow!("Invalid KDF parameters"))?,
        &mut *key,
    )
    .map_err(|_| anyhow::anyhow!("Invalid backup key"))?;
    Ok(Aes256Gcm::new((&*key).into()))
}
pub fn export(store: &Store, path: &Path, pass: &str, extra: Option<&Path>) -> Result<usize> {
    ensure!(
        pass.chars().count() >= 10,
        "Use a backup password of at least 10 characters."
    );
    let _lock = store.lock()?;
    finish(store)?;
    let mut files = gather(store, extra)?;
    if let Some(h) = store.hosts()? {
        let id = h.storage_id();
        if files.contains_key(&format!("containers/{id}/deployment.json")) {
            let encoded = files
                .get_mut("hosts.json")
                .context("Missing SSH addresses")?;
            let mut portable: Value = serde_json::from_slice(&STANDARD.decode(&*encoded)?)?;
            portable["profile_store"] = json!(id);
            *encoded = STANDARD.encode(serde_json::to_vec(&portable)?);
        }
    }
    let mut header = MAGIC.to_vec();
    header.push(
        if files
            .keys()
            .any(|n| n.starts_with("containers/") || n == "language.json")
        {
            2
        } else {
            1
        },
    );
    let salt = vpn_domain::keys::random::<16>()?;
    let nonce = vpn_domain::keys::random::<12>()?;
    header.extend(salt);
    header.extend(nonce);
    let encrypted = cipher(pass, &salt)?
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                aad: &header,
                msg: &serde_json::to_vec(&files)?,
            },
        )
        .map_err(|_| anyhow::anyhow!("Encryption failed"))?;
    let mut f =
        tempfile::NamedTempFile::new_in(path.parent().context("Backup path has no parent")?)?;
    f.write_all(&header)?;
    f.write_all(&encrypted)?;
    f.as_file().sync_all()?;
    f.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(files.len())
}
/// Older controllers could restore all keys but leave hosts.json pointing at a
/// nonexistent deployment. Only that orphaned binding may be replaced.
fn check_existing(store: &Store, name: &str, path: &Path, incoming: &[u8]) -> Result<bool> {
    if !path.try_exists()? || name == "language.json" {
        return Ok(false);
    }
    let existing = fs::read(path)?;
    if existing == incoming {
        return Ok(false);
    }
    if name == "hosts.json" {
        let old: Hosts = serde_json::from_slice(&existing)?;
        let next: Hosts = serde_json::from_slice(incoming)?;
        if old.ssh_config.is_none()
            && old.profile_store.is_none()
            && next.profile_store.is_some()
            && old.same_endpoints(&next)
            && !store
                .root()
                .join("containers")
                .join(old.storage_id())
                .join("deployment.json")
                .try_exists()?
        {
            return Ok(true);
        }
    }
    ensure!(
        sanitized(name, existing)? == sanitized(name, incoming.to_vec())?,
        "Conflicting existing file: {name}"
    );
    Ok(false)
}
fn finish(store: &Store) -> Result<()> {
    let root = store.root();
    let dir = root.join(".restore-pending");
    if !dir.try_exists()? {
        return Ok(());
    }
    ensure!(
        fs::symlink_metadata(&dir)?.is_dir()
            && fs::symlink_metadata(dir.join("manifest"))?.is_file(),
        "Invalid restore transaction"
    );
    let manifest: Files = serde_json::from_slice(&fs::read(dir.join("manifest"))?)?;
    let mut rebind_hosts = false;
    for (name, hash) in &manifest {
        let path = safe(root, name)?;
        ensure!(
            hex_id(hash, 64) && fs::symlink_metadata(dir.join(hash))?.is_file(),
            "Invalid staging file"
        );
        let raw = fs::read(dir.join(hash))?;
        ensure!(digest(&raw) == *hash, "Damaged staging file");
        rebind_hosts |= check_existing(store, name, &path, &raw)?;
    }
    for (name, hash) in manifest {
        let path = safe(root, &name)?;
        if name == "hosts.json" && rebind_hosts {
            atomic(&path, &fs::read(dir.join(hash))?)?;
        } else if !path.exists() {
            private_dir(path.parent().unwrap())?;
            fs::hard_link(dir.join(hash), path)?;
        }
    }
    let temp = tempfile::tempdir_in(root)?;
    fs::rename(dir, temp.path().join("done"))?;
    Ok(())
}
pub fn restore(store: &Store, path: &Path, pass: &str) -> Result<usize> {
    restore_with(store, path, pass, None, |_| {
        bail!("Choose the active server pair in the Restore menu")
    })
}

/// Older v2 archives omitted the active SSH fingerprint. Resolve it from their
/// authenticated manifests before publishing any files to the state directory.
fn bind_profiles(
    files: &mut Files,
    config: Option<&Path>,
    choose: impl FnOnce(&[(String, Deployment)]) -> Result<String>,
) -> Result<()> {
    let Some(encoded) = files.get("hosts.json") else {
        return Ok(());
    };
    let mut h: Hosts = serde_json::from_slice(&STANDARD.decode(encoded)?)?;
    h.validate()?;
    h.ssh_config = None;
    let mut pairs = Vec::new();
    for (name, encoded) in files.iter() {
        if let ["containers", id, "deployment.json"] =
            name.split('/').collect::<Vec<_>>().as_slice()
        {
            ensure!(hex_id(id, 24), "Invalid profile directory identity");
            let deployment: Deployment = serde_json::from_slice(&STANDARD.decode(encoded)?)?;
            deployment.validate()?;
            pairs.push((id.to_string(), deployment));
        }
    }
    if pairs.is_empty() {
        return Ok(());
    }
    if let Some(id) = &h.profile_store {
        ensure!(
            pairs.iter().any(|(key, _)| key == id),
            "The active deployment is missing from the backup"
        );
        return Ok(());
    }
    let default = h.fingerprint();
    let mut transport = h.clone();
    transport.ssh_config = config.map(Path::to_owned);
    let transport_id = transport.fingerprint();
    let id = if config.is_some() && pairs.iter().any(|(id, _)| id == &transport_id) {
        transport_id
    } else if pairs.len() == 1 {
        pairs[0].0.clone()
    } else {
        let id = choose(&pairs)?;
        ensure!(
            pairs.iter().any(|(key, _)| key == &id),
            "Unknown server pair"
        );
        id
    };
    h.profile_store = (id != default).then_some(id);
    files.insert(
        "hosts.json".into(),
        STANDARD.encode(serde_json::to_vec(&h)?),
    );
    Ok(())
}

fn valid_header(prefix: &[u8], length: u64) -> bool {
    length >= (MAGIC.len() + 1 + 28 + 16) as u64
        && prefix.starts_with(MAGIC)
        && matches!(prefix.get(MAGIC.len()), Some(1 | 2))
}
pub fn check_archive(path: &Path, l: Language) -> Result<()> {
    let metadata = fs::metadata(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => anyhow::anyhow!(
            "{}",
            l.pick(
                "File not found. Choose another file.",
                "Файл не найден. Выберите другой файл."
            )
        ),
        _ => anyhow::Error::new(e)
            .context(l.pick("Cannot read this path", "Не удалось прочитать этот путь")),
    })?;
    ensure!(
        metadata.is_file(),
        "{}",
        l.pick("Choose a file, not a folder.", "Выберите файл архива.")
    );
    ensure!(
        metadata.len() <= LIMIT,
        "{}",
        l.pick(
            "Backup exceeds the size limit.",
            "Файл превышает допустимый размер резервной копии."
        )
    );
    let mut header = [0; MAGIC.len() + 1];
    let mut file = fs::File::open(path)
        .context(l.pick("Cannot open the backup", "Не удалось открыть архив"))?;
    ensure!(
        metadata.len() >= header.len() as u64,
        "{}",
        l.pick(
            "Choose an encrypted VPN Access backup.",
            "Выберите зашифрованную копию VPN Access."
        )
    );
    file.read_exact(&mut header)?;
    ensure!(
        valid_header(&header, metadata.len()),
        "{}",
        l.pick(
            "Choose an encrypted VPN Access backup.",
            "Выберите зашифрованную копию VPN Access."
        )
    );
    Ok(())
}
pub fn restore_with(
    store: &Store,
    path: &Path,
    pass: &str,
    config: Option<&Path>,
    choose: impl FnOnce(&[(String, Deployment)]) -> Result<String>,
) -> Result<usize> {
    if let Some(path) = config {
        ensure!(
            path.is_file(),
            "SSH configuration file not found: {}",
            path.display()
        );
    }
    ensure!(
        fs::metadata(path)?.len() <= LIMIT,
        "Backup exceeds size limit"
    );
    let mut data = Vec::new();
    fs::File::open(path)?
        .take(LIMIT + 1)
        .read_to_end(&mut data)?;
    ensure!(data.len() as u64 <= LIMIT, "Backup exceeds size limit");
    let start = MAGIC.len() + 1;
    let size = start + 28;
    ensure!(
        valid_header(&data, data.len() as u64),
        "Choose a VPN Access encrypted backup."
    );
    let plain = cipher(pass, &data[start..start + 16])?
        .decrypt(
            Nonce::from_slice(&data[start + 16..size]),
            Payload {
                aad: &data[..size],
                msg: &data[size..],
            },
        )
        .map_err(|_| anyhow::anyhow!("Incorrect password or damaged backup."))?;
    let mut files: Files = serde_json::from_slice(&plain)?;
    ensure!(
        !files.is_empty() && files.len() <= 10_000,
        "Invalid backup file list"
    );
    bind_profiles(&mut files, config, choose)?;
    let set_config = config.filter(|_| files.contains_key("hosts.json"));
    let _lock = store.lock()?;
    finish(store)?;
    let root = store.root();
    let temp = tempfile::tempdir_in(root)?;
    let stage = temp.path().join("new");
    private_dir(&stage)?;
    let mut names = HashSet::new();
    let mut manifest = Files::new();
    for (name, encoded) in files {
        let target = safe(root, &name)?;
        ensure!(names.insert(name.to_lowercase()), "Duplicate backup path");
        let bytes = sanitized(&name, STANDARD.decode(encoded)?)?;
        check_existing(store, &name, &target, &bytes)?;
        let hash = digest(&bytes);
        let part = stage.join(&hash);
        if !part.exists() {
            atomic(&part, &bytes)?;
        }
        manifest.insert(name, hash);
    }
    atomic(&stage.join("manifest"), &serde_json::to_vec(&manifest)?)?;
    fs::rename(stage, root.join(".restore-pending"))?;
    finish(store)?;
    if let Some(path) = set_config {
        let mut h = store.hosts()?.context("Missing restored SSH addresses")?;
        h.profile_store = Some(h.storage_id());
        h.ssh_config = Some(std::path::absolute(path)?);
        store.save_hosts(&h)?;
    }
    Ok(manifest.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_guest_links_and_dns_settings() {
        assert!(sanitized("guests/id/Xray.txt", b"vless://u@a:443\nextra".to_vec()).is_err());
        for dns in ["", "8.8.8.8, garbage", "1.1.1.1,2.2.2.2,3.3.3.3,4.4.4.4"] {
            assert!(sanitized("pair/dns.json", serde_json::to_vec(dns).unwrap()).is_err());
        }
    }

    #[test]
    fn old_archives_recover_one_pair_and_ask_when_aliases_are_ambiguous() {
        let hosts = Hosts {
            a: "qa-a".into(),
            b: "qa-b".into(),
            ..Default::default()
        };
        let other = "abcdef0123456789abcdef01";
        let plan = json!({"format":2,"pair":"1234567890abcdef00",
            "a":{"v4":"192.0.2.10","v6":"2001:db8::10","tcp":443,"udp":1234},
            "b":{"v4":"192.0.2.20","v6":"2001:db8::20","tcp":443,"udp":1234},
            "relay_tcp":8443,"relay_udp":1236,"transit":51873,"sni":"example.org"});
        let plan = STANDARD.encode(serde_json::to_vec(&plan).unwrap());
        let original = STANDARD.encode(serde_json::to_vec(&hosts).unwrap());
        let mut files = Files::from([
            ("hosts.json".into(), original.clone()),
            (format!("containers/{other}/deployment.json"), plan.clone()),
        ]);
        bind_profiles(&mut files, None, |_| panic!("only one deployment")).unwrap();
        let read = |f: &Files| {
            serde_json::from_slice::<Hosts>(&STANDARD.decode(&f["hosts.json"]).unwrap())
                .unwrap()
                .storage_id()
        };
        assert_eq!(read(&files), other);
        files.insert("hosts.json".into(), original);
        files.insert(
            format!("containers/{}/deployment.json", hosts.fingerprint()),
            plan,
        );
        bind_profiles(&mut files, None, |pairs| {
            assert_eq!(pairs.len(), 2);
            Ok(other.into())
        })
        .unwrap();
        assert_eq!(read(&files), other);
    }
}
