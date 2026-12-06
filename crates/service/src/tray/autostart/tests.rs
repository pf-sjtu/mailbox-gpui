use super::*;

const EXE: &str = r"D:\Portable Mailbox\mailbox-app.exe";
const OLD: &str = r"C:\Old Mailbox\mailbox-app.exe";

#[test]
fn scheduled_task_for_old_exe_blocks_writing_another_startup_entry() {
    let fixture = RegistryFixture::new();
    let run = fixture.key(RUN);
    let legacy = format!("\"{OLD}\" --tray-only");
    run.set_value(NAME, &legacy).unwrap();
    let task = classify_scheduled_task(
        r"\Mailbox\Historical launch".into(),
        Path::new(OLD),
        true,
        EXE,
    )
    .expect("识别旧版 Mailbox 计划任务");
    assert_eq!(task.entry.source, "Task Scheduler");
    assert_eq!(task.entry.allowed, Some(true));
    assert!(!task.entry.current && !task.entry.owned);
    let mut registrations = scan_registry(&fixture.root, &fixture.key("Machine"), EXE).unwrap();
    registrations.push(task);
    let inventory = Registration::inventory(registrations);
    assert!(!inventory.enabled && !inventory.can_enable && !inventory.repair_available);
    assert!(matches!(enable_managed(&fixture.root, EXE, &inventory),
        Err(AppError::Validation { code, .. }) if code == "AUTOSTART_EXTERNAL_ENTRY"));
    assert_eq!(run.get_value::<String, _>(NAME).unwrap(), legacy);

    write_managed(&fixture.root, EXE, false).unwrap();
    assert!(run.get_value::<String, _>(NAME).is_err());
}

#[test]
fn disabled_scheduled_task_is_visible_without_blocking_startup_update() {
    let fixture = RegistryFixture::new();
    let path = Path::new(r"D:\Portable Mailbox\Renamed copy.exe");
    let exe = path.to_str().unwrap();
    let task = classify_scheduled_task(r"\Disabled".into(), path, false, exe)
        .expect("程序改名后仍能匹配当前完整路径");
    assert!(task.entry.current && !task.entry.owned);
    assert_eq!(task.entry.allowed, Some(false));
    assert!(
        classify_scheduled_task(
            "unrelated".into(),
            Path::new(r"C:\Windows\explorer.exe"),
            true,
            exe
        )
        .is_none()
    );
    let inventory = Registration::inventory(vec![task]);
    assert!(inventory.can_enable);
    fixture.key(APPROVAL);
    assert!(enable_managed(&fixture.root, exe, &inventory).unwrap());
}

#[test]
fn partial_scheduler_scan_keeps_known_task_conflicts_and_registry_status() {
    use mailbox_windows_events::{StartupTaskEntry, StartupTaskInventory};

    let fixture = RegistryFixture::new();
    fixture.key(APPROVAL);
    write_managed(&fixture.root, EXE, true).unwrap();
    let registrations = || scan_registry(&fixture.root, &fixture.key("Machine"), EXE).unwrap();
    let inventory = inventory_with_tasks(
        registrations(),
        Ok(StartupTaskInventory {
            entries: vec![StartupTaskEntry {
                name: r"\Legacy".into(),
                target: Path::new(OLD).to_owned(),
                enabled: true,
            }],
            incomplete: true,
        }),
        EXE,
    );
    assert!(inventory.task_scan_incomplete);
    assert!(inventory.enabled);
    assert!(!inventory.can_enable);
    assert_eq!(inventory.entries.len(), 2);

    let unavailable = inventory_with_tasks(
        registrations(),
        Err(io::Error::from(io::ErrorKind::PermissionDenied)),
        EXE,
    );
    assert!(unavailable.task_scan_incomplete && unavailable.enabled && unavailable.can_enable);
    assert_eq!(unavailable.entries.len(), 1);
}

struct RegistryFixture {
    parent: RegKey,
    name: String,
    root: RegKey,
}

impl RegistryFixture {
    fn new() -> Self {
        let parent = RegKey::predef(HKEY_CURRENT_USER);
        let name = format!(r"Software\MailboxAutostartTests-{}", uuid::Uuid::new_v4());
        let (root, _) = parent.create_subkey(&name).expect("测试注册表夹具");
        Self { parent, name, root }
    }

    fn key(&self, path: &str) -> RegKey {
        self.root.create_subkey(path).expect("测试键").0
    }

    fn inventory(&self) -> AutostartStatusDto {
        let machine = self.key("Machine");
        Registration::inventory(scan_registry(&self.root, &machine, EXE).expect("测试启动清单"))
    }
}

