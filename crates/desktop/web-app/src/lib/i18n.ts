import type { Language } from "./types";

export const DICT = {
  ru: {
    brand: "VPN Access",
    nav_devices: "Устройства",
    nav_route: "Проверить сайт",
    nav_backup: "Копия",
    nav_settings: "Настройки",
    quit: "Выйти",
    theme_auto: "Авто",
    theme_light: "Светлая",
    theme_dark: "Тёмная",
    session_closed_title: "Сеанс завершён",
    session_closed_body: "Локальный сервер остановлен. Вкладку можно закрыть.",

    welcome_title: "Личный VPN на двух серверах",
    welcome_sub:
      "Российские сайты открываются напрямую через сервер в России, остальные — через сервер за рубежом. Установка проходит сама, без команд в терминале.",
    welcome_setup_btn: "Настроить мой VPN",
    welcome_restore_btn: "Восстановить из копии",
    checklist_title: "Что понадобится перед началом",
    checklist_items: [
      "Два Linux VPS (Intel/AMD x86-64): один в России (A) и один за рубежом (B).",
      "Система Ubuntu 22.04 или 24.04 (Docker установится сам).",
      "Включённые публичный IPv4, публичный IPv6 и TUN/TAP в панели хостера.",
      "Из письма хостера достаточно IP-адреса и пароля.",
    ],

    wiz_step_1: "01 / 04 · Серверы",
    wiz_step_2: "02 / 04 · Проверка",
    wiz_step_3: "03 / 04 · Установка",
    wiz_step_4: "04 / 04 · Готово",

    setup_title: "Настройка двух серверов",
    setup_sub: "Введите IP и пароль из письма хостера. Пароли не сохраняются на диск.",
    server_a_title: "Сервер A · Россия",
    server_b_title: "Сервер B · За рубежом",
    field_address: "IP-адрес или хост",
    field_address_ph: "203.0.113.10",
    field_password: "Пароль",
    field_password_ph: "Пусто, если по SSH-ключу",
    show_pass: "Показать",
    hide_pass: "Скрыть",
    paste_toggle: "Вставить из письма",
    paste_ph: "Вставьте письмо от хостера — IP, логин, порт и пароль подставятся сами",
    paste_apply: "Подставить",
    paste_applied: "Данные подставлены",
    paste_empty: "IP или пароль не найдены",
    advanced_ssh: "Логин, порт и SSH-конфиг",
    field_login: "Логин",
    field_port: "Порт SSH",
    field_ssh_config: "Путь к ~/.ssh/config",
    enroll_key_label: "Запомнить доступ по защищённому ключу",
    enroll_key_hint: "Дальше можно будет управлять серверами без ввода пароля.",
    setup_check_btn: "Проверить серверы",
    back: "Назад",
    cancel: "Отмена",

    review_title: "Серверы готовы к установке",
    review_sub: "Оба сервера подходят и видят друг друга по IPv6.",
    review_ports_toggle: "Показать порты",
    review_edit_btn: "Изменить",
    review_install_btn: "Начать установку",

    install_title: "Устанавливаем VPN",
    install_sub: "Обычно занимает 1–2 минуты.",
    preflight_title: "Проверяем серверы",
    preflight_sub: "Подключаемся и проверяем сеть.",
    milestone_connect: "Подключение к серверам",
    milestone_prepare: "Подготовка и загрузка сервиса",
    milestone_link: "Связь между Россией и зарубежом",
    milestone_start: "Запуск VPN и ключей",
    milestone_verify: "Проверка туннеля",

    done_verified_title: "VPN установлен и работает",
    done_verified_sub: "Оба сервера настроены и обмениваются трафиком.",
    done_pending_title: "Серверы настроены, связь проверяется",
    done_pending_sub:
      "Сервисы запущены, но туннель ещё не ответил. Проверьте связь ещё раз или сразу добавьте телефон.",
    connect_first_phone: "Подключить первый телефон",
    check_again: "Проверить ещё раз",
    connect_anyway: "Подключить устройство",
    go_devices: "К устройствам",

    auth_hostkey_title: "Подтвердите сервер",
    auth_hostkey_body: "Первое подключение к этому серверу с этого компьютера.",
    auth_trust_btn: "Доверять",
    auth_password_title: "Пароль от сервера",
    auth_passphrase_title: "Пароль от SSH-ключа",
    auth_sudo_title: "Пароль sudo",
    auth_submit: "Продолжить",
    tech_details: "Подробности",

    health_unchecked: "Туннель не проверен",
    health_ok: "VPN работает",
    health_issue: "Проблема со связью",
    health_check_btn: "Проверить",
    health_checking: "Проверяем…",
    last_checked: "проверено",
    last_verified_prefix: "успешно",

    devices_title: "Устройства",
    add_device: "Добавить устройство",
    add_batch: "Несколько",
    refresh_devices: "Обновить",
    owner_badge: "Владелец",
    local_saved: "Готов на этом компьютере",
    local_missing: "Создан на другом компьютере",
    never_seen: "Ещё не подключался",
    seen_prefix: "Был в сети",
    status_unchecked: "Связь не проверялась",
    duplicate_tag_local: "Локально",
    duplicate_tag_gateway: "На сервере",

    qr_scan_title: "Отсканируйте в AmneziaVPN (+ -> QR-код)",
    qr_code_of: "{i} из {n}",
    qr_prev: "Назад",
    qr_next: "Дальше",
    qr_show_all: "Все коды",
    qr_show_one: "По одному",

    watch_waiting: "Ждём подключения телефона…",
    watch_connected: "Телефон подключился!",
    watch_stop: "Стоп",
    watch_start: "Отследить подключение",

    share_html_btn: "Открытка HTML",
    share_conf_btn: "Файл .conf",
    share_msg_btn: "Скопировать текст",
    copied_toast: "Инструкция скопирована",

    owner_files_hint: "Ваши личные профили. Владельца нельзя случайно отключить.",
    revoke_btn: "Отключить",
    revoke_confirm_title: "Отключить «{name}»?",
    revoke_confirm_body: "Устройство сразу потеряет доступ к VPN.",
    revoke_confirm_btn: "Отключить",

    add_modal_title: "Новое устройство",
    add_modal_label: "Название",
    add_modal_ph: "Например: Телефон мамы",
    quick_device_names: ["Мой телефон", "Ноутбук", "Планшет", "Телефон мамы"],
    add_modal_btn: "Создать",
    dup_title: "«{name}» уже существует",
    dup_body: "Открыть прежний ключ или выбрать другое имя?",
    dup_open: "Открыть существующее",
    dup_rename: "Другое имя",

    batch_title: "Добавить несколько",
    batch_mode_list: "Списком",
    batch_mode_prefix: "По номеру",
    batch_list_label: "Имена (по одному на строке)",
    batch_list_ph: "Телефон Ани\nПланшет\nНоутбук",
    batch_prefix_label: "Префикс",
    batch_count_label: "Количество",
    batch_start_label: "С номера",
    batch_submit: "Создать",
    batch_done_title: "Создано устройств: {n}",

    route_title: "Проверить сайт",
    route_sub: "Узнайте, через какой сервер откроется домен при включённом VPN.",
    route_input_ph: "Например: youtube.com",
    route_examples: "Примеры:",
    route_btn: "Проверить",
    clear_input: "Очистить",

    backup_title: "Резервная копия",
    backup_sub: "Перенос профилей и настроек на другой компьютер.",
    backup_note: "Архив хранит ключи и настройки этого компьютера; серверные тома копируются отдельно.",
    backup_tab_export: "Сохранить копию",
    backup_tab_restore: "Восстановить",
    backup_export_title: "Сохранить копию",
    backup_pass_label: "Пароль",
    backup_pass2_label: "Повтор пароля",
    backup_pass_mismatch: "Пароли не совпадают",
    backup_export_btn: "Скачать .tvpn",
    backup_restore_title: "Восстановить",
    backup_drop_label: "Выберите или перетащите файл .tvpn",
    backup_restore_pass: "Пароль от копии",
    backup_restore_btn: "Восстановить",
    backup_pick_pair: "Выберите пару серверов из архива:",
    backup_restored_ok: "Копия восстановлена",

    settings_title: "Настройки",
    settings_lang_title: "Язык",
    settings_theme_title: "Тема",
    settings_mode_title: "Маршрут для новых устройств",
    mode_direct_title: "Умный режим (по умолчанию)",
    mode_direct_desc: "Российские сайты напрямую через A, остальные через B за рубежом.",
    mode_original_title: "Всё через зарубеж",
    mode_original_desc: "Весь трафик выходит через зарубежный сервер B.",
    settings_servers_title: "Серверы",
    settings_key_on: "Ключ приложения включён",
    settings_key_off: "Используются ваши SSH-ключи или пароль",
    settings_rerun: "Настроить заново",
    settings_diag_btn: "Проверить связь",
    group_updated: "Режим обновлён",
  },
  en: {
    brand: "VPN Access",
    nav_devices: "Devices",
    nav_route: "Check website",
    nav_backup: "Backup",
    nav_settings: "Settings",
    quit: "Quit",
    theme_auto: "Auto",
    theme_light: "Light",
    theme_dark: "Dark",
    session_closed_title: "Session closed",
    session_closed_body: "The local server has stopped. You can close this tab.",

    welcome_title: "Personal VPN on two servers",
    welcome_sub:
      "Local sites open fast via Russia; international sites exit abroad. Automatic setup without terminal commands.",
    welcome_setup_btn: "Set up my VPN",
    welcome_restore_btn: "Restore from backup",
    checklist_title: "What you need before starting",
    checklist_items: [
      "Two Linux VPSs (Intel/AMD x86-64): one in Russia (A) and one abroad (B).",
      "Ubuntu 22.04 or 24.04 (Docker installs automatically).",
      "Public IPv4, public IPv6, and TUN/TAP enabled in your hosting panel.",
      "Just the IP address and password from your hosting email.",
    ],

    wiz_step_1: "01 / 04 · Servers",
    wiz_step_2: "02 / 04 · Review",
    wiz_step_3: "03 / 04 · Install",
    wiz_step_4: "04 / 04 · Done",

    setup_title: "Set up two servers",
    setup_sub: "Enter the IP and password from your hosting email. Passwords are never saved to disk.",
    server_a_title: "Server A · Russia",
    server_b_title: "Server B · Abroad",
    field_address: "IP address or host",
    field_address_ph: "203.0.113.10",
    field_password: "Password",
    field_password_ph: "Blank if using an SSH key",
    show_pass: "Show",
    hide_pass: "Hide",
    paste_toggle: "Paste from email",
    paste_ph: "Paste your hosting email — IP, login, port, and password fill automatically",
    paste_apply: "Fill",
    paste_applied: "Fields filled",
    paste_empty: "No IP or password found",
    advanced_ssh: "Login, port & SSH config",
    field_login: "Login",
    field_port: "SSH port",
    field_ssh_config: "Path to ~/.ssh/config",
    enroll_key_label: "Remember access with a secure key",
    enroll_key_hint: "Future actions won't ask for server passwords.",
    setup_check_btn: "Check servers",
    back: "Back",
    cancel: "Cancel",

    review_title: "Servers ready to install",
    review_sub: "Both servers are compatible and linked over IPv6.",
    review_ports_toggle: "Show ports",
    review_edit_btn: "Edit",
    review_install_btn: "Start installation",

    install_title: "Installing VPN",
    install_sub: "Usually takes 1–2 minutes.",
    preflight_title: "Checking servers",
    preflight_sub: "Connecting and verifying compatibility.",
    milestone_connect: "Connecting to both servers",
    milestone_prepare: "Preparing and uploading service",
    milestone_link: "Linking Russia and abroad servers",
    milestone_start: "Starting VPN and keys",
    milestone_verify: "Verifying tunnel",

    done_verified_title: "VPN is installed and working",
    done_verified_sub: "Both servers are configured and exchanging encrypted traffic.",
    done_pending_title: "Servers installed — link check pending",
    done_pending_sub:
      "Services are running, though the tunnel has not answered yet. Check again or add a device anyway.",
    connect_first_phone: "Connect my first phone",
    check_again: "Check again",
    connect_anyway: "Add a device anyway",
    go_devices: "Go to Devices",

    auth_hostkey_title: "Trust this server",
    auth_hostkey_body: "First connection to this server from this computer.",
    auth_trust_btn: "Trust",
    auth_password_title: "Server password",
    auth_passphrase_title: "SSH key passphrase",
    auth_sudo_title: "Administrator password (sudo)",
    auth_submit: "Continue",
    tech_details: "Details",

    health_unchecked: "Tunnel unchecked",
    health_ok: "VPN is working",
    health_issue: "Connection issue",
    health_check_btn: "Check",
    health_checking: "Checking…",
    last_checked: "checked",
    last_verified_prefix: "last ok",

    devices_title: "Devices",
    add_device: "Add device",
    add_batch: "Multiple",
    refresh_devices: "Refresh",
    owner_badge: "Owner",
    local_saved: "Ready on this computer",
    local_missing: "Created on another computer",
    never_seen: "Never connected",
    seen_prefix: "Last seen",
    status_unchecked: "Not checked yet",
    duplicate_tag_local: "Local",
    duplicate_tag_gateway: "Gateway",

    qr_scan_title: "Scan in AmneziaVPN (+ -> QR code)",
    qr_code_of: "{i} of {n}",
    qr_prev: "Prev",
    qr_next: "Next",
    qr_show_all: "All codes",
    qr_show_one: "One by one",

    watch_waiting: "Waiting for your phone to connect…",
    watch_connected: "Phone connected!",
    watch_stop: "Stop",
    watch_start: "Watch for connection",

    share_html_btn: "HTML card",
    share_conf_btn: ".conf file",
    share_msg_btn: "Copy message",
    copied_toast: "Instructions copied",

    owner_files_hint: "Your personal profiles. The Owner profile cannot be revoked.",
    revoke_btn: "Revoke",
    revoke_confirm_title: 'Revoke "{name}"?',
    revoke_confirm_body: "This device will lose VPN access immediately.",
    revoke_confirm_btn: "Revoke",

    add_modal_title: "New device",
    add_modal_label: "Name",
    add_modal_ph: "Example: Mom's Phone",
    quick_device_names: ["My Phone", "Laptop", "Tablet", "Family Phone"],
    add_modal_btn: "Create",
    dup_title: '"{name}" already exists',
    dup_body: "Open the existing key or choose another name?",
    dup_open: "Open existing",
    dup_rename: "Choose another name",

    batch_title: "Add multiple devices",
    batch_mode_list: "List",
    batch_mode_prefix: "Numbered",
    batch_list_label: "Names (one per line)",
    batch_list_ph: "Mom Phone\nTablet\nLaptop",
    batch_prefix_label: "Prefix",
    batch_count_label: "Count",
    batch_start_label: "Start at",
    batch_submit: "Create",
    batch_done_title: "Devices created: {n}",

    route_title: "Check website",
    route_sub: "See which server opens a domain when VPN is on.",
    route_input_ph: "Example: youtube.com",
    route_examples: "Try:",
    route_btn: "Check",
    clear_input: "Clear",

    backup_title: "Backup",
    backup_sub: "Move profiles and settings to another computer.",
    backup_note: "Backs up this computer's keys and settings; server volumes are backed up separately.",
    backup_tab_export: "Save backup",
    backup_tab_restore: "Restore",
    backup_export_title: "Save backup",
    backup_pass_label: "Password",
    backup_pass2_label: "Repeat password",
    backup_pass_mismatch: "Passwords do not match",
    backup_export_btn: "Download .tvpn",
    backup_restore_title: "Restore",
    backup_drop_label: "Choose or drop a .tvpn file",
    backup_restore_pass: "Backup password",
    backup_restore_btn: "Restore",
    backup_pick_pair: "Select a server pair from this archive:",
    backup_restored_ok: "Backup restored",

    settings_title: "Settings",
    settings_lang_title: "Language",
    settings_theme_title: "Theme",
    settings_mode_title: "Route mode for new devices",
    mode_direct_title: "Smart mode (default)",
    mode_direct_desc: "Russian sites open directly via A; others exit abroad via B.",
    mode_original_title: "All traffic via abroad",
    mode_original_desc: "All traffic exits through abroad server B.",
    settings_servers_title: "Servers",
    settings_key_on: "App key enrolled",
    settings_key_off: "Using your SSH keys or password",
    settings_rerun: "Re-run setup",
    settings_diag_btn: "Check tunnel",
    group_updated: "Mode updated",
  },
} as const;

