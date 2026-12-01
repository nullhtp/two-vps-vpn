use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn invalid_backup_can_be_corrected_or_browsed_before_ssh_and_password() {
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("state");
    let folder = temp.path().join("backups");
    fs::create_dir(&state).unwrap();
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("other.txt"), b"not a VPN archive").unwrap();
    fs::write(
        state.join("backup-folder.json"),
        serde_json::to_vec(&folder).unwrap(),
    )
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_VPNAccess"))
        .arg("--state-dir")
        .arg(&state)
        .env("LC_ALL", "ru_RU.UTF-8")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(
        child.stdin.take().unwrap(),
        "2\n{}\n?\n1\n/назад\nq",
        folder.join("missing.tvpn").display()
    )
    .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let menu = String::from_utf8(out.stdout).unwrap();
    let errors = String::from_utf8(out.stderr).unwrap();
    assert!(menu.contains("отдельные копии серверных томов") && menu.contains("1  other.txt"));
    assert!(errors.contains("Файл не найден") && errors.contains("Выберите зашифрованную копию"));
    assert!(!menu.contains("SSH-конфиг") && !errors.contains("Пароль копии"));
    let cli = Command::new(env!("CARGO_BIN_EXE_VPNAccess"))
        .arg("backup-restore")
        .arg(folder.join("other.txt"))
        .arg("--state-dir")
        .arg(state)
        .env("LC_ALL", "ru_RU.UTF-8")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!cli.status.success());
    assert!(String::from_utf8(cli.stderr)
        .unwrap()
        .contains("Выберите зашифрованную копию"));
}

#[test]
fn first_run_offers_restore_and_keeps_server_a_when_b_has_a_bad_port() {
    let temp = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_VPNAccess"))
        .arg("--state-dir")
        .arg(temp.path().join("state"))
        .env("LC_ALL", "ru_RU.UTF-8")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Cancel while re-entering B's port, before making any SSH connection.
    child
        .stdin
        .take()
        .unwrap()
        .write_all("1\nqa-a\n\n\nqa-b\n\nwrong\n0\n/назад\nq\n".as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let menu = String::from_utf8(out.stdout).unwrap();
    let errors = String::from_utf8(out.stderr).unwrap();
    assert!(menu.contains("Восстановить копию"));
    assert!(!menu.contains("Добавить устройство"));
    assert_eq!(menu.matches("Сервер A · Россия").count(), 1);
    assert_eq!(menu.matches("Сервер B · за рубежом").count(), 1);
    assert_eq!(errors.matches("Введите порт SSH от 1 до 65535").count(), 2);
}

#[cfg(unix)]
#[test]
fn interactive_setup_correction_and_offline_sharing() {
    terminal_scenario("terminal.py");
}

#[cfg(unix)]
#[test]
fn interactive_installation_and_device_management() {
    terminal_scenario("online.py");
}

#[cfg(unix)]
fn terminal_scenario(file: &str) {
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join(file);
    let status = Command::new("python3")
        .arg("-B")
        .arg(script)
        .arg(env!("CARGO_BIN_EXE_VPNAccess"))
        .status()
        .unwrap();
    assert!(status.success());
}
