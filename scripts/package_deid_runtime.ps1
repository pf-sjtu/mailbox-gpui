# package_deid_runtime.ps1 — 组装 deid/ 运行时目录（deid-server.exe + ort DLL + models）。
# 产出布局与 mailbox-app 托管定位约定一致：把该目录放到 mailbox-app.exe 同级即自动拉起。
#
# 用法：pwsh -File scripts/package_deid_runtime.ps1 [-Rebuild] [-OutDir target/release/deid]
# 注意：仓库根 dist/ 是前端 vite 产物目录，不要把 deid 运行时放那里。
param(
    [string]$OutDir = "target/release/deid",
    [string]$OrtDir = "",
    [string]$ModelDir = "tools/deid-model/models/bert-cluener",
    [switch]$Rebuild
)
$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $PSScriptRoot
Set-Location $repoRoot

$exe = "target/release/deid-server.exe"
if ($Rebuild -or -not (Test-Path -LiteralPath $exe)) {
    Write-Host "[pkg] 构建 release deid-server..."
    cargo build -p mailbox-deid-server --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build 失败" }
}
if ([string]::IsNullOrEmpty($OrtDir)) {
    $OrtDir = Get-ChildItem "target" -Directory -Filter "ort-qnn-*" |
        Sort-Object Name -Descending | Select-Object -First 1 -ExpandProperty FullName
    if (-not $OrtDir) { throw "未找到 target/ort-qnn-*，先跑 scripts/fetch_ort_qnn.ps1" }
}
if (-not (Test-Path "$ModelDir/manifest.json")) { throw "模型目录缺 manifest.json: $ModelDir" }
# 默认只加载最小桶 128（见 crates/deid-server/src/config.rs::DEFAULT_BUCKETS 与
# tools/deid-model/README.md「桶策略实测」）：召回与三桶持平、长文本 p95 更低，
# 且只需一个模型文件。-ModelBuckets 可显式覆盖为 "128,256,512" 以回退三桶。
$ModelBuckets = if ($env:MAILBOX_DEID_MODEL_BUCKETS) { $env:MAILBOX_DEID_MODEL_BUCKETS } else { "128" }
$bucketList = ($ModelBuckets -split "," | ForEach-Object { $_.Trim() } | Where-Object { $_ }) -join ","
if (-not $bucketList) { throw "MAILBOX_DEID_MODEL_BUCKETS 为空或非法: '$ModelBuckets'" }
foreach ($b in ($bucketList -split ",")) {
    if (-not (Test-Path "$ModelDir/model_$b.onnx")) { throw "模型目录缺桶 ${b}: $ModelDir/model_$b.onnx" }
}

New-Item -ItemType Directory -Force -Path "$OutDir/ort", "$OutDir/models" | Out-Null
Copy-Item $exe "$OutDir/deid-server.exe" -Force
Copy-Item "$OrtDir/*.dll" "$OutDir/ort/" -Force
Copy-Item "$ModelDir/*" "$OutDir/models/" -Force
# 托管配置由应用按默认桶生成（不写 buckets → 服务端 DEFAULT_BUCKETS）；
# 需要多桶时用 -ModelBuckets "128,256,512" 打包，并把 buckets 写进 deid 配置。
@"
# mailbox 托管 deid-server 桶配置参考（deid-server --config 的 TOML）
buckets = [$bucketList]
"@ | Set-Content -Path "$OutDir/MODEL_BUCKETS.txt" -Encoding UTF8
Write-Host "[pkg] 完成 -> $OutDir"
Write-Host "[pkg] 打包桶: $bucketList（缺失的其它 model_*.onnx 仍会随目录复制，但不参与加载）"
Write-Host "[pkg] 把 deid/ 整个目录放到 mailbox-app.exe 同级；deid.enabled 时应用自动拉起。"
Write-Host "[pkg] deid-server.exe 单独双击也可运行（keyring 无 token 时自动生成）。"
