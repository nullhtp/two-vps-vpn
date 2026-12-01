use super::controller;
use crate::{ask, Args};
use anyhow::{Context, Result};
use std::{
    fmt, fs,
    path::{Path, PathBuf},
};
use vpn_domain::Language;
use vpn_platform::store::{self, Store};

#[derive(Debug)]
pub(super) struct Back;
impl fmt::Display for Back {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Back")
    }
}
impl std::error::Error for Back {}

pub(super) fn field(label: &str) -> Result<String> {
    let value = ask(label)?;
    if matches!(value.as_str(), "/back" | "/назад") {
        return Err(Back.into());
    }
    Ok(value)
}
pub(super) fn with_default(label: &str, default: &str) -> Result<String> {
    let prompt = if default.is_empty() {
        label.to_owned()
    } else {
        format!("{label} [{default}]")
    };
    let text = field(&prompt)?;
    Ok(if text.is_empty() {
        default.to_owned()
    } else {
        text
    })
}
pub(super) fn path(text: &str) -> Result<PathBuf> {
    let text = text
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(text);
    Ok(std::path::absolute(store::expand(Path::new(text)))?)
}
pub(super) fn browse(start: &Path, pick_file: bool, l: Language) -> Result<PathBuf> {
    let mut dir = start
        .ancestors()
        .find(|p| p.is_dir())
        .context("Missing starting directory")?
        .to_owned();
    loop {
        let mut entries = Vec::new();
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if !entry.file_name().to_string_lossy().starts_with('.')
                && (kind.is_dir() || pick_file && kind.is_file())
            {
                entries.push((!kind.is_dir(), entry.file_name()));
            }
        }
        entries.sort();
        if controller::interactive() {
            let mut labels = vec![l.pick("Parent folder", "Родительская папка").to_owned()];
            if !pick_file {
                labels.insert(0, l.pick("Use this folder", "Выбрать эту папку").into());
            }
            let offset = labels.len();
            labels.extend(entries.iter().map(|(file, name)| {
                format!("{}{}", name.to_string_lossy(), if *file { "" } else { "/" })
            }));
            let index = controller::select(
                l,
                l.pick("Browse", "Обзор"),
                &dir.display().to_string(),
                &labels,
                0,
                None,
            )?;
            if !pick_file && index == 0 {
                return Ok(dir);
            }
            if index < offset {
                if let Some(parent) = dir.parent() {
                    dir = parent.to_owned();
                }
            } else {
                let (file, name) = &entries[index - offset];
                dir.push(name);
                if *file {
                    return Ok(dir);
                }
            }
            continue;
        }
        println!("\n{}", dir.display());
        for (i, (file, name)) in entries.iter().enumerate() {
            println!(
                "{}  {}{}",
                i + 1,
                name.to_string_lossy(),
                if *file { "" } else { "/" }
            );
        }
        let label = if pick_file {
            l.pick(
                "Number · choose file or open folder   .. · parent   Enter · Back",
                "Номер · выбрать файл или открыть папку   .. · выше   Enter · Назад",
            )
        } else {
            l.pick(
                "Enter · use this folder   number · open   .. · parent   /back · cancel",
                "Enter · выбрать эту папку   номер · открыть   .. · выше   /назад · отмена",
            )
        };
        let v = field(label)?;
        if v.is_empty() {
            return if pick_file { Err(Back.into()) } else { Ok(dir) };
        }
        if v == ".." {
            if let Some(parent) = dir.parent() {
                dir = parent.to_owned();
            }
            continue;
        }
        if let Some((file, name)) = v
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1))
            .and_then(|n| entries.get(n))
        {
            if *file {
                return Ok(dir.join(name));
            }
            dir.push(name);
        }
    }
}
pub(super) fn export_path(
    store: &Store,
    args: &Args,
    name: Option<&str>,
    l: Language,
) -> Result<PathBuf> {
    let mut folder = match &args.output_dir {
        Some(p) => store::expand(p),
        None => store.export_folder()?,
    };
    folder = std::path::absolute(folder)?;
    if controller::interactive() {
        let default = name.map(|n| folder.join(n)).unwrap_or(folder);
        return destination(default, name, l);
    }
    loop {
        let default = name
            .map(|n| folder.join(n))
            .unwrap_or_else(|| folder.clone());
        println!(
            "{}",
            l.pick(
                "Enter · accept   ? · browse folders   /back · cancel",
                "Enter · принять   ? · список папок   /назад · отмена"
            )
        );
        let label = if name.is_some() {
            l.pick("Save as", "Сохранить как")
        } else {
            l.pick("Export folder", "Папка для профилей")
        };
        let text = with_default(label, &default.to_string_lossy())?;
        if text == "?" {
            folder = browse(&folder, false, l)?;
            if name.is_none() {
                return Ok(folder);
            }
            continue;
        }
        let mut dest = path(&text)?;
        if let Some(filename) = name {
            if dest.is_dir() {
                dest.push(filename);
            }
            if dest.extension().is_none() {
                dest.set_extension("conf");
            }
        } else if dest.is_file() {
            eprintln!("{}", l.pick("Choose a directory", "Укажите каталог"));
            continue;
        }
        return Ok(dest);
    }
}

pub(super) fn destination(
    mut target: PathBuf,
    filename: Option<&str>,
    l: Language,
) -> Result<PathBuf> {
    let save = l.pick("Save", "Сохранить");
    let title = l.pick("Destination", "Куда сохранить");
    let actions = [
        save,
        l.pick("Browse folders", "Выбрать папку"),
        l.pick("Edit path", "Изменить путь"),
    ];
    let mut focus = 0;
    loop {
        focus = controller::select(
            l,
            title,
            &target.display().to_string(),
            &actions,
            focus,
            None,
        )?;
        let result = match focus {
            0 => {
                if let Some(name) = filename {
                    if target.is_dir() {
                        target.push(name);
                    }
                    if target.extension().is_none() {
                        if let Some(extension) = Path::new(name).extension() {
                            target.set_extension(extension);
                        }
                    }
                } else if target.is_file() {
                    controller::notice(l, title, l.pick("Choose a directory", "Укажите папку"))?;
                    continue;
                }
                return Ok(target);
            }
            1 => {
                let start = if filename.is_some() && !target.is_dir() {
                    target.parent().unwrap_or(&target)
                } else {
                    &target
                };
                browse(start, false, l).map(|p| {
                    if let Some(name) = filename {
                        let suggested = if target.is_dir() {
                            std::ffi::OsStr::new(name)
                        } else {
                            target
                                .file_name()
                                .unwrap_or_else(|| std::ffi::OsStr::new(name))
                        };
                        p.join(suggested)
                    } else {
                        p
                    }
                })
            }
            _ => controller::edit(l, title, &target.to_string_lossy()).and_then(|v| {
                anyhow::ensure!(!v.is_empty(), "{}", l.pick("Enter a path", "Введите путь"));
                path(&v)
            }),
        };
        match result {
            Ok(p) => {
                target = p;
                focus = 0;
            }
            Err(e) if e.is::<Back>() => {}
            Err(e) => controller::notice(l, title, &format!("{e:#}"))?,
        }
    }
}

pub(super) fn options(
    l: Language,
    title: &str,
    body: &str,
    labels: &[&str],
    prompt: &str,
) -> Result<String> {
    if controller::interactive() {
        return controller::menu(l, title, body, labels).map(|i| (i + 1).to_string());
    }
    field(prompt)
}
