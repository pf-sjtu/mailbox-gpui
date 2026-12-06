//! 由独立 STA 线程拥有系统文件对话框及其 COM 结果。
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
use windows::{
    Win32::{
        Foundation::{ERROR_CANCELLED, HWND},
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
        },
        UI::Shell::{
            FOS_ALLOWMULTISELECT, FOS_DONTADDTORECENT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM,
            FOS_NOCHANGEDIR, FOS_PATHMUSTEXIST, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
        },
    },
    core::{HRESULT, HSTRING},
};

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: 仅在 COM 初始化成功后创建，并在同一线程的接口对象释放后析构。
        unsafe { CoUninitialize() };
    }
}

/// 阻塞显示系统选档对话框，取消返回 `None`。须在独立 STA 工作线程调用。
///
/// # Errors
///
/// COM 初始化、对话框或路径解析失败时返回 Windows 错误。
pub fn pick_files(owner: isize, title: &str) -> windows::core::Result<Option<Vec<PathBuf>>> {
    // SAFETY: 对话框及其所有 COM 对象均在本线程的 apartment 内创建和释放。
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok()?;
        let _apartment = Apartment;
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        let flags = dialog.GetOptions()?
            | FOS_ALLOWMULTISELECT
            | FOS_FORCEFILESYSTEM
            | FOS_FILEMUSTEXIST
            | FOS_PATHMUSTEXIST
            | FOS_NOCHANGEDIR
            | FOS_DONTADDTORECENT;
        dialog.SetOptions(flags)?;
        dialog.SetTitle(&HSTRING::from(title))?;
        match dialog.Show(Some(HWND(owner as *mut std::ffi::c_void))) {
            Ok(()) => {}
            Err(error) if error.code() == HRESULT::from_win32(ERROR_CANCELLED.0) => {
                return Ok(None);
            }
            Err(error) => return Err(error),
        }
        let selected = dialog.GetResults()?;
        let count = selected.GetCount()?;
        let mut paths = Vec::with_capacity(count as usize);
        for index in 0..count {
            let item = selected.GetItemAt(index)?;
            let filename = item.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = OsString::from_wide(filename.as_wide());
            CoTaskMemFree(Some(filename.0.cast()));
            paths.push(PathBuf::from(path));
        }
        Ok(Some(paths))
    }
}
