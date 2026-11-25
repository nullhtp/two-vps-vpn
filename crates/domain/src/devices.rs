use crate::digest;
use anyhow::{bail, ensure, Context, Result};
use caseless::Caseless;
use std::{collections::HashSet, fmt, str::FromStr};
use unicode_normalization::UnicodeNormalization;

pub const MAX_DEVICES: usize = 126;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceName(String);

impl DeviceName {
    pub fn parse(input: &str) -> Result<Self> {
        let normalized: String = input.nfkc().collect();
        let name = normalized.split_whitespace().collect::<Vec<_>>().join(" ");
        ensure!(
            (1..=48).contains(&name.chars().count())
                && name.starts_with(char::is_alphanumeric)
                && name.ends_with(char::is_alphanumeric),
            "Use 1 to 48 characters and start and end with a letter or digit, e.g. Alex Phone."
        );
        ensure!(
            name.chars()
                .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_')),
            "Use letters, digits, spaces, hyphens or underscores in device names."
        );
        Ok(Self(name))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    pub fn folded(&self) -> String {
        self.0.chars().default_case_fold().collect()
    }
    pub fn key_id(&self) -> String {
        digest(self.folded())
    }
    pub fn filename(&self, windows: bool) -> String {
        let upper = self.0.to_ascii_uppercase();
        let reserved = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || (upper.len() == 4
                && matches!(upper.get(..3), Some("COM" | "LPT"))
                && upper.as_bytes()[3].is_ascii_digit());
        if windows && reserved {
            format!("_{}", self.0)
        } else {
            self.0.clone()
        }
    }
}
impl fmt::Display for DeviceName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl FromStr for DeviceName {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self> {
        Self::parse(s)
    }
}
pub fn batch_names(input: &str) -> Result<Vec<DeviceName>> {
    let mut unique = HashSet::new();
    let mut names = Vec::new();
    for (index, line) in input.trim_start_matches('\u{feff}').lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let name = DeviceName::parse(line).with_context(|| format!("Line {}", index + 1))?;
        if unique.insert(name.folded()) {
            names.push(name);
        }
        ensure!(
            names.len() <= MAX_DEVICES,
            "The largest guest subnet holds {MAX_DEVICES} devices."
        );
    }
    ensure!(!names.is_empty(), "Enter at least one device name.");
    Ok(names)
}
pub fn numbered_names(prefix: &str, count: usize, start: u64) -> Result<Vec<DeviceName>> {
    let prefix = DeviceName::parse(prefix)?;
    if !(1..=MAX_DEVICES).contains(&count) || start == 0 {
        bail!("Choose 1 to {MAX_DEVICES} devices and a starting number of 1 or higher.")
    }
    let end = start
        .checked_add(count as u64 - 1)
        .context("The last device number is too large.")?;
    (start..=end)
        .map(|n| DeviceName::parse(&format!("{prefix}-{n:02}")))
        .collect()
}
