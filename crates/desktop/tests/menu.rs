use std::{
    io::Write,
    process::{Command, Stdio},
};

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
