use serde::Serialize;
use vpn_domain::{Language, Role};
use vpn_platform::ssh::prompt_cancelled;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FriendlyError {
    pub code: &'static str,
    pub title: String,
    pub message: String,
    pub hint: String,
    pub server: Option<&'static str>,
    pub details: String,
}

fn server_label(role: Option<Role>, l: Language) -> Option<&'static str> {
    role.map(|r| match r {
        Role::A => l.pick("Server A (Russia)", "Сервер A (Россия)"),
        Role::B => l.pick("Server B (abroad)", "Сервер B (за рубежом)"),
    })
}

fn infer_role(text: &str, explicit: Option<Role>) -> Option<Role> {
    if explicit.is_some() {
        return explicit;
    }
    let lower = text.to_lowercase();
    if lower.contains("server a") || lower.contains("to a ") || lower.contains("(a)") {
        return Some(Role::A);
    }
    if lower.contains("server b") || lower.contains("to b ") || lower.contains("(b)") {
        return Some(Role::B);
    }
    None
}

pub fn map_error(error: &anyhow::Error, role: Option<Role>, l: Language) -> FriendlyError {
    let details = format!("{error:#}");
    let lower = details.to_lowercase();
    let role = infer_role(&details, role);
    let server = server_label(role, l);

    let (code, title, message, hint) = if prompt_cancelled(error) {
        (
            "cancelled",
            l.pick("Action cancelled", "Действие отменено"),
            l.pick(
                "No changes were made.",
                "Никакие изменения не были внесены.",
            ),
            l.pick(
                "You can try again whenever you are ready.",
                "Вы можете повторить попытку в любой момент.",
            ),
        )
    } else if lower.contains("ipv4 dns") {
        (
            "client_dns",
            l.pick("Check the DNS addresses", "Проверьте адреса DNS"),
            l.pick(
                "Enter one to three IPv4 addresses separated by commas.",
                "Введите от одного до трёх IPv4-адресов через запятую.",
            ),
            l.pick(
                "For example, 1.1.1.1, 8.8.8.8.",
                "Например, 1.1.1.1, 8.8.8.8.",
            ),
        )
    } else if lower.contains("https webhook") {
        (
            "webhook",
            l.pick("Check the webhook URL", "Проверьте адрес вебхука"),
            l.pick(
                "Monitoring alerts need a complete HTTPS URL.",
                "Для отправки уведомлений нужен полный HTTPS-адрес.",
            ),
            l.pick(
                "Paste the HTTPS webhook address from your notification service.",
                "Вставьте HTTPS-адрес вебхука из сервиса уведомлений.",
            ),
        )
    } else if lower.contains("device identity changed")
        || lower.contains("gateway identity changed")
        || lower.contains("identity could not be verified")
        || lower.contains("device key changed")
        || lower.contains("device group changed")
    {
        (
            "device_changed",
            l.pick("Check the device identity", "Проверьте устройство"),
            l.pick(
                "The current device or group differs from the selection.",
                "Текущее устройство или группа отличаются от выбранных.",
            ),
            l.pick(
                "Sync Devices, then select the gateway entry and verify its key again.",
                "Синхронизируйте устройства, выберите запись со шлюза и снова проверьте ключ.",
            ),
        )
    } else if lower.contains("permission denied")
        || lower.contains("authentication failed")
        || lower.contains("administrator authentication required")
        || lower.contains("host key verification failed")
        || lower.contains("incorrect password")
    {
        (
            "ssh_auth",
            l.pick("Could not log in to the server", "Не удалось войти на сервер"),
            l.pick(
                "The server did not accept the login, password, or SSH key.",
                "Сервер не принял логин, пароль или SSH-ключ.",
            ),
            l.pick(
                "Check the password and username in the server card, or confirm the server fingerprint if prompted.",
                "Проверьте пароль и логин в карточке сервера или подтвердите отпечаток сервера при запросе.",
            ),
        )
    } else if lower.contains("start openssh")
        || (lower.contains("ssh") && lower.contains("not found"))
    {
        (
            "ssh_missing",
            l.pick("OpenSSH is missing on this computer", "На компьютере не найден OpenSSH"),
            l.pick(
                "The system SSH client could not be started.",
                "Не удалось запустить системный клиент SSH.",
            ),
            l.pick(
                "On Windows 10/11, enable OpenSSH Client in Optional Features. On Linux, install openssh-client.",
                "В Windows включите «Клиент OpenSSH» в дополнительных компонентах. В Linux установите пакет openssh-client.",
            ),
        )
    } else if lower.contains("timed out")
        || lower.contains("connection refused")
        || lower.contains("no route to host")
        || lower.contains("name or service not known")
        || lower.contains("could not resolve hostname")
        || lower.contains("network is unreachable")
    {
        (
            "unreachable",
            l.pick("Server is unreachable", "Сервер не отвечает"),
            l.pick(
                "Could not connect to the server over the network.",
                "Не удалось подключиться к серверу по сети.",
            ),
            l.pick(
                "Check that the IP address and SSH port are right and the server is powered on in your hosting panel.",
                "Проверьте IP-адрес и порт SSH и убедитесь, что сервер включён в панели хостера.",
            ),
        )
    } else if lower.contains("x86-64") || lower.contains("x86_64") {
        (
            "arch",
            l.pick(
                "Unsupported server processor",
                "Неподдерживаемый процессор сервера",
            ),
            l.pick(
                "This VPS uses an unsupported CPU architecture (such as ARM).",
                "На этом сервере неподдерживаемая архитектура процессора (например, ARM).",
            ),
            l.pick(
                "Choose a standard Intel/AMD x86-64 Linux VPS in your hosting panel.",
                "Выберите обычный Linux VPS на базе Intel/AMD (x86-64) у хостера.",
            ),
        )
    } else if lower.contains("/dev/net/tun") {
        (
            "tun",
            l.pick("TUN networking is disabled", "На сервере выключен TUN"),
            l.pick(
                "The VPN tunnel driver (/dev/net/tun) is turned off on this VPS.",
                "Драйвер туннелей (/dev/net/tun) отключён на этом VPS.",
            ),
            l.pick(
                "Enable TUN/TAP in your hosting control panel and run the check again.",
                "Включите TUN/TAP в панели управления хостера и повторите проверку.",
            ),
        )
    } else if lower.contains("ipv6") {
        (
            "ipv6",
            l.pick(
                "IPv6 between servers is not ready",
                "IPv6 между серверами не настроен",
            ),
            l.pick(
                "Both servers need working public IPv6 addresses to talk to each other.",
                "Обоим серверам нужен рабочий публичный IPv6 для связи друг с другом.",
            ),
            l.pick(
                "Check that IPv6 is enabled on both VPS in the hosting panel.",
                "Убедитесь, что IPv6 включён на обоих серверах в панели хостера.",
            ),
        )
    } else if lower.contains("ipv4") {
        (
            "ipv4",
            l.pick("Public IPv4 is required", "Нужен публичный IPv4"),
            l.pick(
                "The server does not have a direct public IPv4 address.",
                "На сервере не обнаружен прямой публичный IPv4-адрес.",
            ),
            l.pick(
                "Make sure the VPS includes a dedicated public IPv4 address.",
                "Убедитесь, что к серверу подключён выделенный внешний IPv4-адрес.",
            ),
        )
    } else if lower.contains("docker") {
        (
            "docker",
            l.pick("Docker could not be prepared", "Не удалось подготовить Docker"),
            l.pick(
                "Automatic Docker installation supports Ubuntu and Debian 12/13. On other Linux systems, install Docker and Docker Compose v2 manually.",
                "Автоустановка Docker поддерживает Ubuntu и Debian 12/13. На других системах установите Docker и Docker Compose v2 вручную.",
            ),
            l.pick(
                "Use Ubuntu or Debian 12/13, or install Docker Engine on the server.",
                "Используйте Ubuntu или Debian 12/13 либо установите Docker Engine на сервере.",
            ),
        )
    } else if lower.contains("decrypt")
        || lower.contains("password")
        || lower.contains("неверный пароль")
        || lower.contains("tvpn-backup")
        || lower.contains("encrypted backup")
    {
        (
            "backup",
            l.pick(
                "Could not open the backup",
                "Не удалось открыть резервную копию",
            ),
            l.pick(
                "The backup file is damaged or the password did not match.",
                "Файл резервной копии повреждён или указан неверный пароль.",
            ),
            l.pick(
                "Check the password and make sure you selected a .tvpn backup file.",
                "Проверьте пароль и убедитесь, что выбран файл копии формата .tvpn.",
            ),
        )
    } else {
        (
            "unknown",
            l.pick("Something went wrong", "Не удалось выполнить действие"),
            l.pick(
                "An unexpected error occurred while talking to the server.",
                "Во время работы возникла непредвиденная ошибка.",
            ),
            l.pick(
                "Open Technical details below to see the exact message.",
                "Откройте «Технические подробности» ниже, чтобы увидеть детали.",
            ),
        )
    };

    FriendlyError {
        code,
        title: title.to_owned(),
        message: message.to_owned(),
        hint: hint.to_owned(),
        server,
        details,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::anyhow;
    use vpn_platform::ssh::AuthCancelled;

    #[test]
    fn maps_errors_to_bilingual_friendly_messages() {
        let cases = [
            (anyhow!(AuthCancelled), None, "cancelled"),
            (anyhow!("Invalid IPv4 DNS address"), None, "client_dns"),
            (anyhow!("Use a valid HTTPS webhook URL"), None, "webhook"),
            (
                anyhow!("Gateway identity changed. Refresh devices."),
                None,
                "device_changed",
            ),
            (
                anyhow!("Permission denied (publickey,password) on B"),
                Some(Role::B),
                "ssh_auth",
            ),
            (anyhow!("Start OpenSSH: not found"), None, "ssh_missing"),
            (anyhow!("SSH login timed out"), Some(Role::A), "unreachable"),
            (
                anyhow!("The current node image requires an x86-64 Linux VPS (B)"),
                Some(Role::B),
                "arch",
            ),
            (
                anyhow!("Enable /dev/net/tun in the hosting panel for server A"),
                None,
                "tun",
            ),
            (
                anyhow!("Server B needs a public IPv6 and default IPv6 route"),
                Some(Role::B),
                "ipv6",
            ),
            (
                anyhow!("A host-bound public IPv4 address is required"),
                None,
                "ipv4",
            ),
            (
                anyhow!("Server A needs Docker Engine and Compose v2"),
                Some(Role::A),
                "docker",
            ),
            (anyhow!("Could not decrypt tvpn-backup"), None, "backup"),
        ];
        for (err, role, expected) in cases {
            let ru = map_error(&err, role, Language::Ru);
            let en = map_error(&err, role, Language::En);
            assert_eq!(ru.code, expected);
            assert_eq!(en.code, expected);
            assert!(!ru.title.is_empty() && !ru.message.is_empty() && !ru.hint.is_empty());
            assert!(!en.title.is_empty() && !en.message.is_empty() && !en.hint.is_empty());
        }
        let b = map_error(
            &anyhow!("Enable /dev/net/tun for server B"),
            None,
            Language::Ru,
        );
        assert_eq!(b.server, Some("Сервер B (за рубежом)"));
    }
}
