$ErrorActionPreference = 'Stop'

$uninstalled = $false
[array]$keys = Get-UninstallRegistryKey -SoftwareName 'SekhmetX*'

foreach ($key in $keys) {
  $file = $key.UninstallString.Trim('"')
  if ($file) {
    $packageArgs = @{
      packageName    = $env:ChocolateyPackageName
      fileType       = 'EXE'
      silentArgs     = '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP-'
      validExitCodes = @(0)
      file           = $file
    }
    Uninstall-ChocolateyPackage @packageArgs
    $uninstalled = $true
  }
}

if (-not $uninstalled) {
  Write-Warning "SekhmetX uninstall registry entry was not found; it may have been removed already."
}
