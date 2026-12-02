# CI only: exercise the installed, one-shot helper on a disposable elevated Windows runner.
param([Parameter(Mandatory)][string]$Executable)
$ErrorActionPreference = 'Stop'
if (!$env:GITHUB_ACTIONS -or !$env:RUNNER_TEMP) { throw 'Run this smoke test only on a disposable GitHub Actions runner' }
$principal = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
if (!$principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'The smoke test requires an elevated runner token' }
$Executable = (Resolve-Path -LiteralPath $Executable).Path
$previousDataDir = $env:DAOZAI_DATA_DIR
$env:DAOZAI_DATA_DIR = Join-Path $env:RUNNER_TEMP ('daozai-helper-data-' + [Guid]::NewGuid().ToString('N'))
function Invoke-Helper([string[]]$HelperArguments) {
    $process = Start-Process -FilePath $Executable -ArgumentList $HelperArguments -WindowStyle Hidden -PassThru
    try {
        if (!$process.WaitForExit(60000)) {
            Stop-Process -InputObject $process -ErrorAction SilentlyContinue
            throw 'Memory helper timed out'
        }
        return [BitConverter]::ToUInt32([BitConverter]::GetBytes([int]$process.ExitCode), 0)
    } finally { $process.Dispose() }
}
try {
    foreach ($arguments in @(
        @('--daozai-memory-cleanup'),
        @('--daozai-memory-cleanup', 'invalid'),
        @('--daozai-memory-cleanup', 'both', '--output=forbidden')
    )) {
        if ((Invoke-Helper $arguments) -ne 3657629695L) { throw 'Helper accepted invalid or extra arguments' } # 0xDA02FFFF
    }
    # The hosted VM is elevated already; this performs both native operations once without UAC.
    $code = Invoke-Helper @('--daozai-memory-cleanup', 'both')
    if ($code -ne 3657498641L) { throw ('Native cache/standby cleanup failed: 0x{0:X8}' -f $code) } # 0xDA010011
    if (Test-Path -LiteralPath $env:DAOZAI_DATA_DIR) { throw 'Helper initialized application data or plugins' }
    Write-Output 'Verified installed elevated cache + standby cleanup, strict arguments, early exit and no application-data writes'
} finally { $env:DAOZAI_DATA_DIR = $previousDataDir }
