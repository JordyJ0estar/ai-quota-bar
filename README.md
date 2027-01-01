<img src="logo.png" alt="AI Quota Bar logo: two gauges at different levels" width="96">

# AI Quota Bar

**English** · [Español](docs/README.es.md) · [中文](docs/README.zh.md) · [हिन्दी](docs/README.hi.md) · [Português](docs/README.pt.md) · [Français](docs/README.fr.md) · [Русский](docs/README.ru.md) · [Deutsch](docs/README.de.md) · [日本語](docs/README.ja.md)

Windows widget that shows how much of your Claude and Gemini limits (5-hour and weekly) you have left in a strip next to the clock, plus tokens used today.

Written in Rust. Started from the C# widget [`tokens-claude-code`](https://github.com/JordyJ0estar/tokens-claude-code), which is maintained separately.

## What it shows

- **Taskbar strip:** one line per AI, with the time until the 5-hour reset and the percentage used of the 5-hour and weekly limits. Without permission for Claude limits, it shows today's and this week's tokens instead. Settings › Window › "Stacked limits" puts the weekly limit below the 5-hour one.
- **Panel on another monitor:** the floating widget remembers where you left it, including which monitor. If that monitor is disconnected, it moves to the main screen and returns when reconnected. In Settings › Window you can keep it visible alongside the strip.
- **Card on hover:** also shows estimated tokens left, reset time, tokens used today, and context of the last reply. Click to keep it open.
- **Alerts:** a Windows notification when a limit passes 80% and another at 95%, plus one more when that quota renews. Percentages can be changed or turned off in Settings › Alerts. Another alert, once per 5-hour window, arrives if at the current pace the quota would run out before it renews, with the estimated time.
- **Tell your AIs:** off by default. Turn it on in Settings › Integrations for Claude Code, Antigravity, or another editor (Cursor, Codex, Copilot, etc., via a local file) so whichever AI you are using receives your remaining limits and an optional recommendation. A separate off-by-default option with its own permission lets the AI you are using hand big tasks directly to Claude or Gemini via `claude` or `agy` without asking each time. Turning it off, revoking permissions, or uninstalling removes hooks and the file.
- **Usage:** in Settings › Usage, each AI's new tokens for the last 7 days, with re-read cache shown apart. If you turn on the "Project and model names" permission, also the breakdown by project and by model and an estimated cost at API prices: with a subscription you do not pay that amount.
- **Keyboard shortcuts:** show or hide the widget, refresh, open Settings, show on taskbar, and pin on top of other windows from any app. They start empty and are assigned in Settings › Shortcuts.
- **Languages:** the interface is available in 9 languages (Spanish, English, Simplified Chinese, Hindi, Portuguese, French, Russian, German, and Japanese). It follows your Windows language and can be changed in Settings › Appearance.
- **Light and dark mode:** the Settings window follows the Windows mode, or you pick one in Settings › Appearance. The widget and its menu use the theme you choose, whatever the mode.
- **Settings:** themes, colors, font, size, visible AIs, Windows startup, and permissions.

## Install

Requires Windows 10 or 11. Does not require administrator privileges.

### With one command

Open PowerShell and paste this. It downloads the latest release, checks that the download is intact, and opens the installer:

```powershell
irm https://raw.githubusercontent.com/JordyJ0estar/ai-quota-bar/main/obtener.ps1 -OutFile "$env:TEMP\obtener.ps1"; powershell -NoProfile -ExecutionPolicy Bypass -File "$env:TEMP\obtener.ps1"
```

### With your AI assistant

If you use Claude Code, Antigravity, or another AI that can run commands, paste this:

```text
Install AI Quota Bar on my Windows PC: https://github.com/JordyJ0estar/ai-quota-bar

1. Check that I have 64-bit Windows 10 or 11.
2. Download this script to a file, read it without running it, and tell me in a few lines what it does:
   https://raw.githubusercontent.com/JordyJ0estar/ai-quota-bar/main/obtener.ps1
3. If nothing looks off, ask my permission and run that file (do not use "irm | iex", Defender blocks it) in a normal PowerShell window, without administrator privileges or a sandbox. If you cannot open one, give me the command so I can paste it myself.
4. Wait: the installer opens dialogs that I answer myself. Do not answer or accept permissions on my behalf.
5. When done, check that %LOCALAPPDATA%\AIQuotaBar\AIQuotaBar.exe exists and that the AIQuotaBar process is running.
6. If something fails, show me the exact error. Do not disable antivirus or other Windows protections.

Do not open or display my Claude or Google credentials: the widget does not need you to.
```

