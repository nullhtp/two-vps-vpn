use crate::store::{atomic, private_dir};
use anyhow::{ensure, Context, Result};
use qrcode::{EcLevel, QrCode};
use serde::Serialize;
use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use vpn_domain::{
    profile::{amnezia_payload, qr_chunks, share_link, vless_uri},
    DeviceName, Language,
};

#[derive(Clone, Debug, Serialize)]
pub struct QrBundle {
    pub name: String,
    pub share_link: String,
    pub instructions: String,
    pub chunks: Vec<String>,
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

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

fn qr_instructions(lang: Language) -> &'static str {
    lang.pick(
        "In AmneziaVPN, choose Get Started or +, then QR code. Scan each code in order, tap Continue, then Connect.",
        "В AmneziaVPN нажмите «Приступим» или «+» и выберите QR-код. Отсканируйте коды по порядку, нажмите «Продолжить», затем «Подключиться».",
    )
}

pub fn qr_bundle(source: &Path, name: &DeviceName, lang: Language) -> Result<QrBundle> {
    let payload = amnezia_payload(name.as_str(), &fs::read_to_string(source)?)?;
    let parts = qr_chunks(&payload)?;
    let mut chunks = Vec::with_capacity(parts.len());
    for part in &parts {
        chunks.push(qr_svg(part)?);
    }
    Ok(QrBundle {
        name: name.as_str().to_owned(),
        share_link: share_link(&payload),
        instructions: qr_instructions(lang).to_owned(),
        chunks,
    })
}

fn qr_svg(text: &str) -> Result<String> {
    let svg = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::L)?
        .render::<qrcode::render::svg::Color>()
        .module_dimensions(7, 7)
        .build();
    Ok(svg[svg.find("<svg").context("Invalid SVG")?..].to_owned())
}

pub fn vless_qr_svg(link: &str) -> Result<String> {
    qr_svg(vless_uri(link)?)
}

