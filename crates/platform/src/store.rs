use anyhow::{ensure, Context, Result};
use fs2::FileExt;
use serde::{de::DeserializeOwned, Serialize};
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use vpn_domain::{Hosts, Language};
pub fn state_directory() -> Result<PathBuf> {
    let path = if cfg!(target_os = "windows") {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        dirs::home_dir().map(|p| p.join("Library/Application Support"))
    } else {
        env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .or_else(|| dirs::home_dir().map(|p| p.join(".local/state")))
    };
    Ok(path
        .context("Could not locate the user state directory")?
        .join("two-vps-vpn"))
}
pub fn expand(path: &Path) -> PathBuf {
    if let Ok(tail) = path.strip_prefix("~") {
        if let Some(home) = dirs::home_dir() {
            return home.join(tail);
        }
    }
    path.to_path_buf()
}
pub fn private_dir(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)?;
    }
    #[cfg(not(unix))]
    fs::create_dir_all(path)?;
    ensure!(
        !fs::symlink_metadata(path)?.is_symlink(),
        "Expected a directory owned by this user"
    );
    Ok(())
}
pub fn atomic(path: &Path, data: &[u8]) -> Result<()> {
    let parent = path.parent().context("Missing parent directory")?;
    private_dir(parent)?;
    let mut stage = NamedTempFile::new_in(parent)?;
    stage.write_all(data)?;
    stage.as_file().sync_all()?;
    stage.persist(path).map_err(|e| e.error)?;
    Ok(())
}
pub fn write_json(path: &Path, v: &impl Serialize) -> Result<()> {
    atomic(path, &serde_json::to_vec(v)?)
}
pub fn load<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match fs::read(path) {
        Ok(bytes) => {
            Ok(Some(serde_json::from_slice(&bytes).with_context(|| {
                format!("Invalid data in {}", path.display())
            })?))
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
pub fn remove_file(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}
#[derive(Clone)]
pub struct Store {
    root: PathBuf,
}
impl Store {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root: expand(&root),
        }
    }
    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn prepare(&self) -> Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            private_dir(&self.root)?;
            let md = fs::symlink_metadata(&self.root)?;
            // getuid has no preconditions and returns the calling process's real UID.
            ensure!(
                md.is_dir() && md.uid() == unsafe { libc::getuid() } && md.mode() & 0o077 == 0,
                "The state folder must belong to you and have permissions 700: {}",
                self.root.display()
            );
        }
        #[cfg(windows)]
        {
            use std::process::Command;
            let status = Command::new("powershell.exe")
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    include_str!("../resources/private-directory.ps1"),
                ])
                .env("TVPN_STATE_PATH", &self.root)
                .status()?;
            ensure!(
                status.success(),
                "Choose a private NTFS state folder owned by your Windows account."
            );
        }
        Ok(())
    }
    pub fn lock(&self) -> Result<File> {
        self.prepare()?;
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(self.root.join(".lock"))?;
        FileExt::lock_exclusive(&file)?;
        Ok(file)
    }
    pub fn hosts(&self) -> Result<Option<Hosts>> {
        let hosts: Option<Hosts> = load(&self.root.join("hosts.json"))?;
        if let Some(h) = &hosts {
            h.validate()?
        }
        Ok(hosts)
    }
    pub fn save_hosts(&self, hosts: &Hosts) -> Result<()> {
        hosts.validate()?;
        self.prepare()?;
        write_json(&self.root.join("hosts.json"), hosts)
    }
    pub fn export_folder(&self) -> Result<PathBuf> {
        if let Some(path) = load::<PathBuf>(&self.root.join("export-folder.json"))? {
            return Ok(path);
        }
        Ok(dirs::document_dir()
            .or_else(dirs::home_dir)
            .context("Could not locate a default export folder")?
            .join("VPN Access"))
    }
    pub fn remember_export_folder(&self, path: &Path) -> Result<()> {
        let _lock = self.lock()?;
        write_json(
            &self.root.join("export-folder.json"),
            &std::path::absolute(path)?,
        )
    }
    pub fn backup_folder(&self) -> Result<PathBuf> {
        if let Some(path) = load(&self.root.join("backup-folder.json"))? {
            return Ok(path);
        }
        dirs::document_dir()
            .or_else(dirs::home_dir)
            .context("Could not locate the backup folder")
    }
    pub fn remember_backup_folder(&self, path: &Path) -> Result<()> {
        let _lock = self.lock()?;
        write_json(
            &self.root.join("backup-folder.json"),
            &std::path::absolute(path)?,
        )
    }
    pub fn language(&self) -> Language {
        if let Ok(Some(saved)) = load(&self.root.join("language.json")) {
            return saved;
        }
        for var in ["LC_ALL", "LC_MESSAGES", "LANGUAGE", "LANG"] {
            if let Ok(value) = env::var(var) {
                if !value.is_empty() {
                    return Language::from_locale(&value);
                }
            }
        }
        #[cfg(target_os = "macos")]
        if let Ok(info) = std::process::Command::new("/usr/bin/defaults")
            .args(["read", "-g", "AppleLanguages"])
            .output()
        {
            if let Some(first) = String::from_utf8_lossy(&info.stdout)
                .split(|ch: char| !ch.is_ascii_alphabetic())
                .find(|s| !s.is_empty())
            {
                return Language::from_locale(first);
            }
        }
        #[cfg(windows)]
        if let Ok(info) = std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "[cultureinfo]::CurrentUICulture.Name",
            ])
            .output()
        {
            return Language::from_locale(String::from_utf8_lossy(&info.stdout).trim());
        }
        Language::En
    }
    pub fn set_language(&self, lang: Language) -> Result<()> {
        self.prepare()?;
        write_json(&self.root.join("language.json"), &lang)
    }
}
