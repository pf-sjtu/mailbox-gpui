//! 为 Win32 通知注册用户级开始菜单快捷方式，不运行 Shell 命令。
use std::{
    ffi::OsString,
    io,
    mem::ManuallyDrop,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
};

use windows::{
    Win32::{
        Storage::EnhancedStorage::{PKEY_AppUserModel_ID, PKEY_AppUserModel_ToastActivatorCLSID},
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
                CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile,
                STGM_READWRITE,
                StructuredStorage::{
                    InitPropVariantFromCLSID, PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0,
                    PROPVARIANT_0_0_0, PropVariantToStringAlloc,
                },
            },
            Variant::VT_LPWSTR,
        },
        UI::Shell::{
            FOLDERID_Programs, IShellLinkW, KF_FLAG_DONT_VERIFY, PropertiesSystem::IPropertyStore,
            SHGetKnownFolderPath, SHStrDupW, ShellLink,
        },
    },
    core::{GUID, HSTRING, Interface},
};

// 协议型 Win32 Toast 在通知中心使用这个稳定的快捷方式属性。此 GUID 没有 COM 类注册。
const PROTOCOL_TOAST_CLSID: GUID = GUID::from_u128(0xf6e0e697_7278_449f_a2bf_41ff10aa2b4a);

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: COM 在本线程初始化成功，接口对象已经释放。
        unsafe { CoUninitialize() };
    }
}

fn in_apartment<T>(action: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    // SAFETY: 由调用线程持有这次 COM 初始化。
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok() }
        .map_err(io::Error::other)?;
    let _apartment = Apartment;
    action()
}

fn start_menu_programs() -> io::Result<PathBuf> {
    // SAFETY: Known Folder API 返回的字符串在构造独立 PathBuf 后释放。
    unsafe {
        let value = SHGetKnownFolderPath(
            std::ptr::from_ref(&FOLDERID_Programs),
            KF_FLAG_DONT_VERIFY,
            None,
        )
        .map_err(io::Error::other)?;
        let path = PathBuf::from(OsString::from_wide(value.as_wide()));
        CoTaskMemFree(Some(value.0.cast()));
        Ok(path)
    }
}

fn shortcut_identity(store: &IPropertyStore) -> windows::core::Result<String> {
    // SAFETY: PROPVARIANT 自行析构，转换出的独立字符串由调用方释放。
    unsafe {
        let value = store.GetValue(std::ptr::from_ref(&PKEY_AppUserModel_ID))?;
        let identity = PropVariantToStringAlloc(&raw const value)?;
        let result = identity.to_string().map_err(windows::core::Error::from);
        CoTaskMemFree(Some(identity.0.cast()));
        result
    }
}

fn write_shortcut(path: &Path, executable: &Path, app_id: &str) -> io::Result<()> {
    let existing = match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && !meta.is_symlink() => true,
        Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(error) => return Err(error),
    };
    // SAFETY: 接口使用同一 STA，输入字符串和 PROPVARIANT 在同步调用结束前都存活。
    unsafe {
        let link: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(io::Error::other)?;
        let persist: IPersistFile = link.cast().map_err(io::Error::other)?;
        let store: IPropertyStore = link.cast().map_err(io::Error::other)?;
        let destination = HSTRING::from(path.as_os_str());
        if existing {
            persist
                .Load(&destination, STGM_READWRITE)
                .map_err(io::Error::other)?;
            if !shortcut_identity(&store).is_ok_and(|identity| identity == app_id) {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
        }
        link.SetPath(&HSTRING::from(executable.as_os_str()))
            .map_err(io::Error::other)?;
        link.SetDescription(&HSTRING::from("Mailbox"))
            .map_err(io::Error::other)?;
        // PROPVARIANT 的析构会释放 VT_LPWSTR，必须使用 COM 分配的字符串副本。
        let identity = SHStrDupW(&HSTRING::from(app_id)).map_err(io::Error::other)?;
        let value = PROPVARIANT {
            Anonymous: PROPVARIANT_0 {
                Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                    vt: VT_LPWSTR,
                    Anonymous: PROPVARIANT_0_0_0 { pwszVal: identity },
                    ..PROPVARIANT_0_0::default()
                }),
            },
        };
        store
            .SetValue(std::ptr::from_ref(&PKEY_AppUserModel_ID), &raw const value)
            .map_err(io::Error::other)?;
        let activator = InitPropVariantFromCLSID(std::ptr::from_ref(&PROTOCOL_TOAST_CLSID))
            .map_err(io::Error::other)?;
        store
            .SetValue(
                std::ptr::from_ref(&PKEY_AppUserModel_ToastActivatorCLSID),
                &raw const activator,
            )
            .map_err(io::Error::other)?;
        store.Commit().map_err(io::Error::other)?;
        persist.Save(&destination, true).map_err(io::Error::other)
    }
}

