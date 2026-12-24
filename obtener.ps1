# Descarga la ultima version de AI Quota Bar, comprueba su SHA-256 y abre el instalador.
# Uso y pasos: README.md, "Instalar". Se descarga a un archivo y se ejecuta: "irm ... | iex" lo bloquea Microsoft Defender.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue' # la barra de progreso hace muy lenta la descarga en 5.1
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor 3072 # TLS 1.2
$base = 'https://github.com/JordyJ0estar/ai-quota-bar/releases/latest/download'
$dir = Join-Path ([IO.Path]::GetTempPath()) ('AIQuotaBar-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory $dir | Out-Null
try {
  $zip = Join-Path $dir 'AIQuotaBar.zip'
  Write-Host 'Descargando AI Quota Bar...'
  Invoke-WebRequest "$base/AIQuotaBar.zip" -OutFile $zip -UseBasicParsing
  Invoke-WebRequest "$base/AIQuotaBar.zip.sha256" -OutFile "$zip.sha256" -UseBasicParsing
  $expected = ((Get-Content "$zip.sha256" -Raw).Trim() -split '\s+')[0]
  if ((Get-FileHash $zip -Algorithm SHA256).Hash -ne $expected) { throw 'La descarga no coincide con su SHA-256. No se instalo nada.' }
  Expand-Archive $zip $dir
  Write-Host 'Abriendo el instalador: responde sus ventanas.'
  powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $dir 'AIQuotaBar\instalar.ps1')
  if ($LASTEXITCODE -ne 0) { throw 'El instalador no termino bien.' }
  Write-Host 'Listo.'
} finally {
  Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue
}
