//! 只读盘点 Windows 的开机或登录计划任务。
use std::{
    ffi::{OsStr, OsString},
    io,
    os::windows::ffi::OsStringExt,
    path::{Component, Path, PathBuf, Prefix},
};
use windows::{
    Win32::{
        Foundation::{RPC_E_CHANGED_MODE, VARIANT_BOOL},
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize,
            },
            Environment::ExpandEnvironmentStringsW,
            TaskScheduler::{
                IExecAction, IRegisteredTask, ITaskFolder, ITaskService, TASK_ACTION_EXEC,
                TASK_ACTION_TYPE, TASK_ENUM_HIDDEN, TASK_TRIGGER_BOOT, TASK_TRIGGER_LOGON,
                TASK_TRIGGER_TYPE2, TaskScheduler,
            },
            Variant::VARIANT,
        },
    },
    core::{BSTR, HSTRING, Interface, Result},
};

/// 可读的计划任务执行目标，以及系统盘点是否遇到局部错误。
#[derive(Debug, Default, PartialEq, Eq)]
pub struct StartupTaskInventory {
    /// 一项对应一条可以直接识别的执行动作。
    pub entries: Vec<StartupTaskEntry>,
    /// 至少一项文件夹、定义或动作未能完整读取。
    pub incomplete: bool,
}

/// 开机或登录计划任务中的直接执行动作。
#[derive(Debug, PartialEq, Eq)]
pub struct StartupTaskEntry {
    /// 含文件夹的完整任务路径。
    pub name: String,
    /// 由动作的路径字段取得的绝对可执行文件路径。
    pub target: PathBuf,
    /// 任务本身已启用，而且至少一个开机或登录触发器已启用。
    pub enabled: bool,
}

struct Apartment;

impl Apartment {
    fn initialize() -> io::Result<Option<Self>> {
        // SAFETY: the current thread owns this COM initialization. An existing
        // incompatible apartment remains usable and is not owned by this call.
        let result = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if result == RPC_E_CHANGED_MODE {
            return Ok(None);
        }
        result.ok().map_err(io::Error::other)?;
        Ok(Some(Self))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: this guard owns a successful initialization on the current thread.
        unsafe { CoUninitialize() };
    }
}

impl StartupTaskInventory {
    fn read<T>(&mut self, result: Result<T>) -> Option<T> {
        self.incomplete |= result.is_err();
        result.ok()
    }

    fn startup_enabled(
        &mut self,
        task_enabled: bool,
        triggers: impl IntoIterator<Item = Result<Option<bool>>>,
    ) -> Option<bool> {
        let mut known = None;
        let mut unread = false;
        for trigger in triggers {
            match trigger {
                Ok(Some(enabled)) => known = Some(known.unwrap_or(false) || enabled),
                Ok(None) => {}
                Err(_) => unread = true,
            }
        }
        self.incomplete |= unread;
        let trigger_enabled = known?;
        // 有未读触发器时，不能把仍可能启用的任务报成停用。
        (!task_enabled || trigger_enabled || !unread).then_some(task_enabled && trigger_enabled)
    }

    fn add_actions(
        &mut self,
        name: &str,
        enabled: bool,
        actions: impl IntoIterator<Item = Result<Option<PathBuf>>>,
    ) {
        for action in actions {
            if let Some(target) = self.read(action).flatten() {
                self.entries.push(StartupTaskEntry {
                    name: name.to_owned(),
                    target,
                    enabled,
                });
            }
        }
    }
}

