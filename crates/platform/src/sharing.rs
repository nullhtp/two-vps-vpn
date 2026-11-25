use crate::store::{atomic, private_dir};
use anyhow::{Context, Result};
use qrcode::{EcLevel, QrCode};
use std::{
    fs,
    path::{Path, PathBuf},
};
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
pub fn qr(source: &Path, name: &DeviceName, lang: Language) -> Result<PathBuf> {
    let folder = source.parent().context("Missing profile folder")?;
    let payload = amnezia_payload(name.as_str(), &fs::read_to_string(source)?)?;
    let parts = qr_chunks(&payload)?;
    let n = parts.len();
    let mut page = format!(
        r#"<!doctype html><html lang="{}"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'"><title>{name}</title><style>body{{font:18px system-ui;text-align:center;max-width:44rem;margin:2rem auto}}svg{{max-width:100%;height:auto}}</style><h1>{name}</h1><p>{}</p>"#,
        lang.pick("en", "ru"),
        lang.pick(
            "In AmneziaVPN, tap + and scan each code on this page.",
            "В AmneziaVPN нажмите «+» и отсканируйте каждый QR-код на этой странице."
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
