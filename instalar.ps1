<#
Lanzador de instalación y desinstalación de AI Quota Bar (sin Forms ni ventanas propias):
usa AIQuotaBar.exe junto al script, compila con Cargo si está en el repo o delega al instalado al desinstalar.
#>
param([switch]$Desinstalar)

$es = (Get-UICulture).TwoLetterISOLanguageName -eq 'es'
function T($s, $e) { if ($es) { $s } else { $e } }

$dest = Join-Path $env:LOCALAPPDATA 'AIQuotaBar'
$installedScript = Join-Path $dest 'instalar.ps1'
$localExe = Join-Path $PSScriptRoot 'AIQuotaBar.exe'

# Cierra solo los AIQuotaBar.exe que corran bajo la carpeta indicada para poder compilar.
function Stop-Widget($under) {
  $prefix = [IO.Path]::GetFullPath($under).TrimEnd('\') + '\'
  Get-Process AIQuotaBar -ErrorAction SilentlyContinue | ForEach-Object {
    $p = try { $_.Path } catch { $null }
    if (-not $p -or -not [IO.Path]::GetFullPath($p).StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase)) { return }
    try { $_.Kill(); [void]$_.WaitForExit(5000) } catch {}
  }
}

# Sale de $dest antes de lanzar un hijo para no bloquear el borrado de esa carpeta.
function Leave-Dest {
  $tmp = [IO.Path]::GetTempPath()
  $destPrefix = [IO.Path]::GetFullPath($dest).TrimEnd('\') + '\'
  $curDir = [IO.Path]::GetFullPath((Get-Location).Path).TrimEnd('\') + '\'
  if ($curDir.StartsWith($destPrefix, [StringComparison]::OrdinalIgnoreCase)) {
    Set-Location $tmp
    [Environment]::CurrentDirectory = $tmp
  }
  return $tmp
}

# Lanza un proceso fuera de $dest y espera solo a ese proceso (no a hijos como el widget).
function Run-Wait($filePath, $argList) {
  $tmp = Leave-Dest
  try {
    $p = Start-Process -FilePath $filePath -ArgumentList $argList -WorkingDirectory $tmp -PassThru -ErrorAction Stop
  } catch {
    Write-Host $_.Exception.Message
    exit 1
  }
  if (-not $p) {
    exit 1
  }
  $null = $p.Handle
  $p.WaitForExit()
  if ($null -eq $p.ExitCode) {
    exit 1
  }
  exit $p.ExitCode
}

function Run-Setup($exePath, $arg) {
  Run-Wait $exePath $arg
}

if ($Desinstalar) {
  if (Test-Path $localExe) {
    Run-Setup $localExe '--desinstalar'
  }
  $sameScript = [IO.Path]::GetFullPath($PSCommandPath).Equals(
    [IO.Path]::GetFullPath($installedScript),
    [StringComparison]::OrdinalIgnoreCase
  )
  if ($sameScript -or -not (Test-Path $installedScript)) {
    Write-Host (T 'AI Quota Bar no está instalado.' 'AI Quota Bar is not installed.')
    exit 1
  }
  $psExe = Join-Path $env:WINDIR 'System32\WindowsPowerShell\v1.0\powershell.exe'
  Run-Wait $psExe @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$installedScript`"", '-Desinstalar')
}

if (Test-Path $localExe) {
  Run-Setup $localExe '--instalar'
}

$cargo = if (Test-Path (Join-Path $PSScriptRoot 'Cargo.toml')) { Get-Command cargo -ErrorAction SilentlyContinue }
if ($cargo) {
  Write-Host (T 'Compilando AI Quota Bar…' 'Building AI Quota Bar…')
  Stop-Widget $PSScriptRoot
  # Con & y no con Start-Process: cargo.exe es un enlace a rustup.exe y Start-Process ejecutaría «rustup build».
  # Desde la carpeta del repo: cargo busca ahí .cargo\config.toml, que incrusta el runtime de C.
  Push-Location $PSScriptRoot
  & $cargo.Source build --release --target-dir target
  $built = $LASTEXITCODE -eq 0
  Pop-Location
  $src = Join-Path $PSScriptRoot 'target\release\AIQuotaBar.exe'
  if (-not $built -or -not (Test-Path $src)) {
    Write-Host (T 'No se pudo compilar AI Quota Bar con Cargo.' 'Could not build AI Quota Bar with Cargo.')
    exit 1
  }
  Run-Setup $src '--instalar'
}

Write-Host (T 'Falta AIQuotaBar.exe junto al instalador, o Rust para compilarlo.' 'AIQuotaBar.exe is missing next to the installer, and Rust is not installed to build it.')
exit 1