/// 通过本机 Task Scheduler COM 接口递归读取任务，包括可读的隐藏任务。
///
/// 只读取开机或登录触发器和直接执行动作。环境变量使用当前进程的环境展开。
///
/// # Errors
/// 无法初始化 COM、连接服务或取得根任务文件夹时返回错误。局部读取失败用
/// [`StartupTaskInventory::incomplete`] 表示，并保留已确认的执行目标。
pub fn startup_task_executables() -> io::Result<StartupTaskInventory> {
    let _apartment = Apartment::initialize()?;
    // SAFETY: COM is initialized, all interfaces stay on this thread, and
    // empty VARIANTs connect to the local service using the current token.
    let root = unsafe {
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)
            .map_err(io::Error::other)?;
        let empty = VARIANT::default();
        service
            .Connect(&empty, &empty, &empty, &empty)
            .map_err(io::Error::other)?;
        service
            .GetFolder(&BSTR::from(r"\"))
            .map_err(io::Error::other)?
    };
    let mut inventory = StartupTaskInventory::default();
    let mut pending = vec![root];
    while let Some(folder) = pending.pop() {
        scan_folder(&folder, &mut pending, &mut inventory);
    }
    Ok(inventory)
}

fn scan_folder(
    folder: &ITaskFolder,
    pending: &mut Vec<ITaskFolder>,
    inventory: &mut StartupTaskInventory,
) {
    // SAFETY: each call reads a live COM interface owned by the current apartment.
    // The respective task and child folder collections are independent.
    unsafe {
        if let Some(folders) = inventory.read(folder.GetFolders(0))
            && let Some(count) = inventory.read(folders.Count())
        {
            for index in 1..=count {
                if let Some(child) = inventory.read(folders.get_Item(&VARIANT::from(index))) {
                    pending.push(child);
                }
            }
        }
        if let Some(tasks) = inventory.read(folder.GetTasks(TASK_ENUM_HIDDEN.0))
            && let Some(count) = inventory.read(tasks.Count())
        {
            for index in 1..=count {
                if let Some(task) = inventory.read(tasks.get_Item(&VARIANT::from(index))) {
                    let result = scan_task(&task, inventory);
                    inventory.read(result);
                }
            }
        }
    }
}

fn scan_task(task: &IRegisteredTask, inventory: &mut StartupTaskInventory) -> Result<()> {
    // SAFETY: interface pointers are owned on this apartment and out parameters
    // are initialized, writable locals. The calls only read registered definitions.
    unsafe {
        let definition = task.Definition()?;
        let triggers = definition.Triggers()?;
        let mut count = 0;
        triggers.Count(&raw mut count)?;
        let statuses = (1..=count).map(|index| {
            let trigger = triggers.get_Item(index)?;
            let mut kind = TASK_TRIGGER_TYPE2::default();
            trigger.Type(&raw mut kind)?;
            if !matches!(kind, TASK_TRIGGER_BOOT | TASK_TRIGGER_LOGON) {
                return Ok(None);
            }
            let mut enabled = VARIANT_BOOL::default();
            trigger.Enabled(&raw mut enabled)?;
            Ok(Some(enabled.as_bool()))
        });
        let Some(enabled) = inventory.startup_enabled(task.Enabled()?.as_bool(), statuses) else {
            return Ok(());
        };

        let name = task.Path()?.to_string();
        let actions = definition.Actions()?;
        actions.Count(&raw mut count)?;
        inventory.add_actions(
            &name,
            enabled,
            (1..=count).map(|index| {
                let action = actions.get_Item(index)?;
                let mut kind = TASK_ACTION_TYPE::default();
                action.Type(&raw mut kind)?;
                if kind != TASK_ACTION_EXEC {
                    return Ok(None);
                }
                let exec: IExecAction = action.cast()?;
                let mut path = BSTR::default();
                exec.Path(&raw mut path)?;
                Ok(direct_executable_target(&path))
            }),
        );
    }
    Ok(())
}

fn direct_executable_target(raw: &BSTR) -> Option<PathBuf> {
    let raw = String::try_from(raw).ok()?;
    let raw = raw.trim();
    let raw = raw
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .unwrap_or(raw);
    if raw.is_empty() || raw.contains(['"', '\0']) {
        return None;
    }
    let path = if raw.contains('%') {
        expand_path(raw)?
    } else {
        PathBuf::from(raw)
    };
    if !absolute_filesystem_path(&path) {
        return None;
    }
    let extension = path.extension()?.to_str()?;
    let name = path.file_stem()?.to_str()?;
    let wrappers = [
        "bash",
        "cmd",
        "command",
        "conhost",
        "cscript",
        "explorer",
        "mshta",
        "msiexec",
        "node",
        "perl",
        "powershell",
        "powershell_ise",
        "pwsh",
        "python",
        "pythonw",
        "regsvr32",
        "ruby",
        "runas",
        "rundll32",
        "schtasks",
        "sh",
        "wscript",
        "wsl",
        "wt",
    ];
    ((extension.eq_ignore_ascii_case("exe") || extension.eq_ignore_ascii_case("com"))
        && !wrappers
            .iter()
            .any(|wrapper| name.eq_ignore_ascii_case(wrapper)))
    .then_some(path)
}

fn absolute_filesystem_path(path: &Path) -> bool {
    let mut components = path.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return false;
    };
    let valid_prefix = match prefix.kind() {
        Prefix::Disk(_) | Prefix::VerbatimDisk(_) => true,
        Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
            valid_path_component(server) && valid_path_component(share)
        }
        _ => false,
    };
    path.is_absolute()
        && valid_prefix
        && components.all(|component| match component {
            Component::Normal(part) => valid_path_component(part),
            _ => true,
        })
}

fn valid_path_component(part: &OsStr) -> bool {
    let part = part.to_string_lossy();
    !part.is_empty()
        && !part.ends_with([' ', '.'])
        && !part.contains(['<', '>', '"', '|', '?', '*', ':', '%'])
        && !part.chars().any(char::is_control)
}

