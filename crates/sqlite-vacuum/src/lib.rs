#![allow(unsafe_code)]
//! 将空闲 VACUUM 的匿名临时文件限制在同卷私有目录，保留 `SQLite` 原生 VFS 的文件操作。

use rusqlite::{Connection, OpenFlags, ffi};
use std::{
    cell::RefCell,
    ffi::CString,
    path::{Path, PathBuf},
    ptr,
    sync::{
        OnceLock,
        atomic::{AtomicPtr, Ordering},
    },
};

const VFS_NAME: &std::ffi::CStr = c"mailbox-vacuum";
static BASE: AtomicPtr<ffi::sqlite3_vfs> = AtomicPtr::new(ptr::null_mut());
static REGISTERED: OnceLock<i32> = OnceLock::new();

thread_local! {
    static SCRATCH: RefCell<Option<Scratch>> = const { RefCell::new(None) };
}

/// 打开可执行同卷 VACUUM 的数据库连接。常规文件操作委托给默认 VFS。
///
/// # Errors
///
/// `SQLite` 初始化、VFS 注册或打开数据库失败时返回错误。
pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let result = *REGISTERED.get_or_init(register);
    if result != ffi::SQLITE_OK {
        return Err(sqlite_error(result));
    }
    Connection::open_with_flags_and_vfs(path, OpenFlags::default(), VFS_NAME)
}

/// 在当前线程执行 VACUUM，并将匿名文件导向调用方持有的私有目录。
///
/// 加密库传入 `None`，禁止创建临时文件。
///
/// # Errors
///
/// 同一线程重入或 `SQLite` 执行失败时返回错误。
pub fn vacuum(conn: &Connection, dir: Option<&Path>) -> rusqlite::Result<()> {
    // URI 也能指定 VFS，执行前须确认连接确实经过此文件路由。
    let mut actual: *mut ffi::sqlite3_vfs = ptr::null_mut();
    let result = unsafe {
        ffi::sqlite3_file_control(
            conn.handle(),
            c"main".as_ptr(),
            ffi::SQLITE_FCNTL_VFS_POINTER,
            ptr::from_mut(&mut actual).cast(),
        )
    };
    if result != ffi::SQLITE_OK {
        return Err(sqlite_error(result));
    }
    if actual.is_null() || actual != unsafe { ffi::sqlite3_vfs_find(VFS_NAME.as_ptr()) } {
        return Err(sqlite_error(ffi::SQLITE_CANTOPEN));
    }
    SCRATCH.with(|scratch| {
        let mut current = scratch.borrow_mut();
        if current.is_some() {
            return Err(sqlite_error(ffi::SQLITE_MISUSE));
        }
        *current = Some(Scratch {
            dir: dir.map(Path::to_path_buf),
            filenames: Vec::new(),
        });
        Ok(())
    })?;
    let _scratch = ClearScratch;
    conn.execute_batch("VACUUM")
}

struct ClearScratch;

impl Drop for ClearScratch {
    fn drop(&mut self) {
        SCRATCH.with(|scratch| {
            scratch.borrow_mut().take();
        });
    }
}

struct Scratch {
    dir: Option<PathBuf>,
    filenames: Vec<Filename>,
}

struct Filename(ffi::sqlite3_filename);

impl Drop for Filename {
    fn drop(&mut self) {
        // VACUUM 返回前会释放临时附加库，中断路径也一样。
        unsafe { ffi::sqlite3_free_filename(self.0) };
    }
}

impl Scratch {
    fn temp_name(&mut self, flags: i32) -> Result<ffi::sqlite3_filename, i32> {
        if flags & ffi::SQLITE_OPEN_DELETEONCLOSE == 0 {
            return Err(ffi::SQLITE_CANTOPEN);
        }
        let path = self
            .dir
            .as_ref()
            .ok_or(ffi::SQLITE_CANTOPEN)?
            .join(format!("scratch-{}.sqlite", self.filenames.len()));
        let name = CString::new(path.to_str().ok_or(ffi::SQLITE_CANTOPEN)?)
            .map_err(|_| ffi::SQLITE_CANTOPEN)?;
        // 原生 VFS 可能读取文件名周围的 URI 元数据，也可能持有文件名到文件关闭。
        let filename = unsafe {
            ffi::sqlite3_create_filename(
                name.as_ptr(),
                c"".as_ptr(),
                c"".as_ptr(),
                0,
                ptr::null_mut(),
            )
        };
        if filename.is_null() {
            return Err(ffi::SQLITE_NOMEM);
        }
        self.filenames.push(Filename(filename));
        Ok(filename)
    }
}

