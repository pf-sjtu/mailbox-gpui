param(
    [Parameter(Mandatory)][ValidateSet("Encrypted", "Plaintext", "Restore", "Activate", "Resume", "Rollback", "Status", "Finish")][string]$Mode,
    [string]$Source,
    [string]$Destination,
    [switch]$UseSourcePassphrase
)
$ErrorActionPreference = 'Stop'

function Read-MigrationPassphrase([string]$Prompt) {
    $concealed = Read-Host -Prompt $Prompt -AsSecureString
    $pointer = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($concealed)
    try { [Runtime.InteropServices.Marshal]::PtrToStringBSTR($pointer) }
    finally {
        [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($pointer)
        $concealed.Dispose()
    }
}

$root = Split-Path -Parent $PSScriptRoot
$executable = Join-Path $root 'target/release/mailbox-app.exe'
$switchMode = $Mode -in @('Activate', 'Resume', 'Rollback', 'Status', 'Finish')
$needsArchive = !$switchMode -or $Mode -eq 'Activate'
if (($needsArchive -ne [bool]$Source) -or (!$switchMode -ne [bool]$Destination) -or
    ($switchMode -and $UseSourcePassphrase)) {
    throw '转换或恢复需要来源和目标；应用候选只需要来源；继续、回滚、状态和归档无需路径。'
}
$command = if ($switchMode) { '--storage-encryption-switch' }
    elseif ($Mode -eq 'Restore') { '--storage-encryption-restore' }
    else { '--storage-encryption-prepare' }
function Assert-MigrationRelease {
    & python (Join-Path $PSScriptRoot 'release_identity.py') --exe $executable "--require=$command" | Out-Null
    if ($LASTEXITCODE -ne 0) { throw '请先构建并验证支持该迁移命令的发布版本。' }
}
Assert-MigrationRelease

$plaintext = $true
if ($needsArchive) {
    $sourceDirectory = Resolve-Path -LiteralPath $Source
    $database = Join-Path $sourceDirectory.ProviderPath 'mailbox.sqlite'
    $header = [byte[]]::new(16)
    $stream = [IO.File]::OpenRead($database)
    try { $headerBytes = $stream.Read($header, 0, $header.Length) }
    finally { $stream.Dispose() }
    $plaintext = $headerBytes -eq 16 -and [Text.Encoding]::ASCII.GetString($header) -ceq "SQLite format 3`0"
}

$start = [Diagnostics.ProcessStartInfo]::new()
$start.FileName = $executable
$start.UseShellExecute = $false
$start.CreateNoWindow = $true
$start.RedirectStandardInput = $true
$start.RedirectStandardOutput = $true
$start.RedirectStandardError = $true
$start.StandardInputEncoding = [Text.UTF8Encoding]::new($false)
$start.StandardOutputEncoding = [Text.UTF8Encoding]::new($false)
$start.StandardErrorEncoding = [Text.UTF8Encoding]::new($false)
$start.ArgumentList.Add($command)
if ($switchMode) {
    $start.ArgumentList.Add($Mode.ToLowerInvariant())
    if ($needsArchive) { $start.ArgumentList.Add($sourceDirectory.ProviderPath) }
} else {
    $destinationPath = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Destination)
    $start.ArgumentList.Add($sourceDirectory.ProviderPath)
    $start.ArgumentList.Add($destinationPath)
    if ($Mode -ne 'Restore') { $start.ArgumentList.Add($Mode.ToLowerInvariant()) }
}

$passphrases = @{ source_passphrase = $null; destination_passphrase = $null }
$process = $null
try {
    if (!$switchMode -and (!$plaintext -or $UseSourcePassphrase)) {
        $passphrases.source_passphrase = Read-MigrationPassphrase '原备份或 blob 口令'
    }
    if ($Mode -eq 'Encrypted' -or ($Mode -eq 'Activate' -and !$plaintext)) {
        $passphrases.destination_passphrase = Read-MigrationPassphrase '目标备份口令'
    }
    Assert-MigrationRelease
    $process = [Diagnostics.Process]::Start($start)
    $standardOutput = $process.StandardOutput.ReadToEndAsync()
    $standardError = $process.StandardError.ReadToEndAsync()
    try {
        if ($needsArchive) { $process.StandardInput.WriteLine(($passphrases | ConvertTo-Json -Compress)) }
    }
    finally {
        $process.StandardInput.Close()
        $passphrases.Clear()
    }
    $process.WaitForExit()
    $result = $standardOutput.GetAwaiter().GetResult().Trim()
    $failure = $standardError.GetAwaiter().GetResult().Trim()
    if ($process.ExitCode -ne 0) { throw "离线迁移命令失败。$failure" }
    $receipt = if ($result) { $result | ConvertFrom-Json } else { $null }
    if ($switchMode) {
        $expected = switch ($Mode) {
            'Activate' { @('activated') }
            'Resume' { @('activated') }
            'Rollback' { @('rolled_back') }
            'Finish' { @('finished') }
            'Status' { @('idle', 'preparing', 'applying', 'activated', 'rolling_back', 'rolled_back', 'finishing') }
        }
        if (!$receipt -or $receipt.phase -notin $expected) { throw '切换命令未提供有效的阶段回执。' }
    } else {
        $expected = if ($Mode -eq 'Restore') { 'restored' } else { 'verified' }
        $marker = if ($Mode -eq 'Restore') { 'mailbox-restore.complete' } else { 'mailbox-backup.complete' }
        if (!$receipt -or $receipt.status -ne $expected -or
            !(Test-Path -LiteralPath (Join-Path $destinationPath $marker) -PathType Leaf)) {
            throw '迁移命令未提供有效的完成回执。'
        }
    }
    Write-Output $result
}
finally {
    $passphrases.Clear()
    if ($process) { $process.Dispose() }
}