type DictTable = typeof DICT.ru;
export type DictKey = keyof DictTable;

export function t(lang: Language, key: DictKey, vars: Record<string, string | number> = {}): string {
  const table = DICT[lang === "ru" ? "ru" : "en"] || DICT.en;
  let str = String((table[key] ?? DICT.en[key] ?? key) as string);
  for (const [k, v] of Object.entries(vars)) {
    str = str.replaceAll(`{${k}}`, String(v));
  }
  return str;
}

export function tList(lang: Language, key: "checklist_items" | "quick_device_names"): readonly string[] {
  const table = DICT[lang === "ru" ? "ru" : "en"] || DICT.en;
  return table[key];
}

export function formatLocalRelative(unixSeconds: number | null | undefined, lang: Language): string {
  if (!unixSeconds || unixSeconds <= 0) {
    return t(lang, "never_seen");
  }
  const locale = lang === "ru" ? "ru" : "en";
  const nowSec = Math.floor(Date.now() / 1000);
  const diffSec = unixSeconds - nowSec;
  const abs = Math.abs(diffSec);
  const rtf = new Intl.RelativeTimeFormat(locale, { numeric: "auto" });
  if (abs < 60) {
    return rtf.format(Math.round(diffSec), "second");
  }
  if (abs < 3600) {
    return rtf.format(Math.round(diffSec / 60), "minute");
  }
  if (abs < 86400) {
    return rtf.format(Math.round(diffSec / 3600), "hour");
  }
  return rtf.format(Math.round(diffSec / 86400), "day");
}

export function formatLocalExact(unixSeconds: number | null | undefined, lang: Language): string {
  if (!unixSeconds || unixSeconds <= 0) return "";
  const locale = lang === "ru" ? "ru-RU" : "en-US";
  return new Intl.DateTimeFormat(locale, {
    dateStyle: "medium",
    timeStyle: "short",
  }).format(new Date(unixSeconds * 1000));
}
