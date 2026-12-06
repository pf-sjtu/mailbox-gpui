# start_deid.ps1 — 启动 deid-server。
#
# 用法:  powershell -File scripts/start_deid.ps1 -Config path/to/deid.toml
#
# 行为:
#   - 解析配置中的 token_source 并做可用性预检（file/env 严格，keyring 尽力）；
#   - 优先运行 target/release/deid-server.exe，缺失时回退 cargo run；
#   - 永不把 token 值写入输出/日志。

param(
    [Parameter(Mandatory = $true)]
    [string]$Config
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $PSScriptRoot
$configPath = Resolve-Path $Config -ErrorAction Stop

# --- 解析 token_source（宽松 TOML 行解析，不引入解析器依赖） ---
$toml = Get-Content $configPath -Raw
$tokenSource = "keyring"
if ($toml -match 'token_source\s*=\s*"([^"]+)"') {
    $tokenSource = $Matches[1]
}

switch -Regex ($tokenSource) {
    '^env:(.+)$' {
        $var = $Matches[1]
        if ([string]::IsNullOrEmpty([Environment]::GetEnvironmentVariable($var))) {
            throw "token_source=$tokenSource：环境变量 $var 未设置或为空"
        }
        Write-Host "token 来源 env:$var — OK（值不回显）"
    }
    '^file:(.+)$' {
        $p = $Matches[1]
        if (-not (Test-Path $p)) { throw "token_source=$tokenSource：文件不存在" }
        if ([string]::IsNullOrWhiteSpace((Get-Content $p -Raw))) {
            throw "token_source=$tokenSource：文件为空"
        }
        Write-Host "token 来源 file — OK（值不回显）"
    }
    '^keyring$' {
        # 尽力检查：cmdkey 列出的 target 名与存储内部命名未必一致，
        # 读不到只警告——服务启动本身对 keyring 失败 fail-closed。
        $listed = cmdkey /list 2>$null | Select-String -SimpleMatch "mailbox"
        if ($listed) {
            Write-Host "token 来源 keyring — 找到 mailbox 相关凭据条目"
        } else {
            Write-Warning "keyring 中未列出 mailbox 条目；服务启动时若读不到 deid_token 将拒绝启动"
        }
    }
    default { throw "无法识别的 token_source: $tokenSource" }
}

# --- 启动 ---
$exe = Join-Path $repoRoot "target/release/deid-server.exe"
if (Test-Path $exe) {
    Write-Host "启动 $exe --config $configPath"
    & $exe --config $configPath
} else {
    Write-Warning "release 二进制不存在，回退到 cargo run --release（首次会编译）"
    Push-Location $repoRoot
    try {
        cargo run -p mailbox-deid-server --release -- --config $configPath
    } finally {
        Pop-Location
    }
}
exit $LASTEXITCODE