fn register() -> i32 {
    // 默认 VFS 为静态对象。只复制固定字段，pNext 由 SQLite 管理。
    unsafe {
        let base = ffi::sqlite3_vfs_find(ptr::null());
        if base.is_null() || (*base).xOpen.is_none() {
            return ffi::SQLITE_CANTOPEN;
        }
        let wrapper = Box::new(ffi::sqlite3_vfs {
            iVersion: (*base).iVersion,
            szOsFile: (*base).szOsFile,
            mxPathname: (*base).mxPathname,
            pNext: ptr::null_mut(),
            zName: VFS_NAME.as_ptr(),
            pAppData: (*base).pAppData,
            xOpen: Some(open_file),
            xDelete: (*base).xDelete,
            xAccess: (*base).xAccess,
            xFullPathname: (*base).xFullPathname,
            xDlOpen: (*base).xDlOpen,
            xDlError: (*base).xDlError,
            xDlSym: (*base).xDlSym,
            xDlClose: (*base).xDlClose,
            xRandomness: (*base).xRandomness,
            xSleep: (*base).xSleep,
            xCurrentTime: (*base).xCurrentTime,
            xGetLastError: (*base).xGetLastError,
            xCurrentTimeInt64: (*base).xCurrentTimeInt64,
            xSetSystemCall: (*base).xSetSystemCall,
            xGetSystemCall: (*base).xGetSystemCall,
            xNextSystemCall: (*base).xNextSystemCall,
        });
        BASE.store(base, Ordering::Release);
        let registered = Box::into_raw(wrapper);
        let result = ffi::sqlite3_vfs_register(registered, 0);
        if result != ffi::SQLITE_OK {
            drop(Box::from_raw(registered));
        }
        result
    }
}

unsafe extern "C" fn open_file(
    _vfs: *mut ffi::sqlite3_vfs,
    name: ffi::sqlite3_filename,
    handle: *mut ffi::sqlite3_file,
    flags: i32,
    out_flags: *mut i32,
) -> i32 {
    let base = BASE.load(Ordering::Acquire);
    // SQLite 提供这些指针。按 VFS 契约，打开失败时 pMethods 也必须为空。
    unsafe {
        (*handle).pMethods = ptr::null();
    }
    let temp_flags = ffi::SQLITE_OPEN_DELETEONCLOSE
        | ffi::SQLITE_OPEN_TEMP_DB
        | ffi::SQLITE_OPEN_TEMP_JOURNAL
        | ffi::SQLITE_OPEN_TRANSIENT_DB
        | ffi::SQLITE_OPEN_SUBJOURNAL;
    let name = if name.is_null() || flags & temp_flags != 0 {
        let resolved = SCRATCH.try_with(|scratch| {
            let mut scratch = scratch.try_borrow_mut().map_err(|_| ffi::SQLITE_CANTOPEN)?;
            scratch
                .as_mut()
                .map_or(Ok(name), |scope| scope.temp_name(flags))
        });
        match resolved {
            Ok(Ok(name)) => name,
            Ok(Err(error)) => return error,
            Err(_) => return ffi::SQLITE_CANTOPEN,
        }
    } else {
        name
    };
    // 原生 VFS 沿用自身上下文和 SQLite 提供的缓冲区、标记位。
    unsafe {
        (*base).xOpen.map_or(ffi::SQLITE_CANTOPEN, |open| {
            open(base, name, handle, flags, out_flags)
        })
    }
}

fn sqlite_error(code: i32) -> rusqlite::Error {
    rusqlite::Error::SqliteFailure(ffi::Error::new(code), None)
}
