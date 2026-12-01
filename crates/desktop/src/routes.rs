use anyhow::Result;
use serde_json::Value;
use std::io::Write;
use vpn_application::Stack;
use vpn_domain::{
    deployment::{Request, SiteRoute},
    routing::{destination, route_path_in},
    Group, Language, Role,
};

fn summary(rows: &[SiteRoute], l: Language) -> String {
    let has = |role| rows.iter().any(|row| row.exit == role);
    let text = match (has(Some(Role::A)), has(Some(Role::B))) {
        (true, true) => l.pick(
            "Addresses use different exits: A (Russia) and B (abroad).",
            "Адреса выходят через разные серверы — A (Россия) и B (за рубежом).",
        ),
        (true, false) => l.pick(
            "Exit via server A in Russia.",
            "Выход через сервер A в России.",
        ),
        (false, true) => l.pick(
            "Exit via server B abroad.",
            "Выход через сервер B за рубежом.",
        ),
        (false, false) => return l.pick("Exit unknown.", "Выход не определён.").into(),
    };
    if has(None) {
        format!(
            "{text} {}",
            l.pick(
                "The exit for some addresses is unknown.",
                "Для части адресов выход не определён."
            )
        )
    } else {
        text.into()
    }
}
pub(crate) fn show(
    stack: &Stack,
    g: Group,
    name: &str,
    l: Language,
    mut headline: impl Write,
) -> Result<()> {
    write_route(stack, g, name, l, &mut headline, &mut std::io::stdout())
}
pub(crate) fn write_route(
    stack: &Stack,
    g: Group,
    name: &str,
    l: Language,
    mut headline: impl Write,
    mut details: impl Write,
) -> Result<()> {
    let target = destination(name)?;
    let rows: Value = stack.query(g, |pair| Request::Route {
        pair,
        destination: target.clone(),
    })?;
    let rows: Vec<SiteRoute> = serde_json::from_value(rows["addresses"].clone())?;
    writeln!(headline, "{target} · {}", summary(&rows, l))?;
    for row in rows {
        let route = row
            .exit
            .map(|role| route_path_in(g, role, l))
            .unwrap_or(l.pick("Exit unknown", "Выход не определён"));
        writeln!(details, "{}  {route}", row.ip)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explains_known_mixed_and_unknown_exits() {
        let rows = |exits: &[Option<Role>]| {
            exits
                .iter()
                .map(|&exit| SiteRoute {
                    ip: "192.0.2.1".parse().unwrap(),
                    exit,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(summary(&[], Language::Ru), "Выход не определён.");
        assert_eq!(summary(&rows(&[None]), Language::En), "Exit unknown.");
        assert_eq!(
            summary(&rows(&[Some(Role::A), Some(Role::A)]), Language::Ru),
            "Выход через сервер A в России."
        );
        assert_eq!(
            summary(&rows(&[Some(Role::B)]), Language::En),
            "Exit via server B abroad."
        );
        assert!(
            summary(&rows(&[Some(Role::A), Some(Role::B), None]), Language::Ru)
                .contains("A (Россия) и B (за рубежом). Для части адресов выход не определён.")
        );
    }
}