pub fn read_xray_link(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(raw) => Ok(Some(vless_uri(&raw)?.to_owned())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Write a ZIP32 archive with UTF-8 filenames and uncompressed entries.
pub fn store_zip(entries: &[(String, Vec<u8>)]) -> Result<Vec<u8>> {
    let count = u16::try_from(entries.len())?;
    let mut files = Vec::new();
    let mut directory = Vec::new();
    let mut names = std::collections::BTreeSet::new();
    for (name, data) in entries {
        ensure!(
            !name.contains(['\\', ':'])
                && !name.chars().any(char::is_control)
                && name.split('/').all(|part| !matches!(part, "" | "." | ".."))
                && names.insert(name),
            "Invalid or duplicate ZIP filename"
        );
        let name_len = u16::try_from(name.len())?;
        let offset = u32::try_from(files.len())?;
        let size = u32::try_from(data.len())?;
        let mut crc = flate2::Crc::new();
        crc.update(data);

        // These fields are identical in the local and central file headers.
        let mut header = Vec::with_capacity(26);
        for field in [20u16, 0x0800, 0, 0, 0x0021] {
            header.extend(field.to_le_bytes()); // version, UTF-8, STORE, midnight, 1980-01-01
        }
        for field in [crc.sum(), size, size] {
            header.extend(field.to_le_bytes());
        }
        header.extend(name_len.to_le_bytes());
        header.extend(0u16.to_le_bytes()); // extra field length
        files.extend(b"PK\x03\x04");
        files.extend(&header);
        files.extend(name.as_bytes());
        files.extend(data);

        directory.extend(b"PK\x01\x02");
        directory.extend(20u16.to_le_bytes()); // creator version
        directory.extend(header);
        directory.extend([0u8; 10]); // no comment, disk number, or file attributes
        directory.extend(offset.to_le_bytes());
        directory.extend(name.as_bytes());
    }
    let start = u32::try_from(files.len())?;
    let length = u32::try_from(directory.len())?;
    start.checked_add(length).context("ZIP archive too large")?;
    files.extend(directory);
    files.extend(b"PK\x05\x06");
    for field in [0u16, 0, count, count] {
        files.extend(field.to_le_bytes());
    }
    files.extend(length.to_le_bytes());
    files.extend(start.to_le_bytes());
    files.extend(0u16.to_le_bytes());
    Ok(files)
}

pub fn messenger_text(name: &DeviceName, lang: Language) -> String {
    match lang {
        Language::Ru => format!(
            "Настройка VPN для устройства «{}»:\n\n\
1. Установите приложение AmneziaVPN:\n\
• iPhone / iPad: https://apps.apple.com/app/amneziavpn/id1600529900\n\
• Android: https://play.google.com/store/apps/details?id=org.amnezia.vpn\n\
• Mac / Windows: https://amnezia.org/ru/downloads\n\n\
2. Сохраните отправленный файл .conf на своё устройство.\n\
3. Откройте AmneziaVPN -> нажмите «Приступим» (или «+») -> «Файл с настройками подключения» -> выберите файл -> «Продолжить» -> «Подключиться».",
            name.as_str()
        ),
        Language::En => format!(
            "VPN setup for \"{}\":\n\n\
1. Install the AmneziaVPN app:\n\
• iPhone / iPad: https://apps.apple.com/app/amneziavpn/id1600529900\n\
• Android: https://play.google.com/store/apps/details?id=org.amnezia.vpn\n\
• Mac / Windows: https://amnezia.org/downloads\n\n\
2. Save the attached .conf file on your device.\n\
3. Open AmneziaVPN -> tap Get Started (or +) -> Connection settings file -> select the file -> Continue -> Connect.",
            name.as_str()
        ),
    }
}

pub fn recipient_card_html(source: &Path, name: &DeviceName, lang: Language) -> Result<String> {
    let bundle = qr_bundle(source, name, lang)?;
    let safe_name = escape_html(&bundle.name);
    let n = bundle.chunks.len();
    let downloads_url = lang.pick(
        "https://amnezia.org/downloads",
        "https://amnezia.org/ru/downloads",
    );
    let mut figures = String::new();
    for (i, svg) in bundle.chunks.iter().enumerate() {
        figures.push_str(&format!(
            "<div class=\"qr-item\"><div class=\"qr-box\">{svg}</div><div class=\"qr-step\">{} {}/{n}</div></div>",
            lang.pick("Code", "Код"),
            i + 1
        ));
    }
    let fallback = if let Some(link) = read_xray_link(&source.with_file_name("Xray.txt"))? {
        format!(r#"<details class="card"><summary>VLESS/REALITY (TCP)</summary><p>{}</p><div class="qr-box">{}</div><p><code>{}</code></p></details>"#,
            lang.pick("If UDP is blocked, scan this code in a VLESS/XHTTP client or copy the link.",
                "Если UDP заблокирован, отсканируйте код в клиенте VLESS/XHTTP или скопируйте ссылку."),
            vless_qr_svg(&link)?, escape_html(&link))
    } else {
        String::new()
    };
    Ok(format!(
        r#"<!doctype html>
<html lang="{html_lang}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'">
<title>{title_prefix} — {safe_name}</title>
<style>
:root {{
  color-scheme: light dark;
  --bg: #f4f6f9;
  --card: #ffffff;
  --text: #141922;
  --muted: #5a6578;
  --border: #e1e6ef;
  --accent: #0f766e;
  --accent-bg: #e6f4f1;
}}
@media (prefers-color-scheme: dark) {{
  :root {{
    --bg: #0f141b;
    --card: #18202b;
    --text: #eef2f7;
    --muted: #9aa7b8;
    --border: #2a3444;
    --accent: #38bdf8;
    --accent-bg: #152b3b;
  }}
}}
* {{ box-sizing: border-box; }}
body {{
  margin: 0;
  padding: 24px 16px 48px;
  background: var(--bg);
  color: var(--text);
  font: 16px/1.55 system-ui, -apple-system, Segoe UI, Roboto, sans-serif;
}}
.wrap {{ max-width: 720px; margin: 0 auto; }}
.card {{
  background: var(--card);
  border: 1px solid var(--border);
  border-radius: 18px;
  padding: 24px;
  margin-bottom: 16px;
  box-shadow: 0 6px 24px rgba(0, 0, 0, 0.06);
}}
.badge {{
  display: inline-block;
  padding: 4px 12px;
  border-radius: 999px;
  font-size: 13px;
  font-weight: 600;
  background: var(--accent-bg);
  color: var(--accent);
}}
h1 {{ margin: 10px 0 6px; font-size: 26px; line-height: 1.25; }}
h2 {{ margin: 0 0 12px; font-size: 18px; }}
p {{ margin: 8px 0; color: var(--muted); }}
ol {{ margin: 10px 0 0; padding-left: 20px; }}
li {{ margin: 8px 0; }}
.links {{ display: flex; flex-wrap: wrap; gap: 10px; margin-top: 14px; }}
.btn {{
  display: inline-block;
  text-decoration: none;
  padding: 9px 14px;
  border-radius: 10px;
  border: 1px solid var(--border);
  color: var(--text);
  font-weight: 600;
  font-size: 14px;
}}
.qr-grid {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); gap: 16px; margin-top: 16px; }}
.qr-item {{ text-align: center; }}
.qr-box {{
  background: #ffffff;
  padding: 16px;
  border-radius: 14px;
  border: 1px solid #d9e0ea;
  display: inline-block;
}}
.qr-box svg {{ display: block; max-width: 240px; width: 100%; height: auto; }}
.qr-step {{ margin-top: 8px; font-weight: 600; font-size: 14px; color: var(--muted); }}
summary {{ cursor: pointer; font-weight: 600; }}
code {{ overflow-wrap: anywhere; user-select: all; }}
</style>
</head>
<body>
<main class="wrap">
  <section class="card">
    <span class="badge">{badge}</span>
    <h1>{safe_name}</h1>
    <p>{lead}</p>
  </section>

  <section class="card">
    <h2>{step1_title}</h2>
    <p>{step1_body}</p>
    <div class="links">
      <a class="btn" href="https://apps.apple.com/app/amneziavpn/id1600529900" target="_blank" rel="noopener noreferrer">iPhone / iPad (App Store)</a>
      <a class="btn" href="https://play.google.com/store/apps/details?id=org.amnezia.vpn" target="_blank" rel="noopener noreferrer">Android (Google Play)</a>
      <a class="btn" href="{downloads_url}" target="_blank" rel="noopener noreferrer">Mac / Windows</a>
    </div>
  </section>

  <section class="card">
    <h2>{step2_title}</h2>
    <ol>
      <li>{step2_a}</li>
      <li>{step2_b}</li>
      <li>{step2_c}</li>
    </ol>
    <div class="qr-grid">{figures}</div>
  </section>
  {fallback}
</main>
</body>
</html>
"#,
        html_lang = lang.pick("en", "ru"),
        title_prefix = lang.pick("VPN Setup", "Настройка VPN"),
        badge = lang.pick("Personal VPN invitation", "Персональный доступ к VPN"),
        lead = lang.pick(
            "Follow these two simple steps to turn on your personal VPN.",
            "Выполните два простых шага, чтобы включить ваш личный VPN."
        ),
        step1_title = lang.pick("1. Install AmneziaVPN", "1. Установите приложение AmneziaVPN"),
        step1_body = lang.pick(
            "AmneziaVPN is a free app for connecting to your VPN.",
            "AmneziaVPN — бесплатное приложение для подключения к вашему VPN."
        ),
        step2_title = lang.pick("2. Scan the QR codes in order", "2. Отсканируйте QR-коды по порядку"),
        step2_a = lang.pick(
            "Open AmneziaVPN and tap Get Started (or +).",
            "Откройте AmneziaVPN и нажмите «Приступим» (или «+»)."
        ),
        step2_b = lang.pick(
            "Choose QR code and scan every code below one by one. (If you also received a .conf file, you can open it via Connection settings file instead.)",
            "Выберите «QR-код» и отсканируйте все коды ниже по порядку. (Если вам также передали файл .conf, можно открыть его через «Файл с настройками подключения».)"
        ),
        step2_c = lang.pick(
            "Tap Continue, then tap Connect.",
            "Нажмите «Продолжить», затем нажмите «Подключиться»."
        ),
    ))
}

