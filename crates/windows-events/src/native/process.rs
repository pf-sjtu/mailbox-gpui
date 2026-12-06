//! 原生进程和 TCP 监听查询，独立于控制台。
use std::{
    ffi::{OsStr, OsString},
    mem::{offset_of, size_of},
    os::windows::ffi::OsStringExt,
    path::Path,
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_INSUFFICIENT_BUFFER, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT},
        NetworkManagement::IpHelper::{
            GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID,
            MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
        },
        Networking::WinSock::{AF_INET, AF_INET6},
        System::Threading::{
            OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_NAME_WIN32,
            PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
            QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
        },
    },
    core::PWSTR,
};

struct Process(HANDLE);

impl Process {
    fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> Option<Self> {
        // 权限仅限非继承的进程句柄，成功后由 Drop 释放。
        unsafe { OpenProcess(access, false, pid) }.ok().map(Self)
    }

    fn has_image_name(&self, expected: &OsStr) -> bool {
        let mut buffer = vec![0u16; 32_768];
        let mut length = 32_768;
        // 缓冲区有 length 个 UTF-16 码元，句柄在查询期间有效。
        if unsafe {
            QueryFullProcessImageNameW(
                self.0,
                PROCESS_NAME_WIN32,
                PWSTR(buffer.as_mut_ptr()),
                &raw mut length,
            )
        }
        .is_err()
        {
            return false;
        }
        buffer.truncate(length as usize);
        let path = OsString::from_wide(&buffer);
        Path::new(&path)
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case(expected))
            // 已退出的进程可能仍有打开的句柄。
            && unsafe { WaitForSingleObject(self.0, 0) } == WAIT_TIMEOUT
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // OpenProcess 返回的拥有型句柄只能关闭一次。
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// 查询当前存活进程的可执行文件名。
#[must_use]
pub fn process_has_image_name(pid: u32, expected: &OsStr) -> bool {
    Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE)
        .is_some_and(|process| process.has_image_name(expected))
}

/// 在同一个句柄内确认进程身份并终止，避免 PID 在检查与终止之间被复用。
#[must_use]
pub fn terminate_process_with_image_name(pid: u32, expected: &OsStr) -> bool {
    let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE | PROCESS_TERMINATE;
    let Some(process) =
        Process::open(pid, access).filter(|process| process.has_image_name(expected))
    else {
        return false;
    };
    // 同一进程句柄具备终止及等待权限，最多等待两秒。
    unsafe {
        TerminateProcess(process.0, 1).is_ok()
            && WaitForSingleObject(process.0, 2_000) == WAIT_OBJECT_0
    }
}

fn listener_table(family: u32) -> Vec<u32> {
    let mut bytes = 0u32;
    let mut words = Vec::<u32>::new();
    // 监听表可能在探测长度和读取之间增大，限次重试。
    for _ in 0..4 {
        let pointer = (!words.is_empty()).then(|| words.as_mut_ptr().cast());
        // u32 缓冲区满足表头和行字段的对齐要求，并可容纳 bytes 个字节。
        let status = unsafe {
            GetExtendedTcpTable(
                pointer,
                &raw mut bytes,
                false,
                family,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        if status == 0 {
            return words;
        }
        if status != ERROR_INSUFFICIENT_BUFFER.0 {
            break;
        }
        words.resize((bytes as usize).div_ceil(size_of::<u32>()), 0);
    }
    Vec::new()
}

fn append_listeners(
    listeners: &mut Vec<(u32, u16)>,
    words: &[u32],
    table_offset: usize,
    row_bytes: usize,
    port_offset: usize,
    pid_offset: usize,
) {
    let width = size_of::<u32>();
    let Some(rows) = words.get(table_offset / width..) else {
        return;
    };
    let count = words[0] as usize;
    for row in rows.chunks_exact(row_bytes / width).take(count) {
        let [high, low, ..] = row[port_offset / width].to_ne_bytes();
        let port = u16::from_be_bytes([high, low]);
        listeners.push((row[pid_offset / width], port));
    }
}

/// 读取系统 IPv4 和 IPv6 TCP 监听表，返回进程 ID 和主机字节序的端口号。
#[must_use]
pub fn tcp_listeners() -> Vec<(u32, u16)> {
    let mut listeners = Vec::new();
    append_listeners(
        &mut listeners,
        &listener_table(u32::from(AF_INET.0)),
        offset_of!(MIB_TCPTABLE_OWNER_PID, table),
        size_of::<MIB_TCPROW_OWNER_PID>(),
        offset_of!(MIB_TCPROW_OWNER_PID, dwLocalPort),
        offset_of!(MIB_TCPROW_OWNER_PID, dwOwningPid),
    );
    append_listeners(
        &mut listeners,
        &listener_table(u32::from(AF_INET6.0)),
        offset_of!(MIB_TCP6TABLE_OWNER_PID, table),
        size_of::<MIB_TCP6ROW_OWNER_PID>(),
        offset_of!(MIB_TCP6ROW_OWNER_PID, dwLocalPort),
        offset_of!(MIB_TCP6ROW_OWNER_PID, dwOwningPid),
    );
    listeners
}
