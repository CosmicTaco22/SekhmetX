$ErrorActionPreference = 'Stop'

$packageArgs = @{
  packageName    = $env:ChocolateyPackageName
  fileType       = 'EXE'
  url64bit       = 'https://github.com/CosmicTaco22/SekhmetX/releases/download/v__VERSION__/sekhmetx-v__VERSION__-windows-x86_64-setup.exe'
  checksum64     = '__SHA256_X64__'
  checksumType64 = 'sha256'
  silentArgs     = '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP-'
  validExitCodes = @(0)
  softwareName   = 'SekhmetX*'
}

Install-ChocolateyPackage @packageArgs
