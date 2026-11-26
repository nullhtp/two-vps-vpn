## Что нового в 2.2.0

- После настройки первым пунктом стало «Добавить устройство». Рядом находятся «Устройства» и «Проверить VPN», а повторная установка доступна в «Серверах».
- При групповой выдаче заранее видны имена. Когда уже есть `Семья-01` и `Семья-02`, можно создать следующие два устройства с новыми ключами или повторно сохранить прежние профили.
- Для телефона рядом можно показать QR. Для отправки приложение сохраняет в выбранную папку файл `.conf` и инструкцию. Оно проверяет первый обмен с устройством до 30 секунд. Нажмите Enter или Esc, чтобы вернуться к профилю.
- Сохранённые профили и QR доступны без SSH. «Проверить VPN» показывает состояние каждого сервера и туннеля A ↔ B. «Проверить сайт» объясняет, где выходят адреса домена, в том числе когда выходы различаются.
- При восстановлении нажмите **?**, чтобы выбрать архив в знакомой папке. Приложение проверяет формат до запроса SSH-настроек и пароля и запоминает расположение последней копии.

Скачайте архив для своей ОС и архитектуры и распакуйте целиком. Внутри находятся приложение и серверный образ для двух Linux VPS x86-64. [Первый запуск](https://github.com/nullhtp/two-vps-vpn/blob/v2.2.0/README.md#первый-запуск)

## What’s new in 2.2.0

- After setup, **Add a device** is the first action. **Devices** and **Check VPN** are next. Open **Servers** to run setup again.
- Preview names before sharing a batch. If `Family-01` and `Family-02` already exist, you can create the next two devices with fresh keys or save copies of the original profiles.
- Show a QR code for a nearby phone, or save a `.conf` and a short guide together to send to someone. The app checks for a device handshake for up to 30 seconds. Press Enter or Esc to return to the profile.
- Saved profiles and QR codes are available offline. **Check VPN** shows each server and the A ↔ B tunnel separately. Website lookup explains where the domain’s addresses exit, including when they use different servers.
- Press **?** during restore to browse for an archive. The app remembers the last backup folder and checks the file format before asking for SSH settings or a password.

Download the archive for your operating system and architecture and extract it in full. It contains the app and the server image for both x86-64 Linux VPSs. [First run](https://github.com/nullhtp/two-vps-vpn/blob/v2.2.0/README.en.md#first-run)
