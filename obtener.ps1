# Descarga la ultima version de AI Quota Bar, comprueba su SHA-256 y abre el instalador.
# Uso y pasos: README.md, "Install". Se descarga a un archivo y se ejecuta: "irm ... | iex" lo bloquea Microsoft Defender.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue' # la barra de progreso hace muy lenta la descarga en 5.1
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor 3072 # TLS 1.2
$es = (Get-UICulture).TwoLetterISOLanguageName -eq 'es'
function T($s, $e) { if ($es) { $s } else { $e } }
$base = 'https://github.com/JordyJ0estar/ai-quota-bar/releases/latest/download'
$dir = Join-Path ([IO.Path]::GetTempPath()) ('AIQuotaBar-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory $dir | Out-Null
try {
  $zip = Join-Path $dir 'AIQuotaBar.zip'
  Write-Host (T 'Descargando AI Quota Bar...' 'Downloading AI Quota Bar...')
  Invoke-WebRequest "$base/AIQuotaBar.zip" -OutFile $zip -UseBasicParsing
  Invoke-WebRequest "$base/AIQuotaBar.zip.sha256" -OutFile "$zip.sha256" -UseBasicParsing
  $expected = ((Get-Content "$zip.sha256" -Raw).Trim() -split '\s+')[0]
  if ((Get-FileHash $zip -Algorithm SHA256).Hash -ne $expected) { throw (T 'La descarga no coincide con su SHA-256. No se instalo nada.' 'Download does not match its SHA-256. Nothing was installed.') }
  Expand-Archive $zip $dir
  Write-Host (T 'Abriendo el instalador: sigue en su ventana.' 'Opening the installer: continue in its window.')
  # El zip de la 1.1.0 no lleva la carpeta AIQuotaBar: se busca el instalador donde este.
  $setup = (Get-ChildItem $dir -Filter instalar.ps1 -Recurse | Select-Object -First 1).FullName
  if (-not $setup) { throw (T 'La descarga no trae el instalador.' 'The download has no installer.') }
  powershell.exe -NoProfile -ExecutionPolicy Bypass -File $setup
  if ($LASTEXITCODE -eq 2) {
    Write-Host (T 'Instalacion cancelada.' 'Installation canceled.')
  } elseif ($LASTEXITCODE -ne 0) {
    throw (T 'El instalador no termino bien.' 'The installer did not finish cleanly.')
  } else {
    Write-Host (T 'Listo.' 'Done.')
  }
} finally {
  Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue
}
