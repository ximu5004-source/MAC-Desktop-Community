# MAC Desktop 1.1 组件来源

## 应用

| 源码 | 生成内容 | 与桌面的连接 |
| --- | --- | --- |
| Desktop | mac-desktop.exe | 启动台、桌面、Dock、菜单栏、系统设置与通知 |
| DesktopKit | desktop-kit | 界面控件、输入、窗口、用户配置和本机通信 |
| Files | desktop-files.exe 和 desktop-files 库 | 文件窗口通过启动参数和进程间请求打开，桌面直接调用搜索库 |
| Activity | desktop-activity.exe | 独立窗口及文件占用查询，按需提供只读的本机查询 |

桌面延续 JONA 的 MAC Desktop 项目。以 [Arke](https://github.com/Koimsurai/Arke) 与 [Argus](https://github.com/Ray-lea/Argus) 为功能对照，新应用采用独立的数据结构、交互实现和本地接口。Rust 工作区不把旧版 Arke、Argus 或 MAC UI 的应用库作为编译依赖，安装包也不携带这些程序。保留旧配置中工具名称、路径与搜索别名，以便读取用户的既有选择。旧版本的来源记录见 [1.0.0 组件说明](https://github.com/ximu5004-source/MAC-Desktop-Community/blob/f423374/UPSTREAM.md)。

桌面的夜间模式使用有限的 Windows 数据格式识别，遇到未知格式时拒绝写入。音频默认设备通过 Windows 端点接口切换。两部分均依赖可能随系统更新而变化的 Windows 行为。应用内置图形位于 DesktopKit/assets。启动台使用 JONA 绘制的 1.0 版 MAC UI 图标。Finder 与系统设置优先读取程序旁的 [MacTahoe 图标](Desktop/assets/MacTahoe/NOTICE.md)，缺少主题时回退到内置图形。外部应用优先读取本机图标。

## 第三方基础组件

| 目录 | 来源 | 许可 |
| --- | --- | --- |
| Runtime/gpui-pre | [gpui-pre 0.3.14](https://crates.io/crates/gpui-pre/0.3.14) | Apache-2.0 |
| Runtime/gpui-pre-windows | [gpui-pre-windows 0.3.14](https://crates.io/crates/gpui-pre-windows/0.3.14) | Apache-2.0 |
| Runtime/accesskit_windows | [accesskit_windows 0.34.0](https://crates.io/crates/accesskit_windows/0.34.0) | MIT 或 Apache-2.0 |

Runtime/UPSTREAM-PATCHES.md 记录 Windows 窗口合成、输入、重绘和可访问性补丁的来源。本分支还在 Windows 平台层处理了文件拖放与虚拟附件。这些修改随对应运行库使用其原有许可。

依赖版本以 Cargo.lock 为准。tools/Write-Notices.ps1 根据 Windows x64 目标的依赖信息、各包的许可材料、tools/notices 中的补充文件和 NSIS 发行包中的 COPYING 生成 THIRD-PARTY-NOTICES.txt。

MAC Desktop 是独立的 Windows 应用，与 Apple、Microsoft 及引用的项目和应用厂商没有隶属关系。
