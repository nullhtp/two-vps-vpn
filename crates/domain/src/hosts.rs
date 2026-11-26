use crate::digest;
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::{fmt, path::PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    A,
    B,
}
impl Role {
    pub fn other(self) -> Self {
        match self {
            Self::A => Self::B,
            Self::B => Self::A,
        }
    }
}
impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if *self == Self::A { "A" } else { "B" })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Group {
    Original,
    Direct,
}
impl Group {
    pub fn gateway(self) -> Role {
        match self {
            Self::Original => Role::B,
            Self::Direct => Role::A,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    En,
    Ru,
}
impl Language {
    pub fn pick<'a>(self, en: &'a str, ru: &'a str) -> &'a str {
        if self == Self::Ru {
            ru
        } else {
            en
        }
    }
    pub fn from_locale(s: &str) -> Self {
        if s.split(['_', '-', '.', ':', '@'])
            .next()
            .is_some_and(|s| s.eq_ignore_ascii_case("ru"))
        {
            Self::Ru
        } else {
            Self::En
        }
    }
}
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct Hosts {
    pub a: String,
    pub b: String,
    #[serde(default)]
    pub a_port: Option<u16>,
    #[serde(default)]
    pub b_port: Option<u16>,
    #[serde(default)]
    pub ssh_config: Option<PathBuf>,
    /// Original profile directory when the SSH transport settings change during a restore.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_store: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub interactive_login: bool,
}
pub fn valid_host(s: &str) -> bool {
    let mut chars = s.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || "_.@:-[]".contains(c))
        && s.len() <= 512
}
impl Hosts {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.profile_store
                .as_deref()
                .is_none_or(|id| hex_id(id, 24)),
            "Invalid profile directory identity"
        );
        for role in [Role::A, Role::B] {
            let (host, port) = self.endpoint(role);
            ensure!(valid_host(host), "Enter an SSH alias or user@host address.");
            ensure!(port != Some(0), "SSH ports must be between 1 and 65535.");
        }
        Ok(())
    }
    pub fn storage_id(&self) -> String {
        self.profile_store
            .clone()
            .unwrap_or_else(|| self.fingerprint())
    }
    pub fn same_endpoints(&self, other: &Self) -> bool {
        [Role::A, Role::B]
            .into_iter()
            .all(|role| self.endpoint(role) == other.endpoint(role))
    }
    pub fn endpoint(&self, r: Role) -> (&str, Option<u16>) {
        match r {
            Role::A => (&self.a, self.a_port),
            Role::B => (&self.b, self.b_port),
        }
    }
    /// v1 used Python json.dumps with ensure_ascii and spaces after commas.
    pub fn fingerprint(&self) -> String {
        let strings = [
            serde_json::json!(self.a),
            serde_json::json!(self.a_port),
            serde_json::json!(self.b),
            serde_json::json!(self.b_port),
            serde_json::json!(self.ssh_config),
        ];
        let s = format!(
            "[{}]",
            strings
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        );
        let mut ascii = String::new();
        use std::fmt::Write as _;
        for c in s.chars() {
            if c.is_ascii() && c != '\x7f' {
                ascii.push(c)
            } else {
                for u in c.encode_utf16(&mut [0; 2]) {
                    write!(ascii, "\\u{u:04x}").expect("writing to a String")
                }
            }
        }
        digest(ascii)[..24].to_owned()
    }
}
pub fn pair_id(a: &str, b: &str) -> Result<String> {
    ensure!(
        !a.is_empty() && !b.is_empty() && a != b,
        "Both SSH addresses refer to the same machine or have no machine ID."
    );
    Ok(digest(format!("{a}|{b}"))[..18].to_string())
}
pub fn hex_id(s: &str, len: usize) -> bool {
    s.len() == len
        && s.bytes()
            .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
}
