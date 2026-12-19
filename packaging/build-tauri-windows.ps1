<#
Builds build/installers/pallago_<version>_x64-setup.exe, the per-user NSIS installer of the Tauri app,
with build/runtime/ as its resources, plus SHA256SUMS-windows.txt.

Signing uses Azure Artifact Signing and is off unless PALLAGO_WIN_SIGN_ENDPOINT, PALLAGO_WIN_SIGN_ACCOUNT
and PALLAGO_WIN_SIGN_PROFILE are all set. Then this script signs every .exe, .dll and .pyd in the runtime
before bundling, and Tauri calls it back with -SignFile for the app, the uninstaller and the installer.
Optional:
  PALLAGO_WIN_SIGN_DLIB      Azure.CodeSigning.Dlib.dll (x64); otherwise downloaded from NuGet
  PALLAGO_WIN_SIGNTOOL       signtool.exe; otherwise the newest Windows SDK's x64 one
  PALLAGO_WIN_SIGN_DRY_RUN=1 print each signtool command instead of running it
The dlib signs in as DefaultAzureCredential does, for example from AZURE_TENANT_ID, AZURE_CLIENT_ID and
AZURE_CLIENT_SECRET, or from an `az login` session. docs/superpowers/plans/2026-12-12-installers.md lists
the Azure setup.
#>
param([string]$SignFile)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$Root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$SignDir = Join-Path $Root 'build\signing'

# The Artifact Signing settings, or $null when any is missing (signing is off).
function Get-SignSettings {
  $s = [ordered]@{
    Endpoint               = $env:PALLAGO_WIN_SIGN_ENDPOINT
    CodeSigningAccountName = $env:PALLAGO_WIN_SIGN_ACCOUNT
    CertificateProfileName = $env:PALLAGO_WIN_SIGN_PROFILE
  }
  if (@($s.Values | Where-Object { -not $_ }).Count) { return $null }
  return $s
}

function Get-SignTool {
  if ($env:PALLAGO_WIN_SIGNTOOL) { return $env:PALLAGO_WIN_SIGNTOOL }
  $kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
  # Artifact Signing's dlib does not support the 20348 SDK's signtool (Microsoft's documented exception).
  $found = Get-ChildItem $kits -Directory -Filter '10.*' -ErrorAction SilentlyContinue |
    Where-Object { ([version]$_.Name).Build -ne 20348 } |
    Sort-Object { [version]$_.Name } -Descending |
    ForEach-Object { Join-Path $_.FullName 'x64\signtool.exe' } |
    Where-Object { Test-Path $_ } | Select-Object -First 1
  if (-not $found) { throw 'build-tauri-windows: no signtool.exe in the Windows SDK; set PALLAGO_WIN_SIGNTOOL' }
  return $found
}

# Microsoft's SignTool plug-in for Artifact Signing, from the Microsoft.ArtifactSigning.Client package.
function Get-Dlib {
  if ($env:PALLAGO_WIN_SIGN_DLIB) { return $env:PALLAGO_WIN_SIGN_DLIB }
  $pkg = Join-Path $SignDir 'Microsoft.ArtifactSigning.Client'
  if (-not (Test-Path $pkg)) {
    New-Item -ItemType Directory -Force $SignDir | Out-Null
    $zip = "$pkg.zip"
    Invoke-WebRequest 'https://www.nuget.org/api/v2/package/Microsoft.ArtifactSigning.Client' -OutFile $zip -UseBasicParsing
    Expand-Archive $zip $pkg
    Remove-Item $zip
  }
  $dlib = Get-ChildItem $pkg -Recurse -Filter 'Azure.CodeSigning.Dlib.dll' |
    Where-Object { $_.FullName -match '[\\/]x64[\\/]' } | Select-Object -First 1
  if (-not $dlib) { throw "build-tauri-windows: no x64 Azure.CodeSigning.Dlib.dll under $pkg" }
  return $dlib.FullName
}

