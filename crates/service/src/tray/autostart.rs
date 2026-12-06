//! Windows 启动清单。只有当前用户 Run 中的正式登记项可由 Mailbox 修改。

use super::{AutostartEntryDto, AutostartStatusDto, autostart_failure};
use mailbox_core::AppError;
use std::{io, path::Path, sync::Mutex};
use winreg::{
    RegKey, RegValue,
    enums::{
        HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_SET_VALUE, KEY_WOW64_32KEY,
        KEY_WOW64_64KEY, REG_BINARY, REG_EXPAND_SZ,
    },
    types::FromRegValue,
};

const NAME: &str = "Mailbox";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_ONCE: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
const APPROVAL: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const APPROVAL_32: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32";
const APPROVAL_STARTUP: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder";
const MANAGED_FLAGS: &str = "--tray-only --mailbox-autostart";
static SET_LOCK: Mutex<()> = Mutex::new(());

struct Registration {
    entry: AutostartEntryDto,
    canonical_slot: bool,
    command_current: bool,
}

impl Registration {
    fn enabled(&self) -> bool {
        self.entry.owned && self.command_current && self.entry.allowed == Some(true)
    }

    fn inventory(registrations: Vec<Self>) -> AutostartStatusDto {
        let mut enabled = false;
        let mut repair = false;
        let mut can_enable = true;
        for record in &registrations {
            if record.entry.owned {
                enabled |= record.enabled();
                repair |= !record.command_current;
            } else if record.canonical_slot || record.entry.allowed != Some(false) {
                can_enable = false;
            }
        }
        AutostartStatusDto {
            enabled,
            can_enable,
            repair_available: repair && can_enable,
            task_scan_incomplete: false,
            entries: registrations.into_iter().map(|item| item.entry).collect(),
        }
    }
}

fn parse_command(command: &str) -> Option<(&str, &str)> {
    let command = command.trim();
    let (path, args) = if let Some(quoted) = command.strip_prefix('"') {
        quoted
            .split_once('"')
            .filter(|(_, args)| args.is_empty() || args.starts_with(char::is_whitespace))?
    } else {
        // 历史 Tauri 写法有的未引用路径。整段先解析目标，当前命令另检查引用。
        let end = command
            .to_ascii_lowercase()
            .match_indices(".exe")
            .find_map(|(i, _)| {
                let end = i + 4;
                let rest = &command[end..];
                (rest.is_empty() || rest.starts_with(char::is_whitespace)).then_some(end)
            })?;
        command.split_at(end)
    };
    Path::new(path).is_absolute().then_some((path, args.trim()))
}

fn known_app_path(path: &str) -> bool {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            name.eq_ignore_ascii_case("mailbox-app.exe") || name.eq_ignore_ascii_case("mailbox.exe")
        })
}

fn same_path(path: &str, exe: &str) -> bool {
    fn normalized(path: &str) -> String {
        let path = path.replace('/', "\\");
        if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{unc}")
        } else {
            path.strip_prefix(r"\\?\").unwrap_or(&path).to_owned()
        }
    }
    normalized(path).eq_ignore_ascii_case(&normalized(exe))
}

fn classify_registry(
    name: String,
    source: &'static str,
    user_run: bool,
    command: Option<&str>,
    exe: &str,
    allowed: Option<bool>,
) -> Option<Registration> {
    let canonical_slot = user_run && name.eq_ignore_ascii_case(NAME);
    let parsed = command.and_then(parse_command);
    let current = parsed.is_some_and(|(path, _)| same_path(path, exe));
    let known = parsed.is_some_and(|(path, _)| known_app_path(path));
    let owned = canonical_slot
        && parsed.is_some_and(|(_, args)| {
            args == MANAGED_FLAGS || ((known || current) && matches!(args, "" | "--tray-only"))
        });
    if !canonical_slot && !current && !known {
        return None;
    }
    let command_current = owned
        && current
        && parsed.is_some_and(|(path, args)| {
            matches!(args, "--tray-only" | MANAGED_FLAGS)
                && (!path.contains(char::is_whitespace)
                    || command.is_some_and(|raw| raw.trim_start().starts_with('"')))
        });
    Some(Registration {
        entry: AutostartEntryDto {
            name,
            source,
            path: parsed.map(|(path, _)| path.to_owned()),
            current,
            owned,
            allowed,
        },
        canonical_slot,
        command_current,
    })
}

fn optional<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn approval_value(value: Option<RegValue>) -> Option<bool> {
    match value {
        None => Some(true),
        Some(value) if value.vtype == REG_BINARY && value.bytes.len() == 12 => {
            match value.bytes[0] {
                2 | 6 => Some(true),
                3 | 7 => Some(false),
                _ => None,
            }
        }
        Some(_) => None,
    }
}

fn approval(key: Option<&RegKey>, name: &str) -> io::Result<Option<bool>> {
    let value = key
        .map(|key| optional(key.get_raw_value(name)))
        .transpose()?
        .flatten();
    Ok(approval_value(value))
}

