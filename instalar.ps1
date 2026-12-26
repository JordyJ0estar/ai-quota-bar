# Instala AI Quota Bar para el usuario actual, sin permisos de administrador:
# usa AIQuotaBar.exe junto al script o compila con Cargo, copia a %LOCALAPPDATA% y crea los accesos. -Desinstalar lo quita.
param([switch]$Desinstalar)
Add-Type -AssemblyName System.Windows.Forms

$uiLang = (Get-UICulture).TwoLetterISOLanguageName
$es = $uiLang -eq 'es'
function T($s, $e) { if ($es) { $s } else { $e } }

$name = 'AI Quota Bar'
$dest = Join-Path $env:LOCALAPPDATA 'AIQuotaBar'
$exe = Join-Path $dest 'AIQuotaBar.exe'
$programs = [Environment]::GetFolderPath('Programs')
$appDesc = T 'Límites de uso de IA: Claude y Gemini' 'AI usage limits: Claude and Gemini'
$startMenuNames = @{
  es = "$name (cupo de IA)"
  pt = "$name (cota de IA)"
  fr = "$name (quota IA)"
  de = "$name (KI-Kontingent)"
  ru = "$name (квота ИИ)"
  zh = "$name (AI 配额)"
  ja = "$name (AI 使用枠)"
  hi = "$name (AI कोटा)"
}
$appLinkName = if ($startMenuNames.ContainsKey($uiLang)) { $startMenuNames[$uiLang] } else { $name }
$startMenuVariants = @(
  (Join-Path $programs "$name.lnk"),
  (Join-Path $programs "Desinstalar $name.lnk"),
  (Join-Path $programs "Uninstall $name.lnk")
) + ($startMenuNames.Values | ForEach-Object { Join-Path $programs "$_.lnk" })
$links = @{
  app = Join-Path $programs "$appLinkName.lnk"
  uninstall = Join-Path $programs (T "Desinstalar $name.lnk" "Uninstall $name.lnk")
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
# WScript.Shell no guarda nombres fuera de la página ANSI del sistema (ruso, chino, hindi…): guarda con nombre temporal y renombra.
function New-Link($path, $target, $arguments = '', $workdir = $dest) {
  $tmpLink = Join-Path (Split-Path $path) 'AIQuotaBar-tmp.lnk'
  $l = (New-Object -ComObject WScript.Shell).CreateShortcut($tmpLink)
  $l.TargetPath = $target
  $l.Arguments = $arguments
  $l.WorkingDirectory = $workdir
  $l.IconLocation = "$exe,0"
  $l.Description = $appDesc
  $l.Save()
  Move-Item -LiteralPath $tmpLink -Destination $path -Force
}
# El propio widget registra el inicio y su aprobación en Aplicaciones de inicio de Windows.
function Set-AutoStart($mode) {
  try {
    $p = Start-Process $exe "--inicio $mode" -Wait -PassThru
    if ($p.ExitCode -ne 0) {
      Say (T "No se pudo actualizar el inicio automático con Windows (código $($p.ExitCode))." "Could not update Windows startup (code $($p.ExitCode)).") 'Warning'
    }
  } catch {
    Say (T 'No se pudo actualizar el inicio automático con Windows.' 'Could not update Windows startup.') 'Warning'
  }
}

if ($Desinstalar) {
  if (-not (Ask (T "¿Desinstalar ${name}? Se borran el programa, sus accesos y el inicio con Windows." "Uninstall ${name}? This removes the app, its shortcuts, and Windows startup."))) { exit }
  Stop-Widget
  if (Test-Path $exe) { Set-AutoStart 'no' }
  ($startMenuVariants + $links.desktop) | Remove-Item -Force -ErrorAction SilentlyContinue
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
  if ((Test-Path $conf) -and (Ask (T "¿Borrar también tus permisos y ajustes guardados?`n$conf" "Also delete your saved permissions and settings?`n$conf"))) {
    Remove-Item -Recurse -Force $conf -ErrorAction SilentlyContinue
    if (Test-Path $conf) { $left += $conf }
  }
  if ($left.Count -gt 0) {
    Say (T "$name se desinstaló, pero no se pudo borrar:`n$($left -join "`n")" "$name was uninstalled, but could not remove:`n$($left -join "`n")") 'Warning'
  } else {
    Say (T "$name se desinstaló." "$name was uninstalled.")
  }
  exit
}

# Prepara el exe nuevo antes de cerrar el instalado para no romperlo si falla la compilación.
$localExe = Join-Path $PSScriptRoot 'AIQuotaBar.exe'
$cargo = if (Test-Path (Join-Path $PSScriptRoot 'Cargo.toml')) { Get-Command cargo -ErrorAction SilentlyContinue }
if (Test-Path $localExe) {
  $src = $localExe
} elseif ($cargo) {
  Say (T 'Se va a compilar el programa. Tarda cerca de un minuto; al terminar aparecerá otra ventana.' 'Building the app. This takes about a minute; another window will appear when done.')
  Stop-Widget $PSScriptRoot
  # Con & y no con Start-Process: cargo.exe es un enlace a rustup.exe y Start-Process ejecutaría «rustup build».
  # Desde la carpeta del repo: cargo busca ahí .cargo\config.toml, que incrusta el runtime de C.
  Push-Location $PSScriptRoot
  & $cargo.Source build --release --target-dir target
  $built = $LASTEXITCODE -eq 0
  Pop-Location
  $src = Join-Path $PSScriptRoot 'target\release\AIQuotaBar.exe'
  if (-not $built -or -not (Test-Path $src)) {
    Say (T 'No se pudo compilar AI Quota Bar con Cargo.' 'Could not build AI Quota Bar with Cargo.') 'Error'
    exit 1
  }
} else {
  Say (T 'Falta AIQuotaBar.exe junto al instalador, o Rust para compilarlo.' 'AIQuotaBar.exe is missing next to the installer, and Rust is not installed to build it.') 'Error'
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
  Say (T "No se pudieron copiar los archivos a $dest.`n$($_.Exception.Message)" "Could not copy files to $dest.`n$($_.Exception.Message)") 'Error'
  if (Test-Path $exe) { Start-Process $exe }
  exit 1
}

$startMenuVariants | Remove-Item -Force -ErrorAction SilentlyContinue
New-Link $links.app $exe
New-Link $links.uninstall (Join-Path $env:WINDIR 'System32\WindowsPowerShell\v1.0\powershell.exe') "-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File `"$dest\instalar.ps1`" -Desinstalar" $env:LOCALAPPDATA
if (Ask (T '¿Crear un acceso directo en el escritorio?' 'Create a desktop shortcut?')) { New-Link $links.desktop $exe } else { Remove-Item $links.desktop -Force -ErrorAction SilentlyContinue }
$atLogin = if (Ask (T '¿Abrir el widget automáticamente al iniciar sesión en Windows?' 'Start the widget automatically when signing in to Windows?')) { 'si' } else { 'no' }
Set-AutoStart $atLogin
Say (T "Listo. Encuentra «$name» en el menú Inicio (también puedes anclarlo a la barra de tareas).`n`nPara desinstalar: «Desinstalar $name» en el menú Inicio." "Done. Find `"$name`" in the Start menu (you can also pin it to the taskbar).`n`nTo uninstall: `"Uninstall $name`" in the Start menu.")
Start-Process $exe