/// 在当前用户的开始菜单登记稳定的通知身份和当前程序路径。
///
/// # Errors
/// 返回 COM、路径访问或快捷方式归属冲突。
pub fn register_toast_shortcut(executable: &Path, app_id: &str) -> io::Result<()> {
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                in_apartment(|| {
                    let programs = start_menu_programs()?;
                    std::fs::create_dir_all(&programs)?;
                    write_shortcut(
                        &programs.join("Mailbox Notifications.lnk"),
                        executable,
                        app_id,
                    )
                })
            })
            .join()
            .map_err(|_| io::Error::other("通知登记工作线程提前退出"))?
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::{
        System::{
            Com::{STGM, STGM_READ, StructuredStorage::PropVariantToGUID},
            Variant::VT_CLSID,
        },
        UI::Shell::SLGP_RAWPATH,
    };

    fn load_test_shortcut(path: &Path, mode: STGM) -> windows::core::Result<IShellLinkW> {
        // SAFETY: each test holds an initialized apartment for the returned link.
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            let persist: IPersistFile = link.cast()?;
            persist.Load(&HSTRING::from(path.as_os_str()), mode)?;
            Ok(link)
        }
    }

    fn remove_test_activator(path: &Path) -> windows::core::Result<()> {
        let link = load_test_shortcut(path, STGM_READWRITE)?;
        let persist: IPersistFile = link.cast()?;
        let store: IPropertyStore = link.cast()?;
        let empty = PROPVARIANT::default();
        // SAFETY: the store belongs to the test apartment. VT_EMPTY removes the property.
        unsafe {
            store.SetValue(
                std::ptr::from_ref(&PKEY_AppUserModel_ToastActivatorCLSID),
                &raw const empty,
            )?;
            store.Commit()?;
            persist.Save(&HSTRING::from(path.as_os_str()), true)
        }
    }

    fn read_test_activator(path: &Path) -> windows::core::Result<Option<GUID>> {
        let link = load_test_shortcut(path, STGM_READ)?;
        let store: IPropertyStore = link.cast()?;
        // SAFETY: GetValue returns an owned property on the test apartment.
        unsafe {
            let value =
                store.GetValue(std::ptr::from_ref(&PKEY_AppUserModel_ToastActivatorCLSID))?;
            if value.is_empty() {
                return Ok(None);
            }
            assert_eq!(value.vt(), VT_CLSID, "快捷方式需保存 CLSID 属性类型");
            PropVariantToGUID(&raw const value).map(Some)
        }
    }

    #[test]
    fn toast_shortcut_persists_new_notification_identity() {
        let dir = tempfile::tempdir().expect("隔离目录");
        let link_path = dir.path().join("notifications.lnk");
        let executable = dir.path().join("fixture.exe");
        std::fs::write(&executable, []).expect("隔离可执行文件占位");
        in_apartment(|| {
            let app_id = "dev.mailbox.test";
            write_shortcut(&link_path, &executable, app_id)?;
            let link = load_test_shortcut(&link_path, STGM_READ).map_err(io::Error::other)?;
            let store: IPropertyStore = link.cast().map_err(io::Error::other)?;
            assert_eq!(shortcut_identity(&store).map_err(io::Error::other)?, app_id);
            assert_eq!(
                read_test_activator(&link_path).map_err(io::Error::other)?,
                Some(PROTOCOL_TOAST_CLSID)
            );
            Ok(())
        })
        .expect("原生快捷方式属性往返");
    }

    #[test]
    fn toast_shortcut_upgrades_legacy_protocol_identity_and_refreshes_owned_target_after_move() {
        let dir = tempfile::tempdir().expect("隔离目录");
        let link_path = dir.path().join("Mailbox Notifications.lnk");
        let old_exe = dir.path().join("old version.exe");
        let moved_exe = dir.path().join("moved version.exe");
        for path in [&old_exe, &moved_exe] {
            std::fs::write(path, []).expect("隔离可执行文件占位");
        }
        in_apartment(|| {
            let app_id = "dev.mailbox.test";
            write_shortcut(&link_path, &old_exe, app_id)?;
            remove_test_activator(&link_path).map_err(io::Error::other)?;
            assert_eq!(
                read_test_activator(&link_path).map_err(io::Error::other)?,
                None
            );
            let legacy = std::fs::read(&link_path)?;
            assert_eq!(
                write_shortcut(&link_path, &moved_exe, "dev.mailbox.other")
                    .expect_err("不能覆盖其他应用快捷方式")
                    .kind(),
                io::ErrorKind::AlreadyExists,
            );
            assert_eq!(std::fs::read(&link_path)?, legacy);
            write_shortcut(&link_path, &old_exe, app_id)?;
            let activator = read_test_activator(&link_path).map_err(io::Error::other)?;
            assert!(
                activator.is_some_and(|guid| guid != GUID::zeroed()),
                "旧快捷方式需要补齐协议激活身份"
            );
            write_shortcut(&link_path, &moved_exe, app_id)?;
            assert_eq!(
                read_test_activator(&link_path).map_err(io::Error::other)?,
                activator
            );
            // SAFETY: 测试 COM 对象留在同一 apartment，目标缓冲区有效。
            unsafe {
                let link = load_test_shortcut(&link_path, STGM_READ).map_err(io::Error::other)?;
                let mut buffer = vec![0u16; 32768];
                link.GetPath(
                    &mut buffer,
                    std::ptr::null_mut(),
                    u32::try_from(SLGP_RAWPATH.0).expect("路径格式"),
                )
                .map_err(io::Error::other)?;
                let size = buffer
                    .iter()
                    .position(|value| *value == 0)
                    .expect("路径结束符");
                // 临时目录可能以 8.3 短名（如 RUNNER~1）返回，规范化后再比较。
                assert_eq!(
                    std::fs::canonicalize(PathBuf::from(OsString::from_wide(&buffer[..size])))?,
                    std::fs::canonicalize(&moved_exe)?
                );
            }
            Ok(())
        })
        .expect("真实 Windows 快捷方式注册");
    }
}