function Invoke-Sign([string[]]$Files) {
  $settings = Get-SignSettings
  New-Item -ItemType Directory -Force $SignDir | Out-Null
  $metadata = Join-Path $SignDir 'metadata.json'
  [IO.File]::WriteAllText($metadata, ($settings | ConvertTo-Json), (New-Object Text.UTF8Encoding $false))
  $signtool = Get-SignTool
  $dlib = Get-Dlib
  for ($i = 0; $i -lt $Files.Count; $i += 50) {   # batches keep each command line short
    $batch = $Files[$i..([Math]::Min($i + 49, $Files.Count - 1))]
    $signArgs = @('sign', '/fd', 'SHA256', '/tr', 'http://timestamp.acs.microsoft.com', '/td', 'SHA256',
                  '/dlib', $dlib, '/dmdf', $metadata) + $batch
    if ($env:PALLAGO_WIN_SIGN_DRY_RUN -eq '1') {
      Write-Host "build-tauri-windows: dry run: `"$signtool`" $($signArgs -join ' ')"
      continue
    }
    & $signtool @signArgs
    if ($LASTEXITCODE) { throw "build-tauri-windows: signtool exited $LASTEXITCODE" }
  }
}

# Tauri's signCommand calls back here, once per file it signs.
if ($SignFile) {
  if (-not (Get-SignSettings)) { throw 'build-tauri-windows: -SignFile needs PALLAGO_WIN_SIGN_ENDPOINT, _ACCOUNT and _PROFILE' }
  Invoke-Sign @($SignFile)
  exit 0
}

Push-Location $Root
try {
  # Same staleness rule as build-tauri-macos.sh: build-runtime.ps1 always rebuilds, so call it only when an input is newer.
  $complete = 'build\runtime\.complete'
  $inputs = @('helper\pins.env', 'helper\setup-dev.sh', 'bridge\ra_bizhawk_bridge.py', 'bridge\ra_mmbn3_shim.py', 'packaging\build-runtime.ps1',
              'packaging\build_runtime.py', 'packaging\fuse.py', 'packaging\soeclient.patch') +
            @(Get-ChildItem helper -Filter *.py -File | Where-Object Name -notlike 'test_*' | ForEach-Object FullName) +
            @(Get-ChildItem helper\hooks -Filter *.py -File | Where-Object Name -notlike 'test_*' | ForEach-Object FullName) +
            @(Get-ChildItem games -Filter *.json -File | ForEach-Object FullName)
  $rebuild = -not (Test-Path $complete)
  if (-not $rebuild) {
    $built = (Get-Item $complete).LastWriteTimeUtc
    $rebuild = @($inputs | Where-Object { (Get-Item $_).LastWriteTimeUtc -gt $built }).Count -gt 0
  }
  if ($rebuild) {
    & (Join-Path $Root 'packaging\build-runtime.ps1')
    if ($LASTEXITCODE) { throw "build-tauri-windows: build-runtime.ps1 exited $LASTEXITCODE" }
  }
  if (-not (Test-Path $complete)) { throw "build-tauri-windows: $complete is missing after build-runtime.ps1" }

  $config = @('--config', 'src-tauri/tauri.bundle.conf.json')
  if (Get-SignSettings) {
    $runtimeFiles = @(Get-ChildItem build\runtime -Recurse -File -Include *.exe, *.dll, *.pyd | ForEach-Object FullName)
    Write-Host "build-tauri-windows: signing $($runtimeFiles.Count) runtime files"
    Invoke-Sign $runtimeFiles
    $signConfig = Join-Path $SignDir 'tauri.sign.conf.json'
    $shell = (Get-Process -Id $PID).Path
    $json = @{ bundle = @{ windows = @{ signCommand = @{
      cmd  = $shell
      args = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', (Join-Path $Root 'packaging\build-tauri-windows.ps1'), '-SignFile', '%1')
    } } } } | ConvertTo-Json -Depth 6
    [IO.File]::WriteAllText($signConfig, $json, (New-Object Text.UTF8Encoding $false))
    $config += @('--config', $signConfig)
  } else {
    Write-Host 'build-tauri-windows: unsigned build (PALLAGO_WIN_SIGN_ENDPOINT, PALLAGO_WIN_SIGN_ACCOUNT and PALLAGO_WIN_SIGN_PROFILE are not all set)'
  }

  if (-not (Test-Path desktop\ui\node_modules)) {
    Push-Location desktop\ui
    try { & npm ci; if ($LASTEXITCODE) { throw "build-tauri-windows: npm ci exited $LASTEXITCODE" } } finally { Pop-Location }
  }

  Push-Location desktop
  try {
    & node ui/node_modules/@tauri-apps/cli/tauri.js build --bundles nsis @config
    if ($LASTEXITCODE) { throw "build-tauri-windows: tauri build exited $LASTEXITCODE" }
  } finally { Pop-Location }

  $installers = @(Get-ChildItem desktop\target\release\bundle\nsis -Filter '*-setup.exe' -File)
  if ($installers.Count -ne 1) { throw "build-tauri-windows: expected one *-setup.exe, found $($installers.Count)" }
  $out = Join-Path $Root 'build\installers'
  New-Item -ItemType Directory -Force $out | Out-Null
  Remove-Item (Join-Path $out '*-setup.exe'), (Join-Path $out 'SHA256SUMS-windows.txt') -ErrorAction SilentlyContinue
  Copy-Item $installers[0].FullName $out
  $installer = Join-Path $out $installers[0].Name
  $hash = (Get-FileHash $installer -Algorithm SHA256).Hash.ToLower()
  [IO.File]::WriteAllText((Join-Path $out 'SHA256SUMS-windows.txt'), "$hash  $($installers[0].Name)`n")
  Write-Host $installer
} finally {
  Pop-Location
}
