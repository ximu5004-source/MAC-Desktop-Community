use super::*;

pub(super) struct Sandbox(pub(super) String);

impl Sandbox {
    pub(super) fn new() -> Self {
        let id = windows::core::GUID::new().unwrap().to_u128();
        let name = format!(r"Software\MACDesktop.LoginTest-{id:032x}");
        let (_, disposition) = cu().create_subkey(&name).unwrap();
        assert_eq!(disposition, REG_CREATED_NEW_KEY);
        Self(name)
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = cu().delete_subkey_all(&self.0);
    }
}

const INSTALLED: &str = r#""C:\Users\测试用户\我的应用\MAC Desktop\mac-desktop.exe""#;
const PORTABLE: &str = r#""E:\便携版\mac-desktop.exe""#;

#[test]
fn login_round_trip_quotes_executable_and_preserves_other_apps() {
    let cmd = command(Path::new(INSTALLED.trim_matches('"'))).unwrap();
    assert_eq!(cmd, INSTALLED);
    assert_eq!(read().unwrap(), State::Off);
    assert!(root().open_subkey(RUN).is_err());
    let (run, _) = root().create_subkey(RUN).unwrap();
    run.set_value("Unrelated", &"keep").unwrap();
    apply(&root(), &cmd, State::Off, true).unwrap();
    assert_eq!(run.get_value::<String, _>(NAME).unwrap(), INSTALLED);
    assert_eq!(inspect(&root(), &cmd).unwrap().0, State::On);
    apply(&root(), &cmd, State::On, false).unwrap();
    assert_eq!(inspect(&root(), &cmd).unwrap().0, State::Off);
    assert!(value(&root(), RUN).unwrap().is_none());
    assert_eq!(run.get_value::<String, _>("Unrelated").unwrap(), "keep");
}

#[test]
fn windows_disable_is_observed_and_reenable_is_explicit() {
    set(State::Off, true).unwrap();
    set_startup(&root(), "Run", NAME, false).unwrap();
    assert_eq!(read().unwrap(), State::Disabled);
    set(State::Disabled, true).unwrap();
    assert_eq!(read().unwrap(), State::On);
    set(State::On, false).unwrap();
    assert_eq!(read().unwrap(), State::Off);
}

#[test]
fn stale_switch_cannot_remove_another_copy_or_replace_unrelated_commands() {
    let hive = root();
    apply(&hive, INSTALLED, State::Off, true).unwrap();
    assert_eq!(inspect(&hive, PORTABLE).unwrap().0, State::OtherCopy);
    apply(&hive, PORTABLE, State::OtherCopy, true).unwrap();
    assert!(apply(&hive, INSTALLED, State::On, false).is_err());
    assert_eq!(inspect(&hive, PORTABLE).unwrap().0, State::On);
    let run = hive.open_subkey_with_flags(RUN, KEY_ALL_ACCESS).unwrap();
    for foreign in [r#""C:\Other.exe""#, r#""C:\mac-desktop.exe" --preview"#] {
        run.set_value(NAME, &foreign).unwrap();
        assert!(apply(&hive, PORTABLE, State::Off, true).is_err());
        assert_eq!(run.get_value::<String, _>(NAME).unwrap(), foreign);
    }
}

#[test]
fn invalid_or_too_long_paths_and_managed_entries_are_not_written() {
    assert!(command(Path::new("mac-desktop.exe")).is_err());
    assert!(
        command(Path::new(&format!(
            r"C:\{}\mac-desktop.exe",
            "盘".repeat(250)
        )))
        .is_err()
    );
    let hive = root();
    let (approval, _) = hive.create_subkey(format!(r"{APPROVED}\Run")).unwrap();
    approval.set_value(NAME, &7u32).unwrap();
    assert!(apply(&hive, INSTALLED, State::Off, true).is_err());
    assert!(value(&hive, RUN).unwrap().is_none());
    assert_eq!(approval.get_value::<u32, _>(NAME).unwrap(), 7);
}
