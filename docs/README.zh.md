<img src="../logo.png" alt="AI Quota Bar 图标：两个水位不同的量表" width="96">

# AI Quota Bar

[English](../README.md) · [Español](README.es.md) · **中文** · [हिन्दी](README.hi.md) · [Português](README.pt.md) · [Français](README.fr.md) · [Русский](README.ru.md) · [Deutsch](README.de.md) · [日本語](README.ja.md)

Windows 小组件，在任务栏时钟旁的状态条中显示 Claude 和 Gemini 的剩余限额（5 小时和每周），以及今日已用的 Token 数。

使用 Rust 编写，源自独立维护的 C# 小组件 [`tokens-claude-code`](https://github.com/JordyJ0estar/tokens-claude-code)。

## 显示内容

- **任务栏状态条：** 每个 AI 占一行，显示距离 5 小时重置的剩余时间，以及 5 小时和每周限额的已用百分比。如果没有授予 Claude 限额权限，则显示 Claude 今日和本周的 Token 用量。
- **跨显示器面板：** 悬浮小组件会记住放置的位置，包括所在的显示器。如果该显示器断开，它会移到主屏幕，重新连接后再回到原位。在 设置 › 窗口 中可以设置与状态条同时显示。
- **悬停卡片：** 额外显示估算的剩余 Token、重置时间、今日 Token 用量以及上次回复的上下文。点击可保持打开。
- **提醒：** 限额超过 80% 和 95% 时各发送一条 Windows 通知，该额度恢复时再通知一次。触发百分比可在 设置 › 提醒 中修改，也可在此关闭提醒。如果按当前速度额度会在恢复前用完，每个 5 小时窗口还会提醒一次，并给出预计时间。
- **通知你的 AI：** 默认关闭。可在 设置 › 集成 中为 Claude Code、Antigravity 或其他编辑器（Cursor、Codex、Copilot 等通过本地文件）开启，使你正在使用的 AI 获得剩余限额与可选建议。另有一项默认关闭、需单独授权的选项，可让你正在使用的 AI 无需每次询问就通过 `claude` 或 `agy` 直接把大任务转交给 Claude 或 Gemini。关闭、撤销权限或卸载时会移除 hook 与文件。
- **用量：** 在 设置 › 用量 中查看每个 AI 近 7 天的新 token 数量，重复读取的缓存单独显示。开启“项目和模型名称”权限后，还会显示按项目和按模型的明细，以及按 API 价格估算的费用：使用订阅时你并不支付这笔金额。
- **快捷键：** 在任意程序中显示或隐藏小组件、刷新、打开设置、在任务栏显示以及置顶于其他窗口上方。默认为空，可在 设置 › 快捷键 中分配。
- **语言：** 界面支持 9 种语言（西班牙语、英语、简体中文、印地语、葡萄牙语、法语、俄语、德语和日语）。默认跟随 Windows 语言，可在 设置 › 外观 中更改。
- **浅色和深色模式：** 设置窗口会跟随 Windows 的模式，也可以在 设置 › 外观 中自行选择。小组件及其菜单使用你选择的主题，不受模式影响。
- **设置：** 主题、颜色、字体、大小、显示的 AI、随 Windows 启动以及权限。

## 安装

需要 Windows 10 或 11，不需要管理员权限。

### 一行命令安装

打开 PowerShell 并粘贴以下命令。它会下载最新版本、校验文件完整性并打开安装程序：

```powershell
irm https://raw.githubusercontent.com/JordyJ0estar/ai-quota-bar/main/obtener.ps1 -OutFile "$env:TEMP\obtener.ps1"; powershell -NoProfile -ExecutionPolicy Bypass -File "$env:TEMP\obtener.ps1"
```

### 让 AI 助手安装

如果你使用 Claude Code、Antigravity 或其他可以执行命令的 AI，粘贴以下内容：

```text
在我的 Windows 电脑上安装 AI Quota Bar：https://github.com/JordyJ0estar/ai-quota-bar

1. 检查我的系统是否为 64 位 Windows 10 或 11。
2. 将此脚本下载为本地文件，不要运行，先阅读并用几句话告诉我它做什么：
   https://raw.githubusercontent.com/JordyJ0estar/ai-quota-bar/main/obtener.ps1
3. 如果没有发现异常，请征求我的同意，并在普通 PowerShell 窗口中运行该文件（不要使用“irm | iex”，Defender 会拦截），不要使用管理员权限，也不要在沙盒中运行。如果你无法打开普通窗口，把命令发给我，由我自己粘贴运行。
4. 等待完成：安装程序会弹出窗口让我自行操作。不要替我回答，也不要替我同意权限。
5. 安装完成后，确认 %LOCALAPPDATA%\AIQuotaBar\AIQuotaBar.exe 存在，且 AIQuotaBar 进程正在运行。
6. 如果出错，请显示完整的错误信息。不要关闭杀毒软件或其他 Windows 安全防护。

不要打开或显示我的 Claude 或 Google 凭据：小组件不需要你这么做。
```

