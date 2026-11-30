# 灯光模块

入口：主界面左侧「灯光」，或 Dock 右侧快速设置 → 灯光。快速设置中的模块可在「编辑」中显示或隐藏。首次升级会添加灯光模块，此后保留用户的显示选择。

## 使用

- 彩光：取色区域、色相滑块、常用色和 HEX 输入。拖动时自动同步；完整 HEX 输入停顿 250ms 后自动生效，也可按 Enter 立即发送。
- 白光：按设备规格调整色温，提供暖光、自然、冷白预设。
- 场景：读取设备提供的模式，支持床头灯 3 的静态和动态灯效。
- 亮度：拖动时自动同步，支持键盘方向键。
- 开关：可在模块内或快速设置概览中控制。

连接和调节通过米家云端，需要联网。灯具属性及范围来自小米 MIoT 规格。

拖动时界面即时预览，每 120ms 合并一次最新输入。网络层最短发送间隔为 180ms，连续调节时只保留尚未发送的最新值。发送与确认分开，拖动期间不逐值读取状态；松手或停止输入后再后台确认最终状态。控件保持可操作，较早回复不会覆盖最新选择。

主页面和快捷面板共享一份连接、设备列表与状态。切页时复用现有状态，重启后先恢复上次确认的状态。只有首次无缓存、用户主动刷新、切换设备，以及指令后的后台确认会读取云端；不周期性重新加载灯具。

## 文件和账号

界面：`LightingView.xaml` / `LightingView.xaml.cs`。控制接口：`MijiaClient.cs`。协议编解码：`MijiaProtocol.cs`。颜色转换：`LightingModels.cs`。

账号保存在 `%LOCALAPPDATA%\Pudding\Lighting\account.dat`，使用 Windows DPAPI 绑定当前用户加密。设备选择保存在同目录的 `selected-device.txt`。已有 `%LOCALAPPDATA%\MijiaLamp\auth.json` 原型账号会在首次连接时导入。二维码及轮询地址只保存在内存中。

同目录 `state.json` 保存已确认的设备状态和控制规格。临时调节预览只保存在内存中。

编译发布使用现有的 `Publish-Preview.ps1`，运行环境为 Pudding 自带的 .NET，无需另外安装 Python。

## 验证

`Pudding.exe --self-test report.json` 包含模块显示、偏好迁移、颜色转换、HEX 校验、账号加密和独立协议参考向量验证。

`Pudding.exe --lighting-check report.json` 执行只读实机检查，不记录凭据和设备 ID。

`Pudding.exe --lighting-verify report.json` 在只连接一台已开启的彩灯时，短暂改变颜色，检查读回值，再恢复原颜色、色温模式和场景。报告包含改色和恢复结果。

协议兼容性参考：[mijiaAPI](https://github.com/Do1e/mijia-api)、[micloud](https://github.com/Squachen/micloud)。
