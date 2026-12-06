use super::{Error, records::RawCredentials};
use keyring_core::{Entry, Error as KeyringError};
use std::{collections::HashMap, io, sync::OnceLock};

pub(super) struct WindowsKeyring;

impl WindowsKeyring {
    fn entry(name: &str) -> Result<Entry, Error> {
        const SERVICE: &str = "mailbox";
        static STORE: OnceLock<Result<(), String>> = OnceLock::new();
        STORE
            .get_or_init(|| {
                windows_native_keyring_store::Store::new()
                    .map(|store| keyring_core::set_default_store(store))
                    .map_err(|error| error.to_string())
            })
            .as_ref()
            .map_err(|error| Error::System(error.clone()))?;
        let modifiers = HashMap::from([("target", name), ("persistence", "Local")]);
        Entry::new_with_modifiers(SERVICE, name, &modifiers).map_err(|error| map_error(&error))
    }
}

fn map_error(error: &KeyringError) -> Error {
    Error::System(error.to_string())
}

impl RawCredentials for WindowsKeyring {
    fn read(&self, name: &str) -> Result<Option<String>, Error> {
        match Self::entry(name)?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(KeyringError::NoEntry) => Ok(None),
            Err(error) => Err(map_error(&error)),
        }
    }

    fn write(&self, name: &str, value: &str) -> Result<(), Error> {
        Self::entry(name)?
            .set_password(value)
            .map_err(|error| map_error(&error))
    }

    fn remove(&self, name: &str) -> Result<bool, Error> {
        match Self::entry(name)?.delete_credential() {
            Ok(()) => Ok(true),
            Err(KeyringError::NoEntry) => Ok(false),
            Err(error) => Err(map_error(&error)),
        }
    }
}

pub(super) fn with_lock<T>(
    operation: impl FnOnce(&WindowsKeyring) -> Result<T, Error>,
) -> Result<T, Error> {
    let _guard = lock::Guard::acquire()
        .map_err(|error| Error::System(format!("凭据存储锁失败: {error}")))?;
    operation(&WindowsKeyring)
}

mod lock {
    #![allow(unsafe_code)] // 这里只封装 Win32 令牌、ACL 和互斥体。
    use super::io;
    use std::{
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
        ptr,
        sync::OnceLock,
    };
    use windows_sys::Win32::{
        Foundation::{
            ERROR_INSUFFICIENT_BUFFER, HLOCAL, LocalFree, WAIT_ABANDONED, WAIT_OBJECT_0,
            WAIT_TIMEOUT,
        },
        Security::{
            Authorization::{
                ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
                SDDL_REVISION_1,
            },
            GetTokenInformation, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
        },
        System::Threading::{
            CreateMutexW, GetCurrentProcess, OpenProcessToken, ReleaseMutex, WaitForSingleObject,
        },
    };

    struct LocalAllocation(HLOCAL);

    impl Drop for LocalAllocation {
        fn drop(&mut self) {
            // SAFETY: 指针来自要求以 LocalFree 释放的 Win32 API。
            unsafe { LocalFree(self.0) };
        }
    }

    fn current_user_sid() -> io::Result<String> {
        let mut token = ptr::null_mut();
        // SAFETY: 进程伪句柄有效，token 是可写的输出参数。
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: 成功调用返回需要关闭的新令牌句柄。
        let token = unsafe { OwnedHandle::from_raw_handle(token) };
        let mut needed = 0;
        // SAFETY: 使用空缓冲区查询 TokenUser 所需大小。
        let status = unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                ptr::null_mut(),
                0,
                &raw mut needed,
            )
        };
        if status == 0 {
            let error = io::Error::last_os_error();
            if error
                .raw_os_error()
                .and_then(|code| u32::try_from(code).ok())
                != Some(ERROR_INSUFFICIENT_BUFFER)
            {
                return Err(error);
            }
        }
        if (needed as usize) < size_of::<TOKEN_USER>() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        // TOKEN_USER 含有指针，缓冲区需按指针大小对齐。
        let mut user = vec![0usize; (needed as usize).div_ceil(size_of::<usize>())];
        // SAFETY: 缓冲区对齐且容量至少为 needed。令牌句柄仍有效。
        if unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                user.as_mut_ptr().cast(),
                needed,
                &raw mut needed,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let mut string = ptr::null_mut();
        // SAFETY: GetTokenInformation 已写入 TOKEN_USER；其 SID 指针在 user 存活期间有效。
        if unsafe {
            ConvertSidToStringSidW(
                (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid,
                &raw mut string,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let _allocated = LocalAllocation(string.cast());
        // SAFETY: 成功转换返回 NUL 结尾的字符串，LocalAllocation 保持其存活。
        let wide = unsafe { wide_slice(string) };
        String::from_utf16(wide).map_err(|_| io::ErrorKind::InvalidData.into())
    }

    unsafe fn wide_slice<'a>(string: *const u16) -> &'a [u16] {
        let mut len = 0;
        // SAFETY: 调用方保证指针指向 NUL 结尾的字符串。
        unsafe {
            while *string.add(len) != 0 {
                len += 1;
            }
            std::slice::from_raw_parts(string, len)
        }
    }

    pub(super) struct Guard(&'static OwnedHandle);

    impl Guard {
        pub(super) fn acquire() -> io::Result<Self> {
            static MUTEX: OnceLock<OwnedHandle> = OnceLock::new();
            let handle = if let Some(handle) = MUTEX.get() {
                handle
            } else {
                let opened = Self::open()?;
                MUTEX.get_or_init(move || opened)
            };
            // SAFETY: 进程级句柄在等待期间保持有效。放弃的锁也由当前线程取得。
            match unsafe { WaitForSingleObject(handle.as_raw_handle(), 15_000) } {
                WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Self(handle)),
                WAIT_TIMEOUT => Err(io::ErrorKind::TimedOut.into()),
                _ => Err(io::Error::last_os_error()),
            }
        }

        fn open() -> io::Result<OwnedHandle> {
            let sid = current_user_sid()?;
            let name: Vec<u16> = format!("Global\\Mailbox.CredentialStore.v2.{sid}")
                .encode_utf16()
                .chain([0])
                .collect();
            let sddl: Vec<u16> = format!("D:P(A;;GA;;;{sid})")
                .encode_utf16()
                .chain([0])
                .collect();
            let mut descriptor = ptr::null_mut();
            // SAFETY: SDDL 以 NUL 结尾，descriptor 是可写的输出参数。
            if unsafe {
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    sddl.as_ptr(),
                    SDDL_REVISION_1,
                    &raw mut descriptor,
                    ptr::null_mut(),
                )
            } == 0
            {
                return Err(io::Error::last_os_error());
            }
            let descriptor = LocalAllocation(descriptor);
            let attributes = SECURITY_ATTRIBUTES {
                nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>())
                    .expect("结构大小可放入 DWORD"),
                lpSecurityDescriptor: descriptor.0,
                bInheritHandle: 0,
            };
            // SAFETY: 名称以 NUL 结尾，attributes 及其安全描述符在调用中保持有效。
            let handle = unsafe { CreateMutexW(&raw const attributes, 0, name.as_ptr()) };
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: 成功调用返回新的、可用 CloseHandle 关闭的非空句柄。
            Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
        }
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            // SAFETY: 当前线程在成功等待后独占该互斥体。
            unsafe { ReleaseMutex(self.0.as_raw_handle()) };
        }
    }
}