impl Drop for RegistryFixture {
    fn drop(&mut self) {
        let _ = self.parent.delete_subkey_all(&self.name);
    }
}

struct ReadOnlyApproval<'a>(&'a RegistryFixture);

impl ReadOnlyApproval<'_> {
    fn set(&self, deny: bool) -> bool {
        use std::{
            io::Write,
            os::windows::process::CommandExt,
            process::{Command, Stdio},
        };

        let mut process = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", "-"])
            .env(
                "MAILBOX_AUTOSTART_FIXTURE",
                format!(r"{}\{APPROVAL}", self.0.name),
            )
            .env("MAILBOX_AUTOSTART_DENY_WRITE", if deny { "1" } else { "0" })
            .creation_flags(0x0800_0000)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .expect("启动测试注册表权限助手");
        process
            .stdin
            .take()
            .unwrap()
            .write_all(
                br"$ErrorActionPreference = 'Stop'
$path = $env:MAILBOX_AUTOSTART_FIXTURE
$identity = [System.Security.Principal.WindowsIdentity]::GetCurrent().User
$rule = [System.Security.AccessControl.RegistryAccessRule]::new($identity, 'SetValue', 'Deny')
$rights = [System.Security.AccessControl.RegistryRights]'ReadPermissions, ChangePermissions'
$key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($path, 'ReadWriteSubTree', $rights)
$acl = $key.GetAccessControl()
if ($env:MAILBOX_AUTOSTART_DENY_WRITE -eq '1') { $acl.AddAccessRule($rule) } else { $acl.RemoveAccessRuleSpecific($rule) }
$key.SetAccessControl($acl)
$key.Dispose()
",
            )
            .expect("发送测试注册表权限脚本");
        process.wait().unwrap().success()
    }
}

impl Drop for ReadOnlyApproval<'_> {
    fn drop(&mut self) {
        let _ = self.set(false);
    }
}

#[test]
fn approval_access_denied_keeps_old_run_entry_unchanged() {
    let fixture = RegistryFixture::new();
    let run = fixture.key(RUN);
    let legacy = format!("\"{OLD}\" --tray-only");
    run.set_value(NAME, &legacy).unwrap();
    let mut bytes = vec![0; 12];
    bytes[0] = 3;
    let approval_key = fixture.key(APPROVAL);
    approval_key
        .set_raw_value(
            NAME,
            &RegValue {
                bytes: bytes.clone(),
                vtype: REG_BINARY,
            },
        )
        .unwrap();
    let read_only = ReadOnlyApproval(&fixture);
    assert!(read_only.set(true), "设置隔离启动项权限");
    assert!(
        matches!(fixture.root.open_subkey_with_flags(APPROVAL, KEY_QUERY_VALUE | KEY_SET_VALUE),
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied)
    );
    assert!(matches!(write_managed(&fixture.root, EXE, true),
        Err(AppError::Internal { code, .. }) if code == "AUTOSTART_SYSTEM"));
    assert_eq!(run.get_value::<String, _>(NAME).unwrap(), legacy);
    let inventory = fixture.inventory();
    assert!(!inventory.enabled);
    assert_eq!(inventory.entries[0].allowed, Some(false));

    bytes[0] = 2;
    approval_key
        .set_raw_value(
            NAME,
            &RegValue {
                bytes,
                vtype: REG_BINARY,
            },
        )
        .unwrap();
    write_managed(&fixture.root, EXE, true).unwrap();
    assert!(fixture.inventory().enabled);
}

#[test]
fn opening_after_move_replaces_one_legacy_record_and_quotes_the_current_path() {
    let fixture = RegistryFixture::new();
    let run = fixture.key(RUN);
    run.set_value(NAME, &format!("{OLD} --tray-only")).unwrap();
    let unrelated = r#""C:\Other\application.exe" --argument"#;
    run.set_value("Unrelated", &unrelated).unwrap();

    let old = fixture.inventory();
    assert!(!old.enabled && old.can_enable && old.repair_available);
    assert_eq!(old.entries[0].path.as_deref(), Some(OLD));
    assert!(old.entries[0].owned);

    for _ in 0..2 {
        write_managed(&fixture.root, EXE, true).unwrap();
        let current = fixture.inventory();
        assert!(current.enabled && current.can_enable && !current.repair_available);
        assert_eq!(current.entries.len(), 1);
        assert_eq!(
            run.get_value::<String, _>(NAME).unwrap(),
            format!("\"{EXE}\" {MANAGED_FLAGS}")
        );
    }
    for _ in 0..2 {
        write_managed(&fixture.root, EXE, false).unwrap();
        assert!(fixture.inventory().entries.is_empty());
    }
    assert_eq!(run.get_value::<String, _>("Unrelated").unwrap(), unrelated);
}

