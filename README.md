# VPN Access

**Русский** · [English](README.en.md)

Личный VPN на двух VPS. Устройство подключается к A в России по IPv4. Российские IP открываются с A, остальные — с B за рубежом. Приложение для macOS, Windows и Linux настраивает серверы по SSH и выдаёт доступ по QR-коду или файлу.

## Скачать

| Система | Intel / AMD (x64) | ARM64 |
| --- | --- | --- |
| macOS | [Mac с Intel](https://github.com/nullhtp/two-vps-vpn/releases/latest/download/VPNAccess-macOS-x64.tar.gz) | [Mac с Apple Silicon](https://github.com/nullhtp/two-vps-vpn/releases/latest/download/VPNAccess-macOS-arm64.tar.gz) |
| Windows | [Windows x64](https://github.com/nullhtp/two-vps-vpn/releases/latest/download/VPNAccess-Windows-x64.zip) | [Windows ARM64](https://github.com/nullhtp/two-vps-vpn/releases/latest/download/VPNAccess-Windows-arm64.zip) |
| Linux | [Linux x64](https://github.com/nullhtp/two-vps-vpn/releases/latest/download/VPNAccess-Linux-x64.tar.gz) | [Linux ARM64](https://github.com/nullhtp/two-vps-vpn/releases/latest/download/VPNAccess-Linux-arm64.tar.gz) |

[Последний релиз](https://github.com/nullhtp/two-vps-vpn/releases/latest) · [Контрольные суммы SHA‑256](https://github.com/nullhtp/two-vps-vpn/releases/latest/download/SHA256SUMS) · [Управление и резервные копии](docs/operations.ru.md)

![Первый запуск VPN Access с выбором настройки двух серверов или восстановления копии](docs/images/home-ru.png)

## Первый запуск

1. Подготовьте два Linux VPS на Intel/AMD x86‑64 с публичными IPv4, IPv6, TUN и доступом root или sudo. Для автоматической установки Docker подойдёт Ubuntu. Между серверами должен работать IPv6.
2. Скачайте архив для своего компьютера из таблицы выше и распакуйте его целиком. На Mac откройте `Open VPN Access.command`, в Windows — `VPNAccess.exe`, в Linux запустите `./VPNAccess`.
3. Выберите **Настроить два сервера**, введите IP и SSH-логины A и B, проверьте порты и подтвердите установку. SSH запросит пароли на вашем компьютере. Приложение покажет ход передачи образа на каждый сервер и результат проверки связи A ↔ B. Клавиша **L** переключает язык.
4. После установки нажмите **Enter · Подключить устройство** и дайте ему имя. Если VPN уже настроен и у вас есть архив, на первом экране выберите **Восстановить копию**.

## Как идёт трафик

```mermaid
flowchart LR
    D["Телефон или компьютер"] -->|"VPN по IPv4"| A["A · Россия"]
    A -->|"Российский IP"| R["Сайт видит IP сервера A"]
    A -->|"Зашифрованный туннель по IPv6"| B["B · за рубежом"]
    B --> W["Сайт видит IP сервера B"]
```

Это маршрут группы **Прямой вход**. Введите домен в **Проверить сайт**, чтобы узнать, увидит ли сайт IP сервера A в России или B за рубежом. Если у домена несколько адресов с разными выходами, приложение покажет маршрут каждого. В группе **Исходный вход** VPN завершается на B, есть и резервное подключение напрямую к B.

## Как выдать доступ

После настройки **Enter** на главном экране открывает **Добавить устройство**. Дайте устройству имя и выберите способ передачи.

- **Телефон рядом**. Откройте QR, отсканируйте его в AmneziaVPN и нажмите **Подключиться**. Приложение до 30 секунд ждёт первого обмена с устройством. **Enter** или **Esc** возвращает к профилю. [Как отсканировать QR в AmneziaVPN](https://docs.amnezia.org/ru/documentation/instructions/connect-via-qr-code/)
- **Отправить доступ**. Введите путь для файла `.conf` или выберите папку через **?**. Рядом появится текстовая инструкция. Передайте оба файла получателю. [Как открыть файл в AmneziaVPN](https://docs.amnezia.org/ru/documentation/instructions/connect-via-config/)
- **Несколько устройств**. В **Добавить несколько** проверьте предложенные имена. Например, если уже есть `Семья-01` и `Семья-02`, можно создать `Семья-03` и `Семья-04` с собственными ключами или снова сохранить первые два профиля.

**Устройства** открывает сохранённые профили даже без SSH. Для повторной передачи выберите устройство, для проверки связи или отзыва доступа нажмите **R**. В **Проверить VPN** видны состояние каждого сервера, время проверки и связь A ↔ B. Повторная установка и выбор группы находятся в **Серверах**.

Из клона репозитория меню запускается командой `./vpn` (Windows — `VPN Access.cmd`). Для сборки из исходников нужен Rust 1.94 или новее. [Сборка и тесты](docs/operations.ru.md#из-исходников)
