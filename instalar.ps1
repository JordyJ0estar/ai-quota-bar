# Instala AI Quota Bar para el usuario actual, sin permisos de administrador:
# usa AIQuotaBar.exe junto al script o compila con Cargo, copia a %LOCALAPPDATA% y crea los accesos. -Desinstalar lo quita.
param([switch]$Desinstalar)
Add-Type -AssemblyName System.Windows.Forms

$name = 'AI Quota Bar'
$dest = Join-Path $env:LOCALAPPDATA 'AIQuotaBar'
$exe = Join-Path $dest 'AIQuotaBar.exe'
$programs = [Environment]::GetFolderPath('Programs')
$links = @{
  app = Join-Path $programs "$name.lnk"
  uninstall = Join-Path $programs "Desinstalar $name.lnk"
  desktop = Join-Path ([Environment]::GetFolderPath('Desktop')) "$name.lnk"
}
$owner = New-Object Windows.Forms.Form -Property @{ TopMost = $true }
function Ask($text) { [Windows.Forms.MessageBox]::Show($owner, $text, $name, 'YesNo', 'Question') -eq 'Yes' }
function Say($text, $icon = 'Information') { [void][Windows.Forms.MessageBox]::Show($owner, $text, $name, 'OK', $icon) }

# Cierra AIQuotaBar (si se indica una carpeta, solo el que corre desde ahí) para compilar o reemplazar el exe.
function Stop-Widget($under = $null) {
  $prefix = if ($under) { [IO.Path]::GetFullPath($under).TrimEnd('\') + '\' } else { $null }
  Get-Process AIQuotaBar -ErrorAction SilentlyContinue | ForEach-Object {
    if ($prefix) {
      $p = try { $_.Path } catch { $null }
      if (-not $p -or -not [IO.Path]::GetFullPath($p).StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase)) { return }
    }
    try { $_.Kill(); [void]$_.WaitForExit(5000) } catch {}
  }
}
function New-Link($path, $target, $arguments = '', $workdir = $dest) {
  $l = (New-Object -ComObject WScript.Shell).CreateShortcut($path)
  $l.TargetPath = $target
  $l.Arguments = $arguments
  $l.WorkingDirectory = $workdir
  $l.IconLocation = "$exe,0"
  $l.Description = $name
  $l.Save()
}
# El propio widget registra el inicio y su aprobación en Aplicaciones de inicio de Windows.
function Set-AutoStart($mode) {
  try {
    $p = Start-Process $exe "--inicio $mode" -Wait -PassThru
    if ($p.ExitCode -ne 0) {
      Say "No se pudo actualizar el inicio automático con Windows (código $($p.ExitCode))." 'Warning'
    }
  } catch {
    Say 'No se pudo actualizar el inicio automático con Windows.' 'Warning'
  }
}

if ($Desinstalar) {
  if (-not (Ask "¿Desinstalar $name? Se borran el programa, sus accesos y el inicio con Windows.")) { exit }
  Stop-Widget
  if (Test-Path $exe) { Set-AutoStart 'no' }
  $links.Values | Remove-Item -Force -ErrorAction SilentlyContinue
  # Sale de $dest antes de borrarlo para que el propio proceso de PowerShell no bloquee la carpeta.
  $tmp = [IO.Path]::GetTempPath()
  Set-Location $tmp
  [Environment]::CurrentDirectory = $tmp
  $left = @()
  if (Test-Path $dest) {
    Remove-Item -Recurse -Force $dest -ErrorAction SilentlyContinue
    if (Test-Path $dest) { $left += $dest }
  }
  $conf = Join-Path $env:APPDATA 'ai-quota-bar'
  if ((Test-Path $conf) -and (Ask "¿Borrar también tus permisos y ajustes guardados?`n$conf")) {
    Remove-Item -Recurse -Force $conf -ErrorAction SilentlyContinue
    if (Test-Path $conf) { $left += $conf }
  }
  if ($left.Count -gt 0) {
    Say "$name se desinstaló, pero no se pudo borrar:`n$($left -join "`n")" 'Warning'
  } else {
    Say "$name se desinstaló."
  }
  exit
}

# Prepara el exe nuevo antes de cerrar el instalado para no romperlo si falla la compilación.
$localExe = Join-Path $PSScriptRoot 'AIQuotaBar.exe'
$cargo = if (Test-Path (Join-Path $PSScriptRoot 'Cargo.toml')) { Get-Command cargo -ErrorAction SilentlyContinue }
if (Test-Path $localExe) {
  $src = $localExe
} elseif ($cargo) {
  Say 'Se va a compilar el programa. Tarda cerca de un minuto; al terminar aparecerá otra ventana.'
  Stop-Widget $PSScriptRoot
  # Con & y no con Start-Process: cargo.exe es un enlace a rustup.exe y Start-Process ejecutaría «rustup build».
  # Desde la carpeta del repo: cargo busca ahí .cargo\config.toml, que incrusta el runtime de C.
  Push-Location $PSScriptRoot
  & $cargo.Source build --release --target-dir target
  $built = $LASTEXITCODE -eq 0
  Pop-Location
  $src = Join-Path $PSScriptRoot 'target\release\AIQuotaBar.exe'
  if (-not $built -or -not (Test-Path $src)) {
    Say 'No se pudo compilar AI Quota Bar con Cargo.' 'Error'
    exit 1
  }
} else {
  Say 'Falta AIQuotaBar.exe junto al instalador, o Rust para compilarlo.' 'Error'
  exit 1
}

Stop-Widget
try {
  New-Item -ItemType Directory -Force $dest -ErrorAction Stop | Out-Null
  $destScript = Join-Path $dest 'instalar.ps1'
  if ([IO.Path]::GetFullPath($src) -ne [IO.Path]::GetFullPath($exe)) {
    Copy-Item $src $exe -Force -ErrorAction Stop
  }
  if ([IO.Path]::GetFullPath($PSCommandPath) -ne [IO.Path]::GetFullPath($destScript)) {
    Copy-Item $PSCommandPath $destScript -Force -ErrorAction Stop
  }
} catch {
  Say "No se pudieron copiar los archivos a $dest.`n$($_.Exception.Message)" 'Error'
  if (Test-Path $exe) { Start-Process $exe }
  exit 1
}

New-Link $links.app $exe
New-Link $links.uninstall (Join-Path $env:WINDIR 'System32\WindowsPowerShell\v1.0\powershell.exe') "-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File `"$dest\instalar.ps1`" -Desinstalar" $env:LOCALAPPDATA
if (Ask '¿Crear un acceso directo en el escritorio?') { New-Link $links.desktop $exe } else { Remove-Item $links.desktop -Force -ErrorAction SilentlyContinue }
$atLogin = if (Ask '¿Abrir el widget automáticamente al iniciar sesión en Windows?') { 'si' } else { 'no' }
Set-AutoStart $atLogin
Say "Listo. Encuentra «$name» en el menú Inicio (también puedes anclarlo a la barra de tareas).`n`nPara desinstalar: «Desinstalar $name» en el menú Inicio."
Start-Process $exe
