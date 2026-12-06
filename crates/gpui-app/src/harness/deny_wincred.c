/* 采集进程中 Windows 凭据 API 的最终拒绝点，含 GPUI 平台自身的入口。 */
__declspec(dllimport) __declspec(noreturn) void __stdcall ExitProcess(unsigned long code);

/* Windows ARM64/x64 中 ANSI 和 Unicode 版本的指针参数 ABI 相同。 */
#define DENY_CREDENTIAL_API(name, params)                     \
    int __stdcall name params { ExitProcess(77); }             \
    int (__stdcall *const __imp_##name) params = name

DENY_CREDENTIAL_API(CredReadW, (const void *, unsigned long, unsigned long, void **));
DENY_CREDENTIAL_API(CredReadA, (const void *, unsigned long, unsigned long, void **));
DENY_CREDENTIAL_API(CredWriteW, (const void *, unsigned long));
DENY_CREDENTIAL_API(CredWriteA, (const void *, unsigned long));
DENY_CREDENTIAL_API(CredDeleteW, (const void *, unsigned long, unsigned long));
DENY_CREDENTIAL_API(CredDeleteA, (const void *, unsigned long, unsigned long));
DENY_CREDENTIAL_API(CredEnumerateW, (const void *, unsigned long, unsigned long *, void ***));
DENY_CREDENTIAL_API(CredEnumerateA, (const void *, unsigned long, unsigned long *, void ***));
