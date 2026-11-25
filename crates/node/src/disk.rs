use anyhow::{ensure, Context, Result};
use fs2::FileExt;
use serde::{de::DeserializeOwned, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};
pub struct Disk {
    pub root: PathBuf,
    pub run: PathBuf,
    pub xray: PathBuf,
}
impl Disk {
    pub fn system() -> Self {
        Self {
            root: "/var/lib/vpn-access".into(),
            run: "/run/vpn".into(),
            xray: "/etc/vpn-xray".into(),
        }
    }
    pub fn lock(&self) -> Result<File> {
        fs::create_dir_all(&self.root)?;
        fs::create_dir_all(&self.run)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&self.root, fs::Permissions::from_mode(0o700))?;
        }
        let f = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.root.join("state.lock"))?;
        f.lock_exclusive()?;
        Ok(f)
    }
    pub fn read<T: DeserializeOwned>(&self, name: &str) -> Result<T> {
        Ok(serde_json::from_slice(
            &fs::read(self.root.join(name)).with_context(|| format!("Missing {name}"))?,
        )?)
    }
    pub fn maybe<T: DeserializeOwned>(&self, name: &str) -> Result<Option<T>> {
        match fs::read(self.root.join(name)) {
            Ok(v) => Ok(Some(serde_json::from_slice(&v)?)),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    pub fn put(&self, name: &str, x: &impl Serialize) -> Result<()> {
        write(&self.root.join(name), &serde_json::to_vec(x)?, 0o600)
    }
}
pub fn write(path: &Path, bytes: &[u8], mode: u32) -> Result<()> {
    let dir = path.parent().context("Missing directory")?;
    fs::create_dir_all(dir)?;
    ensure!(
        !fs::symlink_metadata(dir)?.is_symlink(),
        "Unexpected volume link"
    );
    let mut f = tempfile::NamedTempFile::new_in(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        f.as_file()
            .set_permissions(fs::Permissions::from_mode(mode))?;
    }
    f.write_all(bytes)?;
    f.as_file().sync_all()?;
    f.persist(path).map_err(|e| e.error)?;
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    Ok(())
}
