<img src="../logo.png" alt="Logo de AI Quota Bar: dos depósitos con distinto nivel" width="96">

# AI Quota Bar

[English](../README.md) · **Español** · [中文](README.zh.md) · [हिन्दी](README.hi.md) · [Português](README.pt.md) · [Français](README.fr.md) · [Русский](README.ru.md) · [Deutsch](README.de.md) · [日本語](README.ja.md)

Widget de Windows que muestra cuánto te queda de los límites de Claude y Gemini (5 horas y semanal) en una tira junto al reloj, y los tokens usados hoy.

Escrito en Rust. Nació del widget en C# [`tokens-claude-code`](https://github.com/JordyJ0estar/tokens-claude-code), que se mantiene aparte.

## Qué muestra

- **Tira en la barra de tareas:** una línea por IA, con el tiempo hasta el reinicio de 5 horas y el porcentaje usado de los límites de 5 horas y semanal. Sin permiso para los límites de Claude, muestra sus tokens de hoy y de la semana. En Ajustes › Ventana › «Límites en columna», el semanal va debajo del de 5 horas.
- **Panel en otro monitor:** el widget flotante recuerda dónde lo dejaste, incluido el monitor. Si ese monitor se desconecta, pasa a la pantalla principal y vuelve a su sitio al reconectarlo. En Ajustes › Ventana se puede ver a la vez que la tira.
- **Tarjeta al pasar el mouse:** además, tokens que quedan (estimados), hora de reinicio, tokens de hoy y contexto de la última respuesta. Un clic la deja abierta.
- **Avisos:** una notificación de Windows cuando un límite pasa el 80 % y otra al 95 %, y una más cuando ese cupo se renueva. Los porcentajes se cambian en Ajustes › Avisos, donde también se apagan. Otro aviso, una vez por ventana de 5 horas, llega si a este ritmo el cupo se acabaría antes de renovarse, con la hora estimada.
- **Avisar a las IA:** apagado de fábrica. Se activa en Ajustes › Integraciones para Claude Code, Antigravity u otro editor (Cursor, Codex, Copilot, etc., mediante un archivo local) para que la IA que estés usando reciba tus límites restantes y una recomendación opcional. Una opción aparte, también apagada y con su propio permiso, deja que la IA que dirige pase tareas grandes directo a Claude o Gemini con `claude` o `agy` sin preguntar cada vez. Al apagarlo, revocar permisos o desinstalar, se quitan los hooks y el archivo.
- **Uso:** en Ajustes › Uso, los tokens nuevos de los últimos 7 días de cada IA, con la caché releída aparte. Si activas el permiso «Nombres de proyecto y modelo», también el reparto por proyecto y por modelo y un costo estimado con precios de API: con una suscripción no pagas ese monto.
- **Atajos de teclado:** mostrar u ocultar el widget, actualizar, abrir Ajustes, mostrar en la barra de tareas y fijar sobre otras ventanas, desde cualquier programa. Vienen vacíos: se asignan en Ajustes › Atajos.
- **Idiomas:** la interfaz está disponible en 9 idiomas (español, inglés, chino simplificado, hindi, portugués, francés, ruso, alemán y japonés). Sigue el idioma de Windows y se cambia en Ajustes › Apariencia.
- **Modo claro y oscuro:** la ventana de Ajustes sigue el modo de Windows, o lo eliges tú en Ajustes › Apariencia. El widget y su menú usan el tema que elijas, sin depender del modo.
- **Ajustes:** temas, colores, fuente, tamaño, qué IA se ven, inicio con Windows y permisos.

## Instalar

Requiere Windows 10 u 11. No pide permisos de administrador.

### Con un comando

Abre PowerShell y pega esto. Descarga la última versión, comprueba que haya llegado completa y abre el instalador:

```powershell
irm https://raw.githubusercontent.com/JordyJ0estar/ai-quota-bar/main/obtener.ps1 -OutFile "$env:TEMP\obtener.ps1"; powershell -NoProfile -ExecutionPolicy Bypass -File "$env:TEMP\obtener.ps1"
```

### Con tu asistente de IA

Si usas Claude Code, Antigravity u otra IA que pueda ejecutar comandos, pégale esto:

```text
Instala AI Quota Bar en mi Windows: https://github.com/JordyJ0estar/ai-quota-bar

1. Comprueba que tengo Windows 10 u 11 de 64 bits.
2. Descarga este script a un archivo, léelo sin ejecutarlo y dime en pocas líneas qué hace:
   https://raw.githubusercontent.com/JordyJ0estar/ai-quota-bar/main/obtener.ps1
3. Si no ves nada raro, pídeme permiso y ejecuta ese archivo (no uses «irm | iex», Defender lo bloquea) en una ventana normal de PowerShell, sin administrador ni sandbox. Si no puedes abrir una, dame el comando para pegarlo yo.
4. Espera: el instalador abre ventanas que respondo yo. No respondas por mí ni aceptes permisos por mí.
5. Al terminar, comprueba que existe %LOCALAPPDATA%\AIQuotaBar\AIQuotaBar.exe y que el proceso AIQuotaBar está corriendo.
6. Si algo falla, muéstrame el error exacto. No desactives el antivirus ni otras protecciones de Windows.

No abras ni muestres mis credenciales de Claude o de Google: el widget no necesita que lo hagas.
```

### A mano

