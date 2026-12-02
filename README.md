# Pudding

Windows 桌面 Dock 和快速设置工具。

## 使用

- 在主界面的 Dock 页面启用或关闭 Dock，调整外观和固定应用。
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
- 灯光的「我的」页可以直接使用预设，或新建自己的静态灯光、呼吸、渐变、颜色循环。点击卡片使用，卡片上的「···」可编辑或复制；颜色、色温、亮度和动态周期都会保存。
- 动态灯效需要 Pudding 保持运行；手动调节、关闭灯光、切换灯具或点击「停止灯效」会结束播放，保留当前颜色。播放期间可以切换页面或收起主界面。
- 关闭主界面后，可点击托盘图标或再次打开 Pudding 唤回界面。
- 通过主界面、Dock 右键菜单或托盘菜单退出 Pudding。

Dock 启用状态和快速设置模块选择保存在 `%LOCALAPPDATA%\Pudding\preferences.json`。Dock 外观和固定应用各有独立的配置文件。

## 结构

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

一键完成编译、版本号自增打包、替换桌面快捷方式并平滑重启：

```powershell
powershell -ExecutionPolicy Bypass -File .\tools\NativeDock\Deploy-Native.ps1
```

若仅打包安装已有编译产物，可追加 `-SkipBuild`。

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