pub fn qr(source: &Path, name: &DeviceName, lang: Language) -> Result<PathBuf> {
    let folder = source.parent().context("Missing profile folder")?;
    let bundle = qr_bundle(source, name, lang)?;
    let safe_name = escape_html(&bundle.name);
    let n = bundle.chunks.len();
    let mut page = format!(
        r#"<!doctype html><html lang="{}"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'"><title>{safe_name}</title><style>body{{font:18px system-ui;text-align:center;max-width:44rem;margin:2rem auto}}svg{{max-width:100%;height:auto}}</style><h1>{safe_name}</h1><p>{}</p>"#,
        lang.pick("en", "ru"),
        bundle.instructions,
    );
    for (i, svg) in bundle.chunks.iter().enumerate() {
        page.push_str(&format!(
            "<figure>{svg}<figcaption>{}/{n}</figcaption></figure>",
            i + 1
        ));
    }
    page.push_str("</html>");
    atomic(&folder.join("Access.vpn"), bundle.share_link.as_bytes())?;
    let path = folder.join("Scan.html");
    atomic(&path, page.as_bytes())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vpn_domain::keys::KeyPair;
    use vpn_domain::profile::{self, AwgProfile};

    fn sample_conf(dir: &Path) -> PathBuf {
        let key = KeyPair::generate().unwrap();
        let peer = KeyPair::generate().unwrap();
        let conf = AwgProfile {
            address: "10.8.0.2/32",
            private: &key.private,
            dns: "1.1.1.1, 8.8.8.8",
            server_public: &peer.public,
            psk: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
            endpoint: "203.0.113.10:51820",
            options: profile::defaults("test-header"),
        }
        .render()
        .unwrap();
        let path = dir.join("VPN.conf");
        fs::write(&path, conf).unwrap();
        path
    }

    #[test]
    fn qr_bundle_and_recipient_card_are_offline_and_bilingual() {
        let tmp = tempfile::tempdir().unwrap();
        let conf = sample_conf(tmp.path());
        let name = DeviceName::parse("Мама iPhone").unwrap();

        assert_eq!(
            escape_html("A <B> & \"C\""),
            "A &lt;B&gt; &amp; &quot;C&quot;"
        );

        let bundle = qr_bundle(&conf, &name, Language::Ru).unwrap();
        assert!(bundle.share_link.starts_with("vpn://"));
        assert!(!bundle.chunks.is_empty());
        assert!(bundle.chunks.iter().all(|c| c.contains("<svg")));
        assert!(bundle.instructions.contains("AmneziaVPN"));

        let html = recipient_card_html(&conf, &name, Language::Ru).unwrap();
        assert!(html.contains("default-src 'none'"));
        assert!(!html.contains("<script"));
        assert!(html.contains("Мама iPhone"));
        assert!(html.contains("<svg"));
        assert!(html.contains("https://apps.apple.com/app/amneziavpn/id1600529900"));
        assert!(html.contains("https://play.google.com/store/apps/details?id=org.amnezia.vpn"));
        assert!(html.contains("https://amnezia.org/ru/downloads"));
        assert!(!html.contains("<details"));
        fs::write(
            tmp.path().join("Xray.txt"),
            "vless://guest@vpn.example:443?sni=example.org&mode=auto\n",
        )
        .unwrap();
        let card = recipient_card_html(&conf, &name, Language::En).unwrap();
        assert!(card.contains("<details") && card.contains("VLESS/REALITY (TCP)"));
        assert!(card.contains("&amp;mode=auto") && !card.contains("<script"));
        assert!(vless_qr_svg("vless://a@b:443\nvless://c@d:443").is_err());

        let msg_en = messenger_text(&name, Language::En);
        assert!(msg_en.contains("AmneziaVPN") && msg_en.contains("https://amnezia.org/downloads"));
    }

    #[test]
    fn zip_offsets_sizes_and_crc_match_the_payload() {
        let zip = store_zip(&[("Phone/VPN.conf".into(), b"123456789".to_vec())]).unwrap();
        assert_eq!(&zip[..4], b"PK\x03\x04");
        assert_eq!(&zip[14..18], &0xcbf43926u32.to_le_bytes());
        assert_eq!(&zip[18..22], &9u32.to_le_bytes());
        let end = zip.len() - 22;
        let start = u32::from_le_bytes(zip[end + 16..end + 20].try_into().unwrap()) as usize;
        assert_eq!(&zip[start - 9..start], b"123456789");
        assert_eq!(&zip[start..start + 4], b"PK\x01\x02");
        assert_eq!(&zip[start + 46..end], b"Phone/VPN.conf");
        assert!(store_zip(&[("../outside".into(), vec![])]).is_err());
    }
}
