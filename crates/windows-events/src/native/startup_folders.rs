//! 仅读取启动文件夹中的可执行文件与快捷方式目标。
use std::{
    ffi::OsString,
    fs, io,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile,
            STGM_READ,
        },
        UI::Shell::{
            FOLDERID_CommonStartup, FOLDERID_Startup, IShellLinkW, KF_FLAG_DONT_VERIFY,
            SHGetKnownFolderPath, SLGP_RAWPATH, ShellLink,
        },
    },
    core::{GUID, HSTRING, Interface},
};

/// 登录启动文件夹中的文件。快捷方式只保存可读取的未解析目标。
pub struct StartupFolderEntry {
    /// 是否属于所有用户的登录启动文件夹。
    pub common: bool,
    /// 启动目录中的完整文件名，用于匹配 Windows 启用状态。
    pub name: String,
    /// 可执行文件自身或快捷方式目标。
    pub target: Option<PathBuf>,
}

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: 此线程成功初始化 COM，当前已经释放所有接口对象。
        unsafe { CoUninitialize() };
    }
}

fn known_folder(id: &GUID) -> io::Result<PathBuf> {
    // SAFETY: id is a known folder GUID. The returned pointer is valid and owned by this call.
    unsafe {
        let folder =
            SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None).map_err(io::Error::other)?;
        let path = PathBuf::from(OsString::from_wide(folder.as_wide()));
        CoTaskMemFree(Some(folder.0.cast()));
        Ok(path)
    }
}

fn shortcut_target(path: &Path) -> Option<PathBuf> {
    // SAFETY: all COM interfaces stay on the calling apartment. GetPath writes to a live buffer.
    // 只读取落盘目标，不调用 Resolve，不启动目标文件。
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let persist: IPersistFile = link.cast().ok()?;
        persist
            .Load(&HSTRING::from(path.as_os_str()), STGM_READ)
            .ok()?;
        let mut path_buf = vec![0u16; 32768];
        link.GetPath(
            &mut path_buf,
            std::ptr::null_mut(),
            u32::try_from(SLGP_RAWPATH.0).ok()?,
        )
        .ok()?;
        let len = path_buf.iter().position(|character| *character == 0)?;
        (len != 0).then(|| PathBuf::from(OsString::from_wide(&path_buf[..len])))
    }
}

/// 读取当前用户和公共启动文件夹中的 `.exe` 和 `.lnk`，不执行目标。
///
/// # Errors
/// 系统目录、COM 初始化或目录读取失败时返回错误。缺失的启动目录按空处理。
pub fn startup_folder_executables() -> io::Result<Vec<StartupFolderEntry>> {
    // SAFETY: 该函数拥有本线程的这一次 COM 初始化，退出前在本线程释放。
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok() }
        .map_err(io::Error::other)?;
    let _apartment = Apartment;
    let mut entries = Vec::new();
    for (id, common) in [(&FOLDERID_Startup, false), (&FOLDERID_CommonStartup, true)] {
        let folder = known_folder(id)?;
        let directory = match fs::read_dir(folder) {
            Ok(directory) => directory,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        for entry in directory {
            let entry = entry?;
            let path = entry.path();
            let Some(extension) = path.extension().and_then(|extension| extension.to_str()) else {
                continue;
            };
            let Some(name) = entry.file_name().into_string().ok() else {
                continue;
            };
            let target = if extension.eq_ignore_ascii_case("lnk") {
                shortcut_target(&path)
            } else if extension.eq_ignore_ascii_case("exe") {
                Some(path)
            } else {
                continue;
            };
            entries.push(StartupFolderEntry {
                common,
                name,
                target,
            });
        }
    }
    Ok(entries)
}