#[test]
fn another_startup_source_blocks_enable_and_windows_disabled_entries_do_not() {
    let fixture = RegistryFixture::new();
    let run = fixture.key(RUN);
    run.set_value(NAME, &format!("\"{OLD}\" --tray-only"))
        .unwrap();
    run.set_value("Old custom entry", &format!("\"{EXE}\""))
        .unwrap();
    let inventory = fixture.inventory();
    assert!(!inventory.enabled && !inventory.can_enable && !inventory.repair_available);
    assert_eq!(inventory.entries.len(), 2);

    let mut bytes = vec![0; 12];
    bytes[0] = 3;
    fixture
        .key(APPROVAL)
        .set_raw_value(
            "Old custom entry",
            &RegValue {
                bytes,
                vtype: REG_BINARY,
            },
        )
        .unwrap();
    let disabled = fixture.inventory();
    assert!(disabled.can_enable && disabled.repair_available);
    let external = disabled.entries.iter().find(|entry| !entry.owned).unwrap();
    assert_eq!(external.allowed, Some(false));
}

#[test]
fn a_foreign_command_in_the_mailbox_slot_is_never_overwritten_or_deleted() {
    let fixture = RegistryFixture::new();
    let run = fixture.key(RUN);
    let unrelated = r#""C:\Other\application.exe" --argument"#;
    run.set_value(NAME, &unrelated).unwrap();
    let state = fixture.inventory();
    assert!(!state.can_enable);
    assert!(!state.entries[0].owned);
    for enabled in [false, true] {
        assert!(matches!(
            write_managed(&fixture.root, EXE, enabled),
            Err(AppError::Validation {code, ..}) if code == "AUTOSTART_ENTRY_OCCUPIED"
        ));
        assert_eq!(run.get_value::<String, _>(NAME).unwrap(), unrelated);
    }
}

#[test]
fn an_unquoted_path_with_spaces_needs_repair_even_when_it_names_this_executable() {
    let command = format!("{EXE} --tray-only");
    let reg = classify_registry(
        NAME.into(),
        "HKCU Run",
        true,
        Some(&command),
        EXE,
        Some(true),
    )
    .unwrap();
    assert!(reg.entry.current && reg.entry.owned);
    let state = Registration::inventory(vec![reg]);
    assert!(!state.enabled && state.repair_available);

    let custom_name = format!(r#""C:\Old Path\Renamed.exe" {MANAGED_FLAGS}"#);
    let tagged = classify_registry(
        NAME.into(),
        "HKCU Run",
        true,
        Some(&custom_name),
        EXE,
        Some(true),
    )
    .unwrap();
    assert!(!tagged.entry.current && tagged.entry.owned);
    assert!(Registration::inventory(vec![tagged]).repair_available);
}

#[test]
fn an_arbitrarily_named_shortcut_to_an_old_mailbox_executable_is_an_external_conflict() {
    let record = classify_shortcut(
        mailbox_windows_events::StartupFolderEntry {
            common: true,
            name: "Login app.lnk".into(),
            target: Some(OLD.into()),
        },
        EXE,
    )
    .unwrap();
    assert_eq!(record.entry.source, "Common Startup");
    assert!(!record.entry.owned && !record.entry.current);
    assert!(!Registration::inventory(vec![record]).can_enable);
}

#[test]
fn explicitly_enabling_a_windows_disabled_entry_updates_approval_in_place() {
    let fixture = RegistryFixture::new();
    write_managed(&fixture.root, EXE, true).unwrap();
    let mut bytes = vec![0; 12];
    bytes[0] = 3;
    fixture
        .key(APPROVAL)
        .set_raw_value(
            NAME,
            &RegValue {
                bytes,
                vtype: REG_BINARY,
            },
        )
        .unwrap();
    let disabled = fixture.inventory();
    assert!(!disabled.enabled && disabled.can_enable);
    assert_eq!(disabled.entries[0].allowed, Some(false));
    write_managed(&fixture.root, EXE, true).unwrap();
    let enabled = fixture.inventory();
    assert!(enabled.enabled);
    assert_eq!(enabled.entries.len(), 1);
    assert_eq!(enabled.entries[0].allowed, Some(true));
}

#[test]
#[ignore = "真实 Windows 用户会话下只读验收"]
fn reads_existing_windows_startup_inventory_without_write() {
    let snapshot = status().expect("真实启动项清单");
    let managed = snapshot.entries.iter().filter(|entry| entry.owned).count();
    assert!(managed <= 1);
    eprintln!(
        "startup entries={}, managed={}, can_enable={}",
        snapshot.entries.len(),
        managed,
        snapshot.can_enable
    );
}
