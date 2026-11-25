use anyhow::Result;
use std::{path::Path, process::Command};
pub fn open(path: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        Command::new("explorer.exe").arg(path).spawn()?;
    }
    #[cfg(not(windows))]
    {
        let program = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        anyhow::ensure!(
            Command::new(program).arg(path).status()?.success(),
            "Could not open {}",
            path.display()
        );
    }
    Ok(())
}
pub fn open_parent(path: &Path) -> Result<()> {
    open(path.parent().unwrap_or(path))
}