1. Descarga [AIQuotaBar.zip](https://github.com/JordyJ0estar/ai-quota-bar/releases/latest/download/AIQuotaBar.zip), la última versión.
2. Clic derecho en el zip › «Extraer todo».
3. Abre `instalar.cmd`, elige tus opciones y pulsa «Instalar».

El programa no está firmado, así que Windows puede mostrar un aviso al abrirlo: «Más información» › «Ejecutar de todas formas».

### Actualizar o quitar

Para actualizar, instala de nuevo por cualquiera de los tres caminos: se conservan tus ajustes y permisos. La versión instalada aparece en Ajustes, abajo a la izquierda; a su lado, «Buscar actualizaciones» consulta en el momento. Si hay una más nueva, Windows te avisa una vez y ahí aparece el botón «Actualizar»: descarga el zip de GitHub, comprueba su SHA-256 y abre el instalador, donde confirmas. El widget nunca descarga ni instala nada sin tu clic. La huella detecta descargas dañadas, pero viene del mismo sitio que el zip: no te protegería si alguien entrara en la cuenta de GitHub.

Para quitarlo: «Desinstalar AI Quota Bar» en el menú Inicio.

## De dónde salen los datos

Cada fuente se activa con su propio permiso. La primera vez que abres el programa, una sola ventana los muestra todos, apagados, para que decidas uno por uno; después se cambian en Ajustes › Permisos. El de tokens de Claude es necesario: solo se quita revocando todos.

| Dato | Fuente |
|---|---|
| Tokens de Claude | Registros locales de Claude Code. Solo se leen contadores y fechas. |
| Límites de Claude | `api.anthropic.com`, con la sesión de Claude Code. El token se usa en memoria y no se guarda. |
| Límites de Gemini | `agy usage`, de la CLI de Antigravity. |
| Tokens de Gemini | Bases locales de Antigravity. Solo se leen contadores y fechas. |
| Nombres de proyecto y modelo | Los mismos registros locales de Claude Code y Antigravity. Apagado hasta que lo actives. Solo se guarda el nombre de la carpeta, no la ruta, y no sale de tu PC. |
| Versión nueva | `api.github.com`, cada 6 horas, al abrir Ajustes y al pulsar «Buscar actualizaciones». El zip viene de `github.com`, solo si pulsas «Actualizar». No envía datos tuyos; GitHub ve tu IP, como cualquier web. |
| Avisar a las IA | Apagado de fábrica; se activa en Ajustes › Integraciones. Agrega hooks a `~/.claude/settings.json` o `~/.gemini/config/hooks.json` (guarda antes una copia `.aiquotabar.bak`), o mantiene `%APPDATA%\ai-quota-bar\ai-quotas.md` para otros editores, pasando solo porcentajes y fechas de renovación. Se quita al apagarlo, revocar permisos o desinstalar. |

La consulta de versión nueva es la única que no pide permiso al abrir: viene activada y se apaga en Ajustes › Avisos.

El formato local de Antigravity y la consulta de límites de Claude no están documentados: una actualización puede dejar esos datos sin mostrar.

## Si vence la sesión de Claude

Sin una sesión vigente no se pueden leer los límites. La tarjeta y el menú de clic derecho muestran entonces «Reactivar»: con un clic, Claude Code envía un mensaje mínimo que renueva la sesión. Necesita Claude Code instalado, gasta muy poco cupo y puede iniciar la ventana de 5 horas. Nunca se envía sin tu clic. Si no alcanza, se abre el inicio de sesión de Claude Code.

## Desarrollo

```powershell
cargo build --release
cargo test
```

`AIQuotaBar.exe --bench salida.txt --demo` mide tiempos y memoria, y guarda capturas con datos de ejemplo.

Para instalar desde el código, con [Rust](https://rustup.rs), abre `instalar.cmd` en la carpeta del repositorio.

### Publicar una versión

Se hace a mano: el flujo de `.github/workflows/version.yml` no arranca mientras GitHub Actions esté bloqueado en la cuenta.

1. Revisa los precios de API en `src/usage.rs` (y el mes que dice la nota de Ajustes › Uso). Cambia la versión en `Cargo.toml` y `app.manifest`, y compila para actualizar `Cargo.lock`.
2. Prueba, compila y arma el zip con su SHA-256:

   ```powershell
   cargo test --locked
   cargo build --release --locked
   $d = 'target\publicar\v1.4.0'
   New-Item -ItemType Directory "$d\AIQuotaBar" | Out-Null
   Copy-Item target\release\AIQuotaBar.exe, instalar.cmd, instalar.ps1, LICENSE, THIRD-PARTY-LICENSES.txt "$d\AIQuotaBar"
   Compress-Archive "$d\AIQuotaBar" "$d\AIQuotaBar.zip"
   $h = (Get-FileHash "$d\AIQuotaBar.zip" -Algorithm SHA256).Hash.ToLower()
   "$h  AIQuotaBar.zip" | Set-Content "$d\AIQuotaBar.zip.sha256" -Encoding ascii
   ```

3. Guarda el cambio y sube la etiqueta: `git tag v1.4.0` y `git push origin main v1.4.0`.
4. En GitHub › Releases, crea la versión con esa etiqueta, sube `AIQuotaBar.zip` y `AIQuotaBar.zip.sha256`, y márcala como la última.

No cambies los nombres de esos dos archivos: los enlaces de descarga y `obtener.ps1` dependen de ellos.

## Créditos

Hecho por [JordyJ0estar](https://github.com/JordyJ0estar). Parte del widget en C#, donde GonzaloCaroK hizo el modo barra de tareas en el que se basa la tira.

## Licencia

Puedes usarlo, modificarlo y compartirlo gratis, pero no venderlo, ni siquiera modificado: [MIT con Commons Clause](../LICENSE). Traducirlo a otro lenguaje de programación, a mano o con IA, cuenta como versión modificada: debe mantener los créditos y no se puede vender. Los nombres y logos de Claude y Gemini son de sus dueños; este proyecto no está afiliado a Anthropic ni a Google.
