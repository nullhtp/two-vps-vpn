## Что нового в 2.4.1

- Исправлен запуск в Windows: после старта приложение открывает веб-интерфейс в браузере по умолчанию вместо Проводника.
- При запуске VPN Access открывает мастер в браузере. Вставьте данные двух VPS из письма хостера, проверьте адреса и порты, затем подтвердите установку. Для терминального интерфейса используйте `--tui`.
- Пошаговая инструкция по заказу двух VPS со скриншотами доступна на первом экране и в мастере настройки.
- Сохранённый профиль можно передать QR-кодом, ссылкой `vpn://` или HTML-инструкцией. При групповой выдаче приложение собирает файлы устройств в ZIP. После обновления серверов новые гости получают также индивидуальную ссылку VLESS/REALITY для подключения по TCP.
- В разделе **Устройства** синхронизация показывает время последнего соединения и объём трафика по AmneziaWG. В **Настройках** можно проверить версии обоих серверов, обновить их, настроить уведомления и выбрать DNS для профилей устройств.
- Мастер устанавливает Docker на Debian 12 и 13. Зашифрованная копия `.tvpn` теперь сохраняет выбранные DNS-серверы и гостевые ключи VLESS вместе с профилями AmneziaWG.

Распакуйте архив для своей ОС и архитектуры целиком. Внутри находятся приложение и образ для двух Linux VPS на x86‑64. [Первый запуск](https://github.com/nullhtp/two-vps-vpn/blob/v2.4.1/README.md#первый-запуск)

## What’s new in 2.4.1

- Fixed Windows launch so starting the app opens the Web UI in the default browser instead of File Explorer.
- VPN Access opens a setup wizard in your browser. Paste the details for both VPSs from your hosting email, review their addresses and ports, then confirm installation. Run with `--tui` for the terminal interface.
- A step-by-step guide with screenshots for ordering both VPSs is available on the welcome screen and in the setup wizard.
- Share a saved profile by QR code, `vpn://` link or offline HTML instructions. Export a batch of device profiles in one ZIP. After a server update, new guests also receive an individual VLESS/REALITY link for connecting over TCP.
- **Devices** shows the last handshake and AmneziaWG traffic counters after a sync. In **Settings** you can check and update both server versions, configure monitoring alerts and choose DNS servers for device profiles.
- Setup can install Docker on Debian 12 and 13. An encrypted `.tvpn` backup now saves the DNS selection and guest VLESS credentials alongside AmneziaWG profiles.

Extract the archive for your operating system and architecture in full. It contains the app and the server image for both x86‑64 Linux VPSs. [First run](https://github.com/nullhtp/two-vps-vpn/blob/v2.4.1/README.en.md#first-run)
