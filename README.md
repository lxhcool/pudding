# Pudding

Windows 桌面 Dock 和快速设置工具。

## 使用

- 在主界面的 Dock 页面启用或关闭 Dock，调整外观和固定应用。
- 点击 Dock 的开始按钮打开 Pudding 开始面板，可查看 Windows 固定项和已登记的应用，搜索应用、常用设置及 Windows 索引中的文件。账户菜单中的「Windows 开始菜单」可打开系统原生入口。
- 在「Dock → 外观」或快速设置的 Dock 页面拖动「Dock 大小」，可在 50% 至 150% 之间等比缩放图标、时钟、托盘和间距。
- 右键 Dock 空白处可切换「自动隐藏 Dock」、隐藏或恢复 Windows 任务栏。也可在 Dock 页面切换，或按 `Ctrl + Alt + Shift + F10` 恢复。Dock 页面还可启用登录启动。
- 悬停多窗口应用图标弹出预览时，卡片标题栏右侧提供快捷关闭按钮（`×`）；音乐条除网易云音乐外，也支持 Windows SMTC 通用媒体控制回退。
- 在 Dock 右侧打开输入法和快速设置。用快速设置中的「编辑」选择显示的模块。
- 点击时钟打开日历。点击铃铛或日历中的「通知」查看 Pudding 通知面板。可单条清除，也可从面板打开 Windows 通知中心处理回复等操作。铃铛可在 Dock 设置里隐藏。
- Wallpaper Engine 运行时会出现在 Dock 中。右键可以更换壁纸、暂停或继续播放。其他后台应用可从「常驻应用」固定。
- 普通固定应用退到托盘后，点击 Dock 会优先恢复已有窗口；隐藏 Windows 任务栏时同样可用。
- 右键的「关闭窗口」保留应用自身的关闭行为；「退出应用」请求正常退出，并核对主进程及同安装目录下的子进程。保存提示会保留，未完成退出时会显示原因。
- 退出请求处理中，菜单显示「正在退出…」。系统退出接口等待过久时会停止等待并核对实际进程，避免长期停在灰色菜单状态。
- 在快速设置中打开「灯光」，连接米家灯具，调整颜色、亮度、色温和场景；可在「编辑」中隐藏此模块。
- 主界面左侧「灯光」也可打开完整模块页。
- 主界面和 Dock 快速设置的灯光页同时显示「LYMAX M6显示器挂灯」和「米家床头灯3」。每张卡片可直接调节开关、亮度和色温，M6 另有入座感应，床头灯另有彩光。点击对应卡片的「更多调节」可使用该灯的场景和预设。
- 灯光的「我的」页可以直接使用预设，或新建自己的静态灯光、呼吸、渐变、颜色循环。点击卡片使用，卡片上的「···」可编辑或复制；颜色、色温、亮度和动态周期都会保存。
- 动态灯效需要 Pudding 保持运行。每盏灯独立播放，手动调节、关闭该灯或点击「停止灯效」会结束该灯的播放。播放期间可以切换灯具、切换页面或收起主界面。
- 关闭主界面后，可点击托盘图标或再次打开 Pudding 唤回界面。
- 通过主界面、Dock 右键菜单或托盘菜单退出 Pudding。

Dock 启用状态和快速设置模块选择保存在 `%LOCALAPPDATA%\Pudding\preferences.json`。Dock 外观和固定应用各有独立的配置文件。

## 快捷工具

点击 Dock 上铃铛旁的四格按钮，或点击时钟后选择日历底部的「快捷工具」。弹窗右上角的「编辑」可开关项目、拖动排序。只想从日历打开时，在「设置 → 快捷工具」关闭「在 Dock 显示快捷工具按钮」，状态栏会收回按钮占用的宽度。关闭所有弹窗项目后，日历中的快捷工具入口也会隐藏。独立的搜索按钮不受影响。

