# MAC Desktop 1.1.7 组件来源

## 桌面和独立程序

| 所在目录 | 构建结果 | 用途 |
| --- | --- | --- |
| Desktop、DesktopKit | mac-desktop.exe | 桌面与图标、Dock、灵动岛、启动台、控制中心、系统设置和快速查看 |
| Arke-Tahoe-Glass/Arke | arke.exe | 基于 [Arke v0.15.1](https://github.com/Koimsurai/Arke/tree/cbfdc017cd677908ac17f17ef2affb103f664a15) 的文件管理组件。窗口、文件位置、属性和设置使用启动参数，搜索通过 Arke 的本机接口完成。 |
| Argus | argus.exe | 基于 [Argus v0.9.2](https://github.com/Ray-lea/Argus/tree/44461ebd2980238940e4406cdfa9691e69db6ed2) 的任务管理组件。桌面可以请求还原现有实例并直达指定页面。见 [修改说明](Argus/SOURCE.md)。 |

1.1.7 仅更新桌面程序。随附的文件管理器和 Argus 与 1.1.6 正式版相同，Argus 的组件版本保留为 0.9.2+macdesktop.1.1.6。

三项构建各自使用对应的 Cargo.lock。桌面工作区仅含 Desktop 和 DesktopKit。Arke 与 Argus 作为独立的 Windows 程序运行。在桌面设置中切换默认工具只影响桌面发起的操作。源码根目录中的历史 Arke 工作区不参与本版构建。

JONA 于 2026-12-27 适配了 Arke 的窗口、标签、工具栏、视图菜单、设置和搜索启动流程，调整了 Argus 的导航、设备列表、主题及已有窗口的页面切换。Arke 的原始声明和标志使用说明见 [NOTICE](Arke-Tahoe-Glass/Arke/NOTICE) 和 [TRADEMARK.md](Arke-Tahoe-Glass/Arke/TRADEMARK.md)。随附改版使用 MAC Desktop Files 名称、蓝色文件夹图标和独立的应用标识、窗口类、文件夹打开服务的 COM 类标识及通信管道。1.1.4 调整了安装识别、文件夹接管、Win+E 和快捷方式的恢复流程。JONA 于 2026-12-29 在 1.1.5 中加入文件夹配色、右键批量设色和颜色偏好保存。保留 arke.exe 文件名以兼容已有安装。文件管理器使用本项目的源码和问题反馈链接，不连接上游更新通道，随桌面整包升级。

## 桌面资源和运行库

- [启动台图标](Desktop/assets/Icons/launchpad.svg)由 JONA 原创绘制。桌面和预览共用 1.0.0 的图形，安装包内另附 `licenses/Desktop/launchpad.svg`。
- Finder 与设置使用 1.0.0 随附的 [MacTahoe 图标原件](Desktop/assets/MacTahoe/NOTICE.md)。三枚图标随程序编译，打包前逐一校验。普通文件夹的样式独立更新。
- 桌面标志和回收站图标位于 [Desktop/assets/Icons](Desktop/assets/Icons)。文件管理器的图标由下述蓝色文件夹图形生成。
- 桌面、Dock、快速查看和 Arke 的文件夹共用原创矢量图 Arke-Tahoe-Glass/Arke/crates/app/assets/folder.svg。图形直接在本地栅格化，颜色偏好不修改 Windows 文件夹属性。Arke 将文件夹分为背板和前袋，中间可嵌入实际缩略图。相关改动位于 crates/app 的 file_icons、media 和 explorer/view/cells，以及 crates/core 的 folder_pictures。文件夹预览缓存使用单独的版本标识。
- Arke 的 crates/ui/src/chrome.rs 和 crates/app/src/platform/windows/frame.rs 负责绘制窗口内轮廓，third_party/gpui-pre 和 third_party/gpui-pre-windows 负责透明窗口合成、圆角和缩放命中检测。
- [Runtime/UPSTREAM-PATCHES.md](Runtime/UPSTREAM-PATCHES.md) 记录 GPUI 和 AccessKit 的上游来源、Windows 窗口合成、输入、重绘与可访问性适配。运行库补丁沿用各自项目的许可。
- 桌面的夜间模式、GPU 监测和默认播放设备分别由 Desktop/src/night.rs、DesktopKit/src/gpu.rs 和 Desktop/src/audio_policy.rs 实现。
- 桌面依赖和打包工具的声明由 tools/Write-Notices.ps1 根据 Windows 目标依赖和 NSIS 的 COPYING 创建。完整出处以各源文件、目录及随附条款为准。