fn expanded_command(value: &RegValue) -> Option<String> {
    let command = String::from_reg_value(value).ok()?;
    if value.vtype != REG_EXPAND_SZ {
        return Some(command);
    }
    let mut expanded = String::new();
    let mut rest = command.as_str();
    while let Some((prefix, suffix)) = rest.split_once('%') {
        let Some((name, following)) = suffix.split_once('%') else {
            break;
        };
        expanded.push_str(prefix);
        if let Ok(value) = std::env::var(name) {
            expanded.push_str(&value);
        } else {
            expanded.push('%');
            expanded.push_str(name);
            expanded.push('%');
        }
        rest = following;
    }
    expanded.push_str(rest);
    Some(expanded)
}

fn scan_registry(user: &RegKey, machine: &RegKey, exe: &str) -> io::Result<Vec<Registration>> {
    let mut registrations = Vec::new();
    for (hive, path, view, label, approval_key) in [
        (user, RUN, 0, "HKCU Run", Some(APPROVAL)),
        (user, RUN_ONCE, 0, "HKCU RunOnce", None),
        (machine, RUN, KEY_WOW64_64KEY, "HKLM Run", Some(APPROVAL)),
        (machine, RUN_ONCE, KEY_WOW64_64KEY, "HKLM RunOnce", None),
        (
            machine,
            RUN,
            KEY_WOW64_32KEY,
            "HKLM Run (32-bit)",
            Some(APPROVAL_32),
        ),
        (
            machine,
            RUN_ONCE,
            KEY_WOW64_32KEY,
            "HKLM RunOnce (32-bit)",
            None,
        ),
    ] {
        let Some(key) = optional(hive.open_subkey_with_flags(path, KEY_QUERY_VALUE | view))? else {
            continue;
        };
        let approved = approval_key
            .map(|path| optional(hive.open_subkey_with_flags(path, KEY_QUERY_VALUE)))
            .transpose()?
            .flatten();
        let user_run = label == "HKCU Run";
        for item in key.enum_values() {
            let (name, raw) = item?;
            let command = expanded_command(&raw);
            if let Some(mut record) =
                classify_registry(name, label, user_run, command.as_deref(), exe, None)
            {
                record.entry.allowed = approval(approved.as_ref(), &record.entry.name)?;
                registrations.push(record);
            }
        }
    }
    Ok(registrations)
}

fn classify_shortcut(
    shortcut: mailbox_windows_events::StartupFolderEntry,
    exe: &str,
) -> Option<Registration> {
    let path = shortcut.target.as_deref().and_then(Path::to_str);
    let current = path.is_some_and(|path| same_path(path, exe));
    let known_name = Path::new(&shortcut.name)
        .file_stem()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            name.eq_ignore_ascii_case(NAME) || name.eq_ignore_ascii_case("mailbox-app")
        });
    let identifies_mailbox =
        current || path.is_some_and(known_app_path) || (known_name && path.is_none());
    if !identifies_mailbox {
        return None;
    }
    Some(Registration {
        entry: AutostartEntryDto {
            name: shortcut.name,
            source: if shortcut.common {
                "Common Startup"
            } else {
                "Startup"
            },
            path: path.map(str::to_owned),
            current,
            owned: false,
            allowed: None,
        },
        canonical_slot: false,
        command_current: false,
    })
}

fn classify_scheduled_task(
    name: String,
    target: &Path,
    enabled: bool,
    exe: &str,
) -> Option<Registration> {
    let path = target.to_str()?;
    let current = same_path(path, exe);
    if !current && !known_app_path(path) {
        return None;
    }
    Some(Registration {
        entry: AutostartEntryDto {
            name,
            source: "Task Scheduler",
            path: Some(path.to_owned()),
            current,
            owned: false,
            allowed: Some(enabled),
        },
        canonical_slot: false,
        command_current: false,
    })
}

fn inventory_with_tasks(
    mut registrations: Vec<Registration>,
    tasks: io::Result<mailbox_windows_events::StartupTaskInventory>,
    exe: &str,
) -> AutostartStatusDto {
    let incomplete = match tasks {
        Ok(tasks) => {
            registrations.extend(tasks.entries.into_iter().filter_map(|entry| {
                classify_scheduled_task(entry.name, &entry.target, entry.enabled, exe)
            }));
            tasks.incomplete
        }
        Err(_) => true,
    };
    let mut status = Registration::inventory(registrations);
    status.task_scan_incomplete = incomplete;
    status
}

fn scan(user: &RegKey, exe: &str) -> io::Result<AutostartStatusDto> {
    let machine = RegKey::predef(HKEY_LOCAL_MACHINE);
    let mut registrations = scan_registry(user, &machine, exe)?;
    let shortcuts = mailbox_windows_events::startup_folder_executables()?;
    let user_approval = optional(user.open_subkey_with_flags(APPROVAL_STARTUP, KEY_QUERY_VALUE))?;
    let machine_approval =
        optional(machine.open_subkey_with_flags(APPROVAL_STARTUP, KEY_QUERY_VALUE))?;
    for shortcut in shortcuts {
        let approved = if shortcut.common {
            &machine_approval
        } else {
            &user_approval
        };
        if let Some(mut record) = classify_shortcut(shortcut, exe) {
            record.entry.allowed = approval(approved.as_ref(), &record.entry.name)?;
            registrations.push(record);
        }
    }
    Ok(inventory_with_tasks(
        registrations,
        mailbox_windows_events::startup_task_executables(),
        exe,
    ))
}