### 手动安装

1. 下载最新版本 [AIQuotaBar.zip](https://github.com/JordyJ0estar/ai-quota-bar/releases/latest/download/AIQuotaBar.zip)。
2. 右键点击压缩包 › “全部解压缩”。
3. 打开 `instalar.cmd`，选择所需选项，然后点击“安装”。

程序未经签名，打开时 Windows 可能会弹出提示：点击“更多信息” › “仍要运行”。

### 更新或卸载

要更新，使用以上任意一种方式重新安装即可：你的设置和权限都会保留。当前版本号显示在“设置”的左下角；旁边的“检查更新”会立即查询。如果有新版本，Windows 会提醒一次，那里也会出现“更新”按钮：它从 GitHub 下载 zip，校验 SHA-256，然后打开安装程序，由你确认。没有你的点击，小组件绝不会下载或安装任何内容。校验值能发现损坏的下载，但它与 zip 来自同一处：如果 GitHub 账户被盗，它无法保护你。

要卸载：在开始菜单中点击“卸载 AI Quota Bar”。

## 数据来源

每个数据源都有各自的权限。首次打开时，一个窗口会列出所有权限，默认全部关闭，由你逐项决定；之后可在 设置 › 权限 中修改。Claude Token 权限为必需项，只能通过撤销所有权限来移除。

| 数据 | 来源 |
|---|---|
| Claude Token | Claude Code 本地日志。仅读取计数和时间戳。 |
| Claude 限额 | `api.anthropic.com`，使用 Claude Code 会话。Token 仅在内存中使用，不会保存。 |
| Gemini 限额 | Antigravity CLI 的 `agy usage`。 |
| Gemini Token | Antigravity 本地数据库。仅读取计数和时间戳。 |
| 项目和模型名称 | 同样来自 Claude Code 和 Antigravity 的本地日志。默认关闭，由你开启。只保存文件夹名称，不保存路径，且不会离开你的电脑。 |
| 新版本检查 | `api.github.com`，每 6 小时一次，以及打开设置和点击“检查更新”时。zip 来自 `github.com`，仅在你点击“更新”时下载。不发送你的个人数据；GitHub 会像任何网站一样看到你的 IP。 |
| 通知你的 AI | 默认关闭；在 设置 › 集成 中开启。向 `~/.claude/settings.json` 或 `~/.gemini/config/hooks.json` 添加 hook（先保存 `.aiquotabar.bak` 备份），或为其他编辑器维护 `%APPDATA%\ai-quota-bar\ai-quotas.md`，仅包含限额百分比和重置时间。关闭、撤销权限或卸载时会自动移除。 |

新版本检查是唯一不会在打开时询问权限的项目：它默认开启，可在 设置 › 提醒 中关闭。

Antigravity 的本地数据格式和 Claude 限额查询均为未公开接口：更新后可能导致这些数据无法显示。

## Claude 会话过期时

没有有效会话时无法读取限额。此时卡片和右键菜单会显示“重新连接”：点击后，Claude Code 会发送一条极简消息以续期会话。这需要已安装 Claude Code，消耗极少额度，并可能开启 5 小时计时窗口。未经你的点击绝不会自动发送。如果这样还不够，会打开 Claude Code 的登录界面。

## 开发

从源码构建和发布版本的说明见英文文档的 [Development](../README.md#development) 部分。

## 致谢

由 [JordyJ0estar](https://github.com/JordyJ0estar) 制作。源自 C# 版本小组件，其中 GonzaloCaroK 实现的任务栏模式是本状态条的基础。

## 许可证

可以免费使用、修改和分享，但不得出售，修改后的版本也不例外：[MIT 附加 Commons Clause](../LICENSE)。无论是手动还是借助 AI，将其移植到其他编程语言都视为修改版本：必须保留署名，且不得出售。Claude 和 Gemini 的名称与标志归其各自所有者所有；本项目与 Anthropic 和 Google 均无关联。
