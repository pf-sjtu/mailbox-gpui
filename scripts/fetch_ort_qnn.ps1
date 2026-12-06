# 下载 Microsoft.ML.OnnxRuntime.QNN NuGet（win-arm64），解出 deid-server
# 运行时所需的 onnxruntime.dll / onnxruntime_providers_qnn.dll / Qnn*.dll 到
# target/ort-qnn-<version>/。用法：powershell scripts/fetch_ort_qnn.ps1 [-Version 1.30.0]
param(
    [string]$Version = "1.30.0",
    [string]$OutDir = ""
)

$ErrorActionPreference = "Stop"

$root = Split-Path -Parent $PSScriptRoot
$short = $Version -replace "\.", ""
$short = $short.Substring(0, [Math]::Min(3, $short.Length))
if (-not $OutDir) { $OutDir = Join-Path $root "target/ort-qnn-$short" }

$pkg = "Microsoft.ML.OnnxRuntime.QNN"
$url = "https://www.nuget.org/api/v2/package/$pkg/$Version"
$zip = Join-Path $env:TEMP "$pkg.$Version.nupkg.zip"
$extract = Join-Path $env:TEMP "$pkg.$Version"

Write-Host "[fetch] $pkg $Version -> $OutDir"
Invoke-WebRequest -Uri $url -OutFile $zip -UseBasicParsing
if (Test-Path $extract) { Remove-Item -Recurse -Force $extract }
Expand-Archive -Path $zip -DestinationPath $extract

# NuGet 内 win-arm64 原生资产目录
$native = Join-Path $extract "runtimes/win-arm64/native"
if (-not (Test-Path $native)) {
    # 兼容 arm64x 打包形态
    $native = Join-Path $extract "runtimes/win-arm64x/native"
}
if (-not (Test-Path $native)) {
    Get-ChildItem -Recurse $extract -Filter "onnxruntime.dll" | Select-Object FullName
    throw "NuGet 内未找到 win-arm64 native 目录，请检查包结构"
}

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
Get-ChildItem $native -Filter "*.dll" | ForEach-Object {
    Copy-Item $_.FullName (Join-Path $OutDir $_.Name) -Force
}
# onnxruntime.lib 若存在也拷出（调试用）
Get-ChildItem $native -Filter "*.lib" -ErrorAction SilentlyContinue | ForEach-Object {
    Copy-Item $_.FullName (Join-Path $OutDir $_.Name) -Force
}

$required = @("onnxruntime.dll", "onnxruntime_providers_qnn.dll", "QnnHtp.dll")
foreach ($f in $required) {
    if (-not (Test-Path (Join-Path $OutDir $f))) { throw "缺少必需文件 $f" }
}
Write-Host "[done] $(($required + '等') -join ' ') 已就位 -> $OutDir"
Get-ChildItem $OutDir -Filter "*.dll" | Select-Object Name
