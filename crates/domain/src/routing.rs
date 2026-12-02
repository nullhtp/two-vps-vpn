use crate::{Group, Language, Role};
use anyhow::{bail, ensure, Context, Result};
use std::net::IpAddr;
use url::Url;

pub fn validate_webhook(input: &str) -> Result<()> {
    ensure!(
        input.starts_with("https://")
            && !input.chars().any(|c| c.is_whitespace() || c.is_control())
            && Url::parse(input).is_ok_and(|u| u.has_host() && u.scheme() == "https"),
        "Use a valid HTTPS webhook URL"
    );
    Ok(())
}

pub fn destination(input: &str) -> Result<String> {
    let text = input.trim();
    ensure!(
        !text.is_empty() && !text.chars().any(char::is_control),
        "Invalid character in website address."
    );
    if let Ok(ip) = text.trim_matches(['[', ']']).parse::<IpAddr>() {
        return Ok(ip.to_string());
    }
    let qualified = if text.contains("://") {
        text.to_owned()
    } else {
        format!("https://{text}")
    };
    let url =
        Url::parse(&qualified).context("Enter an IP address, website name or HTTP(S) URL.")?;
    ensure!(
        matches!(url.scheme(), "http" | "https")
            && url.username().is_empty()
            && url.password().is_none(),
        "Enter an IP address, website name or HTTP(S) URL."
    );
    let name = url
        .host_str()
        .context("Invalid website name.")?
        .trim_end_matches('.')
        .trim_matches(['[', ']']);
    if let Ok(ip) = name.parse::<IpAddr>() {
        return Ok(ip.to_string());
    }
    for label in name.split('.') {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        {
            bail!("Invalid website name.")
        }
    }
    ensure!(name.len() <= 253, "Invalid website name.");
    Ok(name.to_owned())
}
pub fn route_path(group: Group, exit: Role) -> &'static str {
    route_path_in(group, exit, Language::En)
}
pub fn route_path_in(group: Group, exit: Role, l: Language) -> &'static str {
    match (group, exit) {
        (Group::Direct, Role::A) => l.pick("Device → A → Site", "Устройство → A → Сайт"),
        (Group::Original, Role::A) => {
            l.pick("Device → A → B → A → Site", "Устройство → A → B → A → Сайт")
        }
        (_, Role::B) => l.pick("Device → A → B → Site", "Устройство → A → B → Сайт"),
    }
}
