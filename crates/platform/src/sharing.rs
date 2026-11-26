use crate::store::{atomic, private_dir};
use anyhow::{Context, Result};
use qrcode::{EcLevel, QrCode};
use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use vpn_domain::{
    profile::{amnezia_payload, qr_chunks, share_link},
    DeviceName, Language,
};
pub fn export(source: &Path, name: &DeviceName) -> Result<PathBuf> {
    let folder = source
        .parent()
        .context("Missing profile folder")?
        .join("sharing");
    private_dir(&folder)?;
    let path = folder.join(format!("{}.conf", name.filename(true)));
    atomic(&path, &fs::read(source)?)?;
    Ok(path)
}

pub fn prepare_export_folder(folder: &Path) -> Result<()> {
    if !folder.is_dir() {
        private_dir(folder)?;
    }
    Ok(())
}

/// Publish a complete copy without replacing a different profile. Identical
/// files count as successful exports when a batch is retried.
pub fn copy_profile(source: &Path, target: &Path) -> Result<()> {
    let bytes = fs::read(source).with_context(|| format!("Read profile {}", source.display()))?;
    save_copy(target, &bytes)
}
fn save_copy(target: &Path, bytes: &[u8]) -> Result<()> {
    let folder = target
        .parent()
        .context("Choose a filename for the profile")?;
    prepare_export_folder(folder)?;
    let mut temp = NamedTempFile::new_in(folder)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    match temp.persist_noclobber(target) {
        Ok(_) => Ok(()),
        Err(e) if e.error.kind() == ErrorKind::AlreadyExists => {
            let meta = fs::symlink_metadata(target)?;
            if meta.is_file() && meta.len() == bytes.len() as u64 && fs::read(target)? == bytes {
                return Ok(());
            }
            Err(std::io::Error::new(
                ErrorKind::AlreadyExists,
                format!("A different file already exists: {}", target.display()),
            )
            .into())
        }
        Err(e) => Err(e.error).with_context(|| format!("Save profile {}", target.display())),
    }
}
pub fn instructions(lang: Language) -> &'static str {
    lang.pick(
        "1. Save the .conf file on your device.\n2. Open AmneziaVPN. Tap Get Started or +, then Connection settings file.\n3. Select the saved file, tap Continue, then Connect.",
        "1. Сохраните файл .conf на устройстве.\n2. В AmneziaVPN нажмите «Приступим» или «+» и выберите «Файл с настройками подключения».\n3. Откройте сохранённый файл, нажмите «Продолжить», затем «Подключиться».",
    )
}
pub fn save_instructions(profile: &Path, lang: Language) -> Result<PathBuf> {
    let path = profile.with_extension(lang.pick("amnezia-en.txt", "amnezia-ru.txt"));
    let filename = profile
        .file_name()
        .context("Missing profile filename")?
        .to_string_lossy();
    let text = format!(
        "{} · {filename}\n\n{}\n",
        lang.pick("Device profile", "Профиль устройства"),
        instructions(lang)
    );
    save_copy(&path, text.as_bytes())?;
    Ok(path)
}
pub fn qr(source: &Path, name: &DeviceName, lang: Language) -> Result<PathBuf> {
    let folder = source.parent().context("Missing profile folder")?;
    let payload = amnezia_payload(name.as_str(), &fs::read_to_string(source)?)?;
    let parts = qr_chunks(&payload)?;
    let n = parts.len();
    let mut page = format!(
        r#"<!doctype html><html lang="{}"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'"><title>{name}</title><style>body{{font:18px system-ui;text-align:center;max-width:44rem;margin:2rem auto}}svg{{max-width:100%;height:auto}}</style><h1>{name}</h1><p>{}</p>"#,
        lang.pick("en", "ru"),
        lang.pick(
            "In AmneziaVPN, choose Get Started or +, then QR code. Scan each code in order, tap Continue, then Connect.",
            "В AmneziaVPN нажмите «Приступим» или «+» и выберите QR-код. Отсканируйте коды по порядку, нажмите «Продолжить», затем «Подключиться»."
        )
    );
    for (i, part) in parts.iter().enumerate() {
        let svg = QrCode::with_error_correction_level(part.as_bytes(), EcLevel::L)?
            .render::<qrcode::render::svg::Color>()
            .module_dimensions(7, 7)
            .build();
        let svg = svg
            .get(svg.find("<svg").context("Invalid SVG")?..)
            .context("Invalid SVG")?;
        page.push_str(&format!(
            "<figure>{svg}<figcaption>{}/{n}</figcaption></figure>",
            i + 1
        ));
    }
    page.push_str("</html>");
    atomic(&folder.join("Access.vpn"), share_link(&payload).as_bytes())?;
    let path = folder.join("Scan.html");
    atomic(&path, page.as_bytes())?;
    Ok(path)
}
