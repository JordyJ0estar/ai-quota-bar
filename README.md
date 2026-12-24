# AI Quota Bar

Widget de Windows que muestra cuánto te queda de los límites de Claude y Gemini (5 horas y semanal) en una tira junto al reloj, y los tokens usados hoy.

Escrito en Rust. Es un MVP: parte del widget en C# [`tokens-claude-code`](https://github.com/JordyJ0estar/tokens-claude-code), que se mantiene aparte.

## Qué muestra

- **Tira en la barra de tareas:** una línea por IA, con el tiempo hasta el reinicio de 5 horas y el porcentaje usado de los límites de 5 horas y semanal. Sin permiso para los límites de Claude, muestra sus tokens de hoy y de la semana.
- **Tarjeta al pasar el mouse:** además, tokens que quedan (estimados), hora de reinicio, tokens de hoy y contexto de la última respuesta. Un clic la deja abierta.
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
3. Abre `instalar.cmd` y responde las preguntas.

El programa no está firmado, así que Windows puede mostrar un aviso al abrirlo: «Más información» › «Ejecutar de todas formas».

### Actualizar o quitar

Para actualizar, instala de nuevo por cualquiera de los tres caminos: se conservan tus ajustes y permisos. La versión instalada aparece en Ajustes, abajo a la izquierda.

Para quitarlo: «Desinstalar AI Quota Bar» en el menú Inicio.

## De dónde salen los datos

Cada fuente se activa con un permiso, que se pide al abrir y se cambia en Ajustes › Permisos. El de tokens de Claude es necesario: solo se quita revocando todos.

| Dato | Fuente |
|---|---|
| Tokens de Claude | Registros locales de Claude Code. Solo se leen contadores y fechas. |
| Límites de Claude | `api.anthropic.com`, con la sesión de Claude Code. El token se usa en memoria y no se guarda. |
| Límites de Gemini | `agy usage`, de la CLI de Antigravity. |
| Tokens de Gemini | Bases locales de Antigravity. Solo se leen contadores y fechas. |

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

Para publicar una versión: cambia `version` en `Cargo.toml`, compila para actualizar `Cargo.lock`, guarda el cambio y sube la etiqueta. GitHub la prueba, la compila y la publica en Releases.

```powershell
git tag v0.1.0
git push origin v0.1.0
```

## Créditos

Hecho por [JordyJ0estar](https://github.com/JordyJ0estar). Parte del widget en C#, donde GonzaloCaroK hizo el modo barra de tareas en el que se basa la tira.
