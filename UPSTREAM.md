# MAC Desktop 1.1.0 组件来源

## 桌面和独立程序

| 所在目录 | 构建结果 | 用途 |
| --- | --- | --- |
| Desktop、DesktopKit | mac-desktop.exe | 桌面与图标、Dock、灵动岛、启动台、控制中心、系统设置和快速查看 |
| Arke-Tahoe-Glass/Arke | arke.exe | 基于 [Arke v0.15.1](https://github.com/Koimsurai/Arke/tree/cbfdc017cd677908ac17f17ef2affb103f664a15) 的文件管理组件。窗口、文件位置、属性和设置使用启动参数，搜索通过 Arke 的本机接口完成。 |
| Argus | argus.exe | 基于 [Argus v0.9.2](https://github.com/Ray-lea/Argus/tree/44461ebd2980238940e4406cdfa9691e69db6ed2) 的任务管理组件。桌面可以请求还原现有实例并直达指定页面。见 [修改说明](Argus/SOURCE.md)。 |

三项构建各自使用对应的 Cargo.lock。桌面工作区仅含 Desktop 和 DesktopKit。Arke 与 Argus 作为独立的 Windows 程序运行。在桌面设置中切换默认工具只影响桌面发起的操作。源码根目录中的历史 Arke 工作区不参与本版构建。

JONA 于 2026-12-27 适配了 Arke 的窗口、标签、工具栏、视图菜单、设置和搜索启动流程，调整了 Argus 的导航、设备列表、主题及已有窗口的页面切换。Arke 的原始声明和标志使用说明见 [NOTICE](Arke-Tahoe-Glass/Arke/NOTICE) 和 [TRADEMARK.md](Arke-Tahoe-Glass/Arke/TRADEMARK.md)。本仓库发布源码，开发者在本机生成的测试构建带有上游标识。公开分发改版二进制前需按上游说明处理独立名称、标志、更新、支持链接与应用标识。

## 桌面资源和运行库

- 启动台、回收站、Dock 文件夹和应用图标来自 MAC-UI/src/static/icons。文件管理组件的图形来自 Arke 的品牌资源。文件管理器和设置的主题图标来自 [MacTahoe](Desktop/assets/MacTahoe/NOTICE.md)，包内保留原始 SVG。
- 桌面的可配色文件夹由 Desktop/assets/desktop-folder.svg 绘制。图形直接在本地栅格化，颜色偏好不修改 Windows 文件夹属性。
- [Runtime/UPSTREAM-PATCHES.md](Runtime/UPSTREAM-PATCHES.md) 记录 GPUI 和 AccessKit 的上游来源、Windows 窗口合成、输入、重绘与可访问性适配。运行库补丁沿用各自项目的许可。
- [1.0.0 来源记录](https://github.com/ximu5004-source/MAC-Desktop-Community/blob/f423374/UPSTREAM.md) 保留当时桌面依赖及 MAC UI 模块的逐项对照。当前桌面的夜间模式和默认播放设备由 Desktop/src 内的独立实现处理。
- 桌面依赖和打包工具的声明由 tools/Write-Notices.ps1 根据 Windows 目标依赖和 NSIS 的 COPYING 创建。完整出处以各源文件、目录及随附条款为准。