fn exe_path() -> Result<String, AppError> {
    std::env::current_exe()
        .map_err(autostart_failure)?
        .into_os_string()
        .into_string()
        .map_err(|_| AppError::validation("AUTOSTART_PATH", "无法存储当前程序的启动路径。"))
}

pub(super) fn status() -> Result<AutostartStatusDto, AppError> {
    let _guard = SET_LOCK.lock().map_err(autostart_failure)?;
    let user = RegKey::predef(HKEY_CURRENT_USER);
    scan(&user, &exe_path()?).map_err(autostart_failure)
}

fn write_managed(user: &RegKey, exe: &str, enabled: bool) -> Result<(), AppError> {
    let command = format!("\"{exe}\" {MANAGED_FLAGS}");
    if enabled && command.encode_utf16().count() > 260 {
        return Err(AppError::validation(
            "AUTOSTART_PATH_TOO_LONG",
            "启动路径过长，Windows 无法登记。",
        ));
    }
    let run = optional(user.open_subkey_with_flags(RUN, KEY_QUERY_VALUE | KEY_SET_VALUE))
        .map_err(autostart_failure)?;
    let existing = run
        .as_ref()
        .map(|run| optional(run.get_raw_value(NAME)))
        .transpose()
        .map_err(autostart_failure)?
        .flatten();
    // 写前重新校验真实值，避免设置查询后改用同名的其他命令。
    if let Some(raw) = existing.as_ref()
        && !classify_registry(
            NAME.into(),
            "HKCU Run",
            true,
            expanded_command(raw).as_deref(),
            exe,
            None,
        )
        .is_some_and(|item| item.entry.owned)
    {
        return Err(AppError::validation(
            "AUTOSTART_ENTRY_OCCUPIED",
            "Windows 中的 Mailbox 登记项已由其他启动命令占用。",
        ));
    }
    if !enabled {
        if let Some(run) = run.filter(|_| existing.is_some()) {
            optional(run.delete_value(NAME)).map_err(autostart_failure)?;
        }
        return Ok(());
    }

    // 系统批准项确需更新时，先确认有写权限，再创建或改写 Run。
    let approval_write = match optional(user.open_subkey_with_flags(APPROVAL, KEY_QUERY_VALUE))
        .map_err(autostart_failure)?
    {
        Some(key) if approval(Some(&key), NAME).map_err(autostart_failure)? != Some(true) => Some(
            user.open_subkey_with_flags(APPROVAL, KEY_SET_VALUE)
                .map_err(autostart_failure)?,
        ),
        _ => None,
    };
    let run = match run {
        Some(run) => run,
        None => user.create_subkey(RUN).map_err(autostart_failure)?.0,
    };
    if existing
        .as_ref()
        .and_then(|value| String::from_reg_value(value).ok())
        .as_ref()
        != Some(&command)
    {
        run.set_value(NAME, &command).map_err(autostart_failure)?;
    }
    if let Some(key) = approval_write {
        let mut bytes = vec![0; 12];
        bytes[0] = 2;
        key.set_raw_value(
            NAME,
            &RegValue {
                bytes,
                vtype: REG_BINARY,
            },
        )
        .map_err(autostart_failure)?;
    }
    Ok(())
}

fn managed_enabled(user: &RegKey, exe: &str) -> io::Result<bool> {
    let Some(run) = optional(user.open_subkey_with_flags(RUN, KEY_QUERY_VALUE))? else {
        return Ok(false);
    };
    let Some(value) = optional(run.get_raw_value(NAME))? else {
        return Ok(false);
    };
    let approved = optional(user.open_subkey_with_flags(APPROVAL, KEY_QUERY_VALUE))?;
    Ok(classify_registry(
        NAME.into(),
        "HKCU Run",
        true,
        expanded_command(&value).as_deref(),
        exe,
        approval(approved.as_ref(), NAME)?,
    )
    .is_some_and(|record| record.enabled()))
}

fn enable_managed(user: &RegKey, exe: &str, status: &AutostartStatusDto) -> Result<bool, AppError> {
    if !status.can_enable {
        return Err(AppError::validation(
            "AUTOSTART_EXTERNAL_ENTRY",
            "Windows 中已有其他开机启动项，请先在系统中处理。",
        ));
    }
    write_managed(user, exe, true)?;
    managed_enabled(user, exe).map_err(autostart_failure)
}

pub(super) fn set(enabled: bool) -> Result<bool, AppError> {
    let _guard = SET_LOCK.lock().map_err(autostart_failure)?;
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let exe = exe_path()?;
    if !enabled {
        write_managed(&user, &exe, false)?;
        return Ok(false);
    }
    let status = scan(&user, &exe).map_err(autostart_failure)?;
    enable_managed(&user, &exe, &status)
}

#[cfg(test)]
mod tests;