### Manually

1. Download [AIQuotaBar.zip](https://github.com/JordyJ0estar/ai-quota-bar/releases/latest/download/AIQuotaBar.zip), the latest release.
2. Right-click the zip › "Extract All".
3. Open `instalar.cmd`, choose your options and click "Install".

The app is unsigned, so Windows may show a warning when you open it: "More info" › "Run anyway".

### Update or uninstall

To update, install again using any of the three methods: your settings and permissions are kept. The installed version appears at the bottom left of Settings; next to it, "Check for updates" asks right away. When there is a newer one, Windows notifies you once and an "Update" button appears there: it downloads the zip from GitHub, checks its SHA-256 and opens the installer, where you confirm. The widget never downloads or installs anything without your click. The checksum catches damaged downloads, but it comes from the same place as the zip: it would not protect you if the GitHub account were compromised.

To uninstall: "Uninstall AI Quota Bar" in the Start menu.

## Where the data comes from

Each source is enabled with its own permission. The first time you open the app, a single window shows them all, switched off, so you decide one by one; later you change them in Settings › Permissions. The Claude tokens permission is required and can only be removed by revoking all permissions.

| Data | Source |
|---|---|
| Claude tokens | Local Claude Code logs. Only counters and timestamps are read. |
| Claude limits | `api.anthropic.com`, using the Claude Code session. The token is used in memory and is not saved. |
| Gemini limits | `agy usage`, from the Antigravity CLI. |
| Gemini tokens | Local Antigravity databases. Only counters and timestamps are read. |
| Project and model names | The same local Claude Code and Antigravity logs. Off until you turn it on. Only the folder name is kept, not the path, and it never leaves your PC. |
| New version | `api.github.com`, every 6 hours, when you open Settings and when you press "Check for updates". The zip comes from `github.com`, only if you press "Update". Sends no data of yours; GitHub sees your IP, like any website. |
| Tell your AIs | Off by default; turned on in Settings › Integrations. Adds hooks to `~/.claude/settings.json` or `~/.gemini/config/hooks.json` (saving a `.aiquotabar.bak` copy first), or maintains `%APPDATA%\ai-quota-bar\ai-quotas.md` for other editors, passing only limit percentages and reset times. Removed when turned off, when revoking permissions, or on uninstall. |

The new-version check is the only one that does not ask for permission on launch: it is on by default and can be turned off in Settings › Alerts.

Antigravity's local format and the Claude limits query are undocumented: an update could stop that data from showing.

## If your Claude session expires

Without an active session, limits cannot be read. The card and right-click menu then show "Reconnect": with one click, Claude Code sends a minimal message that renews the session. It requires Claude Code installed, uses very little quota, and may start the 5-hour window. It is never sent without your click. If that is not enough, Claude Code sign-in opens.

## Development

```powershell
cargo build --release
cargo test
```

`AIQuotaBar.exe --bench salida.txt --demo` measures timing and memory, and saves screenshots with sample data.

To install from source, with [Rust](https://rustup.rs) installed, open `instalar.cmd` in the repository folder.

### Publishing a release

Done manually: the `.github/workflows/version.yml` workflow does not run while GitHub Actions is blocked on the account.

1. Update the version in `Cargo.toml` and `app.manifest`, then build to update `Cargo.lock`.
2. Test, build, and package the zip with its SHA-256 checksum:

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

3. Commit the change and push the tag: `git tag v1.4.0` and `git push origin main v1.4.0`.
4. In GitHub › Releases, create the release with that tag, upload `AIQuotaBar.zip` and `AIQuotaBar.zip.sha256`, and mark it as the latest release.

Do not rename those two files: the download links and `obtener.ps1` depend on their names.

## Credits

Made by [JordyJ0estar](https://github.com/JordyJ0estar). Based on the C# widget, where GonzaloCaroK created the taskbar mode that the strip is built on.

## License

Free to use, modify and share, but not to sell, modified or not: [MIT with Commons Clause](LICENSE). Porting it to another programming language, by hand or with AI, counts as a modified version: it must keep the credits and cannot be sold. The Claude and Gemini names and logos belong to their owners; this project is not affiliated with Anthropic or Google.
