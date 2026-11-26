## Что нового в 2.1.0

- При первом запуске можно настроить два сервера или восстановить резервную копию. Мастер показывает текущий этап для каждого сервера, объём переданного образа и время ожидания.
- Сразу после установки можно подключить устройство по QR-коду или сохранить файл `.conf`. В меню «Устройства» видно время последней связи. Оттуда же можно повторно сохранить профиль.
- Папку для конфигураций можно выбрать в меню или указать через `--output-dir`. Приложение запоминает выбор в меню. Прерванную выдачу нескольких профилей можно продолжить с прежними ключами. Файлы с другим содержимым сохраняются.
- После восстановления серверы и язык доступны сразу. Если SSH-конфигурация переехала, можно указать её новый путь и продолжить работу с сохранёнными профилями.

Скачайте архив для своей ОС и архитектуры и распакуйте его целиком. Внутри есть приложение и образ для двух Linux VPS x86-64. [Первый запуск](https://github.com/nullhtp/two-vps-vpn/blob/v2.1.0/README.md#первый-запуск)

## What’s new in 2.1.0

- On first launch, choose between setting up two servers and restoring a backup. The installer shows the current stage on each server, the amount of image data transferred, and elapsed time.
- Connect a device by QR code or save its `.conf` file as soon as setup finishes. The Devices menu shows the last handshake and lets you export the profile again.
- Choose a folder in the menu or pass `--output-dir` on the command line. The menu remembers your folder. Resume an interrupted batch with the same keys. Existing files with different contents are preserved.
- Restoring a backup applies the server pair and language immediately. If your SSH configuration has moved, select its new path to keep using your saved profiles.

Download the archive for your operating system and architecture and extract it in full. It contains the desktop app and the server image for both x86-64 Linux VPSs. [First run](https://github.com/nullhtp/two-vps-vpn/blob/v2.1.0/README.en.md#first-run)
