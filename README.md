# AI Quota Bar

Widget de Windows que muestra cuánto te queda de los límites de Claude y Gemini (5 horas y semanal) en una tira junto al reloj, y los tokens usados hoy.

Escrito en Rust. Es un MVP: parte del widget en C# [`tokens-claude-code`](https://github.com/JordyJ0estar/tokens-claude-code), que se mantiene aparte.

## Qué muestra

- **Tira en la barra de tareas:** una línea por IA, con el tiempo hasta el reinicio de 5 horas y el porcentaje usado de los límites de 5 horas y semanal. Sin permiso para los límites de Claude, muestra sus tokens de hoy y de la semana.
- **Tarjeta al pasar el mouse:** además, tokens que quedan (estimados), hora de reinicio, tokens de hoy y contexto de la última respuesta. Un clic la deja abierta.
- **Ajustes:** temas, colores, fuente, tamaño, qué IA se ven, inicio con Windows y permisos.

## Instalar

Requiere Windows 10 u 11. No pide permisos de administrador.

- **Con el programa ya compilado:** deja `AIQuotaBar.exe`, `instalar.cmd` e `instalar.ps1` en la misma carpeta y abre `instalar.cmd`.
- **Desde el código:** con [Rust](https://rustup.rs) instalado, abre `instalar.cmd` en la carpeta del repositorio.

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

## Desarrollo

```powershell
cargo build --release
cargo test
```

`AIQuotaBar.exe --bench salida.txt --demo` mide tiempos y memoria, y guarda capturas con datos de ejemplo.
