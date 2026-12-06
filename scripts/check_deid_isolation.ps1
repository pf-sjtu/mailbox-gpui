# check_deid_isolation.ps1 — 校验 mailbox-deid / mailbox-deid-server 的依赖树
# 不含任何 mailbox 业务 crate，保证 deid 服务可独立发布/审计。
#
# 用法:  powershell -File scripts/check_deid_isolation.ps1
# 退出码: 0 = 干净；1 = 发现被禁依赖或 cargo tree 失败。

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot
try {
    $banned = @("mailbox-core", "mailbox-storage", "mailbox-app", "mailbox-sync", "mailbox-backends")
    $failed = $false

    foreach ($pkg in @("mailbox-deid", "mailbox-deid-server")) {
        Write-Host "=== cargo tree -p $pkg ==="
        $tree = cargo tree -p $pkg 2>&1
        if ($LASTEXITCODE -ne 0) {
            Write-Error "cargo tree -p $pkg 失败: $tree"
            $failed = $true
            continue
        }
        $tree | Write-Host
        foreach ($b in $banned) {
            # 依赖行形如 "├── mailbox-core v0.1.0 (...)"；用单词边界匹配包名。
            if ($tree | Select-String -Pattern "\b$b\b") {
                Write-Error "$pkg 依赖被禁 crate: $b"
                $failed = $true
            }
        }
    }

    if ($failed) { exit 1 }
    Write-Host "依赖隔离检查通过：deid 两 crate 均未依赖 mailbox-* 业务 crate。"
    exit 0
} finally {
    Pop-Location
}
