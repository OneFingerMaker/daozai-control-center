# CI: verify the real built payload, installed diagnostics entry and uninstall.
# Run only on a disposable Windows runner; the existing installer tests cover option combinations.
param([string]$OutputDirectory)
$ErrorActionPreference = 'Stop'
$project = Split-Path $PSScriptRoot -Parent
if (!$OutputDirectory) { $OutputDirectory = Join-Path $project 'dist' }
$setup = @(Get-ChildItem -LiteralPath $OutputDirectory -Filter 'Daozai-Setup-*-x64.exe')
$archive = @(Get-ChildItem -LiteralPath $OutputDirectory -Filter 'Daozai-v*-windows-x64.zip')
if ($setup.Count -ne 1 -or $archive.Count -ne 1) { throw 'Expected one installer and one portable archive' }
$root = Join-Path $env:RUNNER_TEMP ('daozai-package-' + [Guid]::NewGuid().ToString('N'))
$installed = Join-Path $root 'installed files'
New-Item -ItemType Directory -Path $root -Force | Out-Null
Expand-Archive -LiteralPath $archive[0].FullName -DestinationPath (Join-Path $root 'portable')
$portable = @(Get-ChildItem -LiteralPath (Join-Path $root 'portable') -Filter daozai.exe -Recurse)
if ($portable.Count -ne 1) { throw 'Portable executable missing or ambiguous' }
try {
    $process = Start-Process -FilePath $setup[0].FullName -ArgumentList @('/S', '/DESKTOP=0', '/AUTOSTART=0', "/D=$installed") -PassThru
    if (!$process.WaitForExit(60000) -or $process.ExitCode -ne 0) { throw 'Installer failed or timed out' }
    $program = Join-Path $installed 'daozai.exe'
    if ((Get-FileHash -LiteralPath $program).Hash -ne (Get-FileHash -LiteralPath $portable[0].FullName).Hash) { throw 'Installed executable differs from portable package' }
    & (Join-Path $project 'tests/diagnostics_archive.ps1') -Executable $program
    & (Join-Path $project 'tests/admin_memory.ps1') -Executable $program
    $process = Start-Process -FilePath (Join-Path $installed 'Uninstall.exe') -ArgumentList @('/S', "_?=$installed") -PassThru
    if (!$process.WaitForExit(30000) -or $process.ExitCode -ne 0) { throw 'Uninstaller failed or timed out' }
    if (Test-Path -LiteralPath $program) { throw 'Uninstaller left the installed executable' }
    Write-Output 'Verified real installer, portable payload, installed diagnostics and uninstall'
} finally {
    if (Test-Path -LiteralPath (Join-Path $installed 'Uninstall.exe')) {
        $cleanup = Start-Process -FilePath (Join-Path $installed 'Uninstall.exe') -ArgumentList @('/S', "_?=$installed") -PassThru
        $null = $cleanup.WaitForExit(30000)
    }
}