- 点击开始按钮旁的放大镜，即可输入关键词搜索应用、设置和文件。按 Tab 切换类别，按 Enter 打开选中项。可在「设置 → 快捷工具」关闭「在开始按钮旁显示搜索」。隐藏图标后仍能使用全局搜索快捷键，快捷键默认关闭。在「快捷工具」设置中点击快捷键后按组合键，按 `Esc` 取消，按退格键清除。启用 Everything 需另行运行 Everything，并将 [官方命令行工具 es.exe](https://www.voidtools.com/support/everything/command_line_interface/) 放在 Pudding 程序旁或 `%ProgramFiles%\Everything`。不可用时回退到 Windows 索引。
- 性能区显示 CPU、内存与实时上下行速度，点击可打开任务管理器。可选的显卡温度需要 NVIDIA 驱动提供的 `nvidia-smi.exe`。文字区可选每日一言、待办计时或当前歌词，歌词需要网易云音乐提供可识别的曲目。
- 用 `Win + V` 打开系统剪贴板历史后，可在浮窗中检索、复制和收藏文字或图片。图片按时间标识。收藏由当前 Windows 用户的 DPAPI 加密保存在本机。将文件拖到四格按钮或文件暂存窗可保存路径，拖出时复制，移除只清除记录。剪贴板、暂存和内容编辑窗口需要系统自带的 Windows PowerShell 与 WPF。
- 「场景与备份」可切换工作、游戏、观影和睡眠模式。工作模式启用遮挡隐藏，其他三种启用自动隐藏。音频、灯光、动态壁纸和 Windows 专注联动需要分别开启。选择「默认」退出场景，程序会尝试恢复设备状态。动态壁纸恢复时会发送播放指令，包括进入前已暂停的壁纸。
- Dock 的显示器选择在「常规与行为」，支持主屏、指定屏幕、跟随鼠标或每屏显示。
- 分享外观可用「导出主题」。完整配置含本地启动路径、固定项、灯光预设和桌面内容，不含账号凭据、剪贴板和暂存文件。只恢复可信来源的配置，换电脑后可能要重新指定快捷方式或音频设备。恢复前会在数据目录保存 `before-restore.json` 或 `before-theme.json`。导出诊断可单独生成运行状态摘要。

解压 Windows x64 安装包后，双击 `Install.cmd` 安装到当前用户目录。首次打开可选择保留 Windows 任务栏。通过 Windows「已安装的应用」卸载时保留个人设置。

如果 Windows 任务栏依然显示，点击已最小化的应用又提示“无法打开应用”，先确认当前运行的 Pudding 路径。项目目录或下载目录里的程序可能受 Windows 限制。退出预览，从当前用户安装目录启动后，再检查「常规与行为 → 隐藏 Windows 任务栏」。同一会话只保留一个 Pudding 实例，直接双击其他版本会唤回原进程。

## 桌面组件和分享

打开「桌面组件」，点「示例搭配」预览四角布局，也可以在组件库单独开启像素时钟、天气、日期、下班与发薪、文字贴纸、每日一言、倒数日、正在播放、系统监控、月历和待办计时。每种组件可放一个。直接从组件库拖动卡片，主屏预览会自动展开。松手后添加或移动该组件。也可点击卡片或「编辑布局」展开预览，点「收起布局」返回组件库。

- **固定**模式把时钟放在顶部居中。将其他组件拖到预览中的任一角，或选中后点「左上」「右上」「左下」「右下」。在同一角或跨角拖动时，绿色轮廓标出插入位置，其他卡片自动让位。文字贴纸为 1×2 竖条，日期和天气可使用 1×1 小方块，倒数日、待办计时和音乐支持 2×1 横条。点击对应卡片后可在预览下方切换尺寸。
- **自由**模式允许所有组件在主屏可用区域内移动，包含时钟。可选细密、适中、宽松三档网格。直接拖动卡片右下角或点加减按钮等比缩放，方向键逐格移动。各类组件有最小尺寸。发生碰撞时显示红框，松开保持原位。「整理网格」会按固定布局重新分配自由模式的位置和尺寸。

两种布局分别自动保存，共用组件开关和内容。桌面上的组件允许鼠标穿透，音乐卡显示播放信息，播放控制在 Dock 中。

「编辑内容」可设置待办、城市、上下班时间、每月发薪日、倒数日和两个字的贴纸。周进度按周一至周五计算，发薪日超过当月天数时按月末计算。倒数日留空时默认显示下一个元旦。天气默认关闭，开启并填写城市后才向 Open-Meteo 发送[城市查询](https://open-meteo.com/en/docs/geocoding-api)和[天气请求](https://open-meteo.com/en/docs)。

1. 开启至少一个组件，点「分享搭配」将布局和 Dock 外观保存为 `Pudding-Desktop.json`。文件不含壁纸、应用路径、城市、待办、贴纸文字、账号和设备设置，可自行转发。
2. 接收方点「导入搭配」选择文件。预览会根据主屏调整位置，尚未启用的组件显示示例数据。点「应用搭配」生效，或点「取消」保留当前设置。启用天气的搭配会使用接收方本机设置的城市。
3. 每次应用前会自动保存上一套搭配到数据目录的 `before-layout.json`。点「恢复上次」预览并应用即可撤回。搭配文件与「场景与备份」内的完整备份和主题文件格式不同。

## 结构

当前桌面版的入口为 `tools/NativeDock/src/main.rs`。Dock 交互和显示器管理在 `appearance_preview.rs` 与同名目录中，日期、通知和快捷工具共用 `status_panels.rs`，工具的数据和操作在 `workspace/`。根目录保留旧版 WPF 工程，Rust 版仍从 `DockMenuIcons.cs` 读取图标路径。以下为旧版结构。

- `App` 管理启动、单实例唤回、托盘和退出。
- `PuddingRuntime` 管理 Dock 的运行和偏好保存。
- `PuddingWindow` 提供概览和 Dock 设置导航。
- `DockPage` 和 `DockSettingsView` 提供 Dock 设置。
- `Lighting/` 提供灯光模块的原生 WPF 界面、miIO 局域网控制和米家云端回退。

## 灯光连接

电脑与灯具在同一局域网时，支持 miIO 的灯具优先通过本地 UDP 控制，界面显示「本地直连」和最近一次请求耗时。本地不可达或设备不接受指令时自动使用米家云端。拖动时合并发送最新值；颜色与亮度作为一组发送，松手后才在后台核对最终状态。

米家登录与局域网控制凭据分别保存在 `%LOCALAPPDATA%\Pudding\Lighting\account.dat` 和 `lan.dat`，使用当前 Windows 用户的 DPAPI 加密。已确认状态保存在 `state.json`，自定义预设保存在 `recipes.json`。重新打开模块会直接使用缓存，不额外等待联网读取；手动刷新可更新设备状态。

内置 9 种预设，可复制修改。动态周期支持 6–600 秒，彩光可保存最多 8 个 HEX 颜色；渐变沿调色板往返，循环按颜色顺序衔接。使用云端回退时会降低更新频率，适合慢速灯效。

## 构建与验证

### Rust 原生版（当前桌面主线：`tools/NativeDock`）

在 Windows x64 上安装 Rust 稳定版及对应的链接工具。以下命令可在工作区测试、构建和预览，使用 `obj\NativeDock` 下的独立数据目录，无需替换已安装的版本。

```powershell
.\tools\NativeDock\Build.ps1 -Test
.\tools\NativeDock\Build.ps1
powershell.exe -NoProfile -STA -ExecutionPolicy Bypass -File .\tools\NativeDock\Test-Workspace.ps1 -Capture
```

依赖已缓存时可给构建命令加 `-Offline`。只生成 ZIP 可运行 `Publish-Native.ps1`，传入 `-Binary .\obj\NativeDock\target\release\pudding-native-dock.exe` 和与 Cargo.toml 一致的 `-Version`。

在有交互式桌面的 Windows 上，可测试已安装版本恢复最小化窗口的行为。测试创建一个临时窗口和独立 Dock 预览，向预览发送点击，检查原窗口是否恢复并获得焦点，再点击独立搜索按钮并验证输入 `calc` 能找到计算器。若有其他窗口共用测试程序的图标，脚本会停止以避免误点击。

```powershell
$version = ([regex]::Match((Get-Content .\tools\NativeDock\Cargo.toml -Raw), '(?m)^version\s*=\s*"([\d.]+)"')).Groups[1].Value
powershell.exe -NoProfile -STA -ExecutionPolicy Bypass -File .\tools\NativeDock\Test-WindowRestore.ps1 -Binary "$env:LOCALAPPDATA\Pudding\app-rust-$version\Pudding.exe"
```

运行以下命令会递增版本号、编译打包、替换桌面快捷方式并重启本机程序。

```powershell
powershell -ExecutionPolicy Bypass -File .\tools\NativeDock\Deploy-Native.ps1
```

若仅打包安装已有编译产物，可追加 `-SkipBuild`。

主界面的「版本与更新」提供更新日志、检查更新和下载安装。客户端从官网的 `/downloads/latest.json` 同步版本和日志，离线时可查看程序内置的日志。安装前会核对 ZIP 的 SHA-256 和程序版本。

发布官网时，在 `tools/NativeDock/releases.json` 首项填写新版日志，版本号与打包的程序一致。以下命令将完整静态官网、下载包和更新清单放入指定的空目录。

```powershell
.\tools\NativeDock\Publish-Website.ps1 -Destination "$env:USERPROFILE\Desktop\Pudding-Website"
```

### 旧版 .NET 10 / WPF（根目录保留）

```powershell
dotnet build .\Pudding.csproj -c Release -o .\bin\hub-dev
dotnet .\bin\hub-dev\Pudding.dll --self-test .\obj\self-test.json
.\Publish-Preview.ps1
```

本机 SDK 位于 `%LOCALAPPDATA%\Pudding\dotnet\dotnet.exe`，可作为 `Publish-Preview.ps1 -Dotnet` 的参数。

自检覆盖输入法图标、快速设置模块显示、系统夜间模式状态格式、旧配置兼容和损坏恢复，以及灯光实时写入、批量预设、动态灯效中断、配置持久化和 miIO 加密协议向量。

应用生命周期回归检查使用独立测试程序，覆盖隐藏任务栏后的窗口恢复、后台子进程清理、退出时重启的进程、无关进程隔离和保存提示保留：

```powershell
$env:DOTNET_ROOT = Join-Path $env:LOCALAPPDATA 'Pudding\dotnet'
& "$env:DOTNET_ROOT\dotnet.exe" run --project .\tools\AppLifecycleChecks\AppLifecycleChecks.csproj -c Release -- .\obj\app-lifecycle-checks.json
```

报告路径后可选传入正在运行的 Clash Plus 可执行文件路径，额外验证实机窗口恢复。

图标大小滑块的回归检查使用实际 Dock 和模糊背景窗口，核对连续预览时的窗口尺寸、居中位置和最终保存值：

```powershell
& "$env:DOTNET_ROOT\dotnet.exe" run --project .\tools\DockResizeChecks\DockResizeChecks.csproj -c Release -- .\obj\dock-resize-checks.json
```

命令行入口：

```text
Pudding.exe                         打开统一主界面
Pudding.exe --background            启动托盘和已启用的 Dock
Pudding.exe --quit                  正常退出正在运行的 Pudding
Pudding.exe --restore-taskbar       恢复 Windows 任务栏
Pudding.exe --self-test report.json 无硬件自检
```