fn expand_path(path: &str) -> Option<PathBuf> {
    let source = HSTRING::from(path);
    // SAFETY: source is NUL-terminated. The first call asks for the required
    // buffer length including the terminator, and the second writes into a live slice.
    unsafe {
        let size = ExpandEnvironmentStringsW(&source, None);
        if !(1..=32_768).contains(&size) {
            return None;
        }
        let mut buffer = vec![0; size as usize];
        let written = ExpandEnvironmentStringsW(&source, Some(&mut buffer));
        (1..=size)
            .contains(&written)
            .then(|| PathBuf::from(OsString::from_wide(&buffer[..written as usize - 1])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::{Win32::Foundation::E_ACCESSDENIED, core::Error};

    #[test]
    #[ignore = "需要可用的本机 Windows Task Scheduler 服务"]
    fn startup_tasks_reads_local_service() {
        use std::collections::BTreeSet;
        use std::time::Instant;

        let started = Instant::now();
        let inventory = startup_task_executables().expect("读取本机计划任务");
        let mut tasks = BTreeSet::new();
        let mut enabled = BTreeSet::new();
        let mut mailbox = BTreeSet::new();
        for entry in &inventory.entries {
            assert!(entry.name.starts_with('\\'));
            assert!(entry.target.is_absolute());
            tasks.insert(&entry.name);
            if entry.enabled {
                enabled.insert(&entry.name);
            }
            if entry
                .target
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.eq_ignore_ascii_case("mailbox-app.exe")
                        || name.eq_ignore_ascii_case("mailbox.exe")
                })
            {
                mailbox.insert(&entry.name);
            }
        }
        // 只记录数量与耗时，任务名称和路径保留在内存。
        eprintln!(
            "startup_task_inventory entries={} tasks={} enabled={} mailbox={} incomplete={} elapsed_ms={}",
            inventory.entries.len(),
            tasks.len(),
            enabled.len(),
            mailbox.len(),
            inventory.incomplete,
            started.elapsed().as_millis(),
        );
    }

    #[test]
    fn startup_state_requires_both_task_and_a_relevant_trigger_to_be_enabled() {
        let mut inventory = StartupTaskInventory::default();
        assert_eq!(inventory.startup_enabled(true, [Ok(None)]), None);
        assert_eq!(
            inventory.startup_enabled(true, [Ok(Some(false))]),
            Some(false)
        );
        assert_eq!(
            inventory.startup_enabled(false, [Ok(Some(true))]),
            Some(false)
        );
        assert_eq!(
            inventory.startup_enabled(true, [Ok(Some(false)), Ok(None), Ok(Some(true))]),
            Some(true)
        );
        assert!(!inventory.incomplete);
    }

    #[test]
    fn access_denied_preserves_known_actions_and_does_not_guess_disabled_trigger() {
        let mut inventory = StartupTaskInventory::default();
        let access_denied = || Err(Error::from_hresult(E_ACCESSDENIED));
        assert_eq!(
            inventory.startup_enabled(true, [Ok(Some(false)), access_denied()]),
            None
        );
        assert!(inventory.incomplete);
        assert_eq!(
            inventory.startup_enabled(true, [access_denied(), Ok(Some(true))]),
            Some(true)
        );
        let first = PathBuf::from(r"C:\Apps\Mailbox.exe");
        let last = PathBuf::from(r"D:\Old Apps\Mailbox-app.exe");
        let mut inventory = StartupTaskInventory::default();
        inventory.add_actions(
            r"\Test folder\Tray start",
            true,
            [
                Ok(Some(first.clone())),
                Err(Error::from_hresult(E_ACCESSDENIED)),
                Ok(None),
                Ok(Some(last.clone())),
            ],
        );
        assert!(inventory.incomplete);
        assert_eq!(inventory.entries.len(), 2);
        assert_eq!(inventory.entries[0].name, r"\Test folder\Tray start");
        assert_eq!(inventory.entries[0].target, first);
        assert_eq!(inventory.entries[1].target, last);
        assert!(inventory.entries.iter().all(|entry| entry.enabled));
    }

    #[test]
    fn expands_direct_windows_paths_without_resolving_shell_commands() {
        let target = |raw: &str| direct_executable_target(&BSTR::from(raw));
        assert_eq!(
            target(r#" "C:\Mail Apps\邮箱.EXE" "#),
            Some(PathBuf::from(r"C:\Mail Apps\邮箱.EXE"))
        );
        let system_root = std::env::var_os("SystemRoot").expect("Windows 系统目录");
        assert_eq!(
            target(r"%sYsTeMrOoT%\Mailbox.exe"),
            Some(PathBuf::from(system_root).join("Mailbox.exe"))
        );
        assert_eq!(
            target(r"\\server\apps\Mailbox.exe"),
            Some(PathBuf::from(r"\\server\apps\Mailbox.exe"))
        );
        for malformed in [
            "",
            "mailbox.exe",
            r"C:mailbox.exe",
            r"\folder\mailbox.exe",
            r"%MAILBOX_TASK_TEST_UNKNOWN%\mailbox.exe",
            r"C:\%MAILBOX_TASK_TEST_UNKNOWN%\mailbox.exe",
            r"\\%MAILBOX_TASK_TEST_UNKNOWN%\share\mailbox.exe",
            r"\\server\%MAILBOX_TASK_TEST_UNKNOWN%\mailbox.exe",
            r"\\server\sh:are\mailbox.exe",
            r"C:\mailbox.exe --tray-only",
            r#""C:\mailbox.exe" --tray-only"#,
            r"C:\cmd.exe /C C:\Apps\mailbox.exe",
            r"C:\Windows\System32\cMd.ExE",
            r"C:\script.ps1",
            r"\\.\pipe\mailbox.exe",
        ] {
            assert_eq!(target(malformed), None, "{malformed}");
        }
    }
}
