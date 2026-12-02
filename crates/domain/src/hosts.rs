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

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedEndpoint {
    pub address: Option<String>,
    pub login: Option<String>,
    pub port: Option<u16>,
    pub password: Option<String>,
}

fn valid_login(s: &str) -> bool {
    !s.is_empty() && valid_host(s) && !s.contains(['@', ':', '[', ']'])
}

fn parse_port_str(s: &str) -> Option<u16> {
    s.trim().parse::<u16>().ok().filter(|&p| p > 0)
}

fn strip_wrapping_brackets(s: &str) -> &str {
    s.strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(s)
}

fn parse_endpoint_token(raw: &str, out: &mut ParsedEndpoint) {
    let token = raw
        .trim()
        .trim_matches(|c| matches!(c, ',' | ';' | '"' | '\'' | '`'));
    if token.is_empty() {
        return;
    }
    let (maybe_user, host_part) = match token.rsplit_once('@') {
        Some((u, h)) if valid_login(u) => (Some(u), h),
        Some(_) => return,
        None => (None, token),
    };
    let (addr, port) = if let Some(rest) = host_part.strip_prefix('[') {
        if let Some((ip, tail)) = rest.split_once(']') {
            let p = tail.strip_prefix(':').and_then(parse_port_str);
            if !tail.is_empty() && p.is_none() {
                return;
            }
            (ip, p)
        } else {
            return;
        }
    } else if host_part.parse::<std::net::IpAddr>().is_ok() {
        (host_part, None)
    } else if let Some((h, p_str)) = host_part.rsplit_once(':') {
        if let Some(p) = parse_port_str(p_str) {
            (strip_wrapping_brackets(h), Some(p))
        } else {
            return;
        }
    } else {
        (host_part, None)
    };
    let is_ip = addr.parse::<std::net::IpAddr>().is_ok();
    let is_ssh_host =
        maybe_user.is_some() && valid_host(addr) && !addr.contains('@') && !addr.contains(':');
    let is_domain_like = addr.contains('.')
        && valid_host(addr)
        && !addr.contains('@')
        && !addr.contains(':')
        && addr.chars().any(|c| c.is_ascii_alphabetic());
    if (is_ip || is_ssh_host || is_domain_like) && valid_host(addr) && !addr.contains('@') {
        if out.address.is_none() {
            out.address = Some(addr.to_owned());
        }
        if out.login.is_none() {
            if let Some(u) = maybe_user {
                out.login = Some(u.to_owned());
            }
        }
        if out.port.is_none() {
            if let Some(p) = port {
                out.port = Some(p);
            }
        }
    }
}

enum SnippetField {
    Address,
    Login,
    Port,
    Password,
}

fn classify_label(raw_key: &str) -> Option<SnippetField> {
    let key = raw_key
        .trim()
        .trim_matches(|c: char| c == '*' || c == '-' || c == '•' || c.is_whitespace())
        .to_lowercase();
    match key.as_str() {
        "ip"
        | "ipv4"
        | "ip address"
        | "ip-address"
        | "ip-адрес"
        | "ip адрес"
        | "адрес"
        | "адрес сервера"
        | "host"
        | "hostname"
        | "server"
        | "server ip"
        | "сервер"
        | "хост" => Some(SnippetField::Address),
        "user"
        | "username"
        | "login"
        | "ssh user"
        | "ssh login"
        | "логин"
        | "пользователь"
        | "имя пользователя" => Some(SnippetField::Login),
        "port" | "ssh port" | "ssh-port" | "порт" | "ssh порт" => Some(SnippetField::Port),
        "password"
        | "pass"
        | "root password"
        | "ssh password"
        | "пароль"
        | "пароль root"
        | "пароль от сервера" => Some(SnippetField::Password),
        _ => None,
    }
}

/// Extract optional server endpoint details from unstructured hosting-provider email text.
pub fn parse_hosting_snippet(text: &str) -> ParsedEndpoint {
    let mut out = ParsedEndpoint::default();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once(':').or_else(|| trimmed.split_once('=')) {
            if let Some(field) = classify_label(k) {
                let val = v.trim();
                if val.is_empty() {
                    continue;
                }
                match field {
                    SnippetField::Address => {
                        parse_endpoint_token(val, &mut out);
                        if out.address.is_none() {
                            let clean = strip_wrapping_brackets(
                                val.split_whitespace().next().unwrap_or(""),
                            );
                            if valid_host(clean) && !clean.contains('@') {
                                out.address = Some(clean.to_owned());
                            }
                        }
                    }
                    SnippetField::Login => {
                        let login = val.split_whitespace().next().unwrap_or("");
                        if valid_login(login) {
                            out.login = Some(login.to_owned());
                        }
                    }
                    SnippetField::Port => {
                        let port_tok = val.split_whitespace().next().unwrap_or("");
                        if let Some(p) = parse_port_str(port_tok) {
                            out.port = Some(p);
                        }
                    }
                    SnippetField::Password => {
                        if out.password.is_none() {
                            out.password = Some(val.to_owned());
                        }
                    }
                }
                continue;
            }
        }
        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        if tokens
            .first()
            .is_some_and(|t| t.eq_ignore_ascii_case("ssh"))
        {
            let mut i = 1;
            while i < tokens.len() {
                if tokens[i] == "-p" {
                    if let Some(p) = tokens.get(i + 1).and_then(|s| parse_port_str(s)) {
                        out.port.get_or_insert(p);
                    }
                    i += 2;
                    continue;
                }
                if !tokens[i].starts_with('-') {
                    parse_endpoint_token(tokens[i], &mut out);
                }
                i += 1;
            }
            continue;
        }
        for tok in tokens {
            parse_endpoint_token(tok, &mut out);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_russian_and_english_hosting_emails() {
        let ru = "Данные сервера:\nIP-адрес: 203.0.113.10\nЛогин: root\nПорт: 2222\nПароль: P@ss:word=123!\n";
        assert_eq!(
            parse_hosting_snippet(ru),
            ParsedEndpoint {
                address: Some("203.0.113.10".into()),
                login: Some("root".into()),
                port: Some(2222),
                password: Some("P@ss:word=123!".into()),
            }
        );

        let en = "Server: 198.51.100.7:2200\nUsername = ubuntu\nPassword = secret$pass\n";
        assert_eq!(
            parse_hosting_snippet(en),
            ParsedEndpoint {
                address: Some("198.51.100.7".into()),
                login: Some("ubuntu".into()),
                port: Some(2200),
                password: Some("secret$pass".into()),
            }
        );
    }

    #[test]
    fn parses_ssh_command_and_ipv6_and_ignores_garbage() {
        assert_eq!(
            parse_hosting_snippet("ssh admin@vps.example.com -p 2202"),
            ParsedEndpoint {
                address: Some("vps.example.com".into()),
                login: Some("admin".into()),
                port: Some(2202),
                password: None,
            }
        );
        assert_eq!(
            parse_hosting_snippet("Host: [2001:db8::1]:2222\nUser: root"),
            ParsedEndpoint {
                address: Some("2001:db8::1".into()),
                login: Some("root".into()),
                port: Some(2222),
                password: None,
            }
        );
        assert_eq!(
            parse_hosting_snippet("Bare 2001:db8::2"),
            ParsedEndpoint {
                address: Some("2001:db8::2".into()),
                login: None,
                port: None,
                password: None,
            }
        );
        assert_eq!(
            parse_hosting_snippet("Hello! Port: 99999\nPassword:\nno server here"),
            ParsedEndpoint::default()
        );
    }
}
