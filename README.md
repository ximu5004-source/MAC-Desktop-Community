# MAC Desktop 1.1.6

Windows 11 x64 上的 Rust 桌面环境。用 Dock 管理窗口，在启动台整理应用，从顶栏打开控制中心、日历和待办事项。

**[下载 1.1.6 安装版](https://github.com/ximu5004-source/MAC-Desktop-Community/releases/download/v1.1.6/MAC-Desktop-1.1.6-Windows-x64-Setup.exe)**　·　[便携版 ZIP](https://github.com/ximu5004-source/MAC-Desktop-Community/releases/download/v1.1.6/MAC-Desktop-1.1.6-Windows-x64-Portable.zip)　·　[发布说明与校验值](https://github.com/ximu5004-source/MAC-Desktop-Community/releases/tag/v1.1.6)　·　[顶栏与灵动岛验证](docs/island-1.1.6.md)

**1.1.6 修复了灵动岛隐藏后仍挡住鼠标点击的问题。** 窗口贴到屏幕上沿时，所在屏幕的顶栏和灵动岛会让出标题栏按钮。灵动岛保留原来的黑色界面，日历增加今日待办提醒，剪贴板支持文件图标，性能曲线滚动更平滑。

内置文件管理器支持八种文件夹颜色。打开 **MAC Desktop Files → 设置 → 外观 → 文件夹颜色** 选择默认色，或右击一个或多个文件夹，为它们单独选色。选择「跟随默认颜色」即可恢复。桌面配色保持独立。

要用内置文件管理器接管文件夹或 Win+E，请安装 **Setup.exe**，在文件管理器的「设置 → 集成」中开启对应选项。便携版同样支持文件夹配色，Windows 集成开关保持禁用。

- 桌面选中文件或文件夹后，按空格快速查看。多选可用方向键切换，Ctrl + Enter 查看缩略图索引。支持静态 SVG、PDF 和带 PDF 兼容内容的 Illustrator 画板。
- 在「桌面与 Dock」分别控制顶栏、Dock 和灵动岛。开启最大化隐藏顶栏后，灵动岛可以独立保留在屏幕中央，窗口最大化和还原时工作区大小保持不变。录屏时右击桌面即可临时隐藏文件与整理盒。
- Finder、启动台和设置共用 1.0.0 正式版的三枚原始图标。启动台图标由 JONA 原创绘制。桌面文件夹支持八种颜色，可在「外观」中修改默认值，或右击文件夹单独设置。
- 桌面、Dock、快速查看和内置文件管理器共用同一套磨砂文件夹图标，默认蓝色。文件夹的照片预览放在袋口后方，升级时会按新轮廓重新生成。
- 在「显示器」里排列扩展屏幕、更换主屏，或在双屏之间预览镜像与扩展。更改后 15 秒内未确认会自动请求恢复原配置。
- 在「设置」中可以调节各个应用的音量、切换电源计划、管理打印队列、查询文件关联和查看近期权限记录。涉及系统确认的操作以 ↗ 标出。
- 「通用」分别设置内置文件管理器和 Argus 活动监视器。进入文件管理器的「视图选项」可以显示普通隐藏项和受保护的系统文件夹。

详见[使用说明](docs/guide.md)、[构建步骤](#从源码构建)和[双屏及组件验证记录](docs/verification.md)。

## 1.0.0 交互演示与历史下载

[![MAC Desktop 动态演示，点击查看 60 秒交互演示](Motion/Flow.webp)](https://github.com/ximu5004-source/MAC-Desktop-Community/releases/download/v1.0.0/MAC-Desktop-1.0.0-Flow.mp4)

**[观看完整视频](https://github.com/ximu5004-source/MAC-Desktop-Community/releases/download/v1.0.0/MAC-Desktop-1.0.0-Flow.mp4)**　·　[安装版 EXE](https://github.com/ximu5004-source/MAC-Desktop-Community/releases/download/v1.0.0/MAC-Desktop-1.0.0-Windows-x64-Setup.exe)　·　[便携版 ZIP](https://github.com/ximu5004-source/MAC-Desktop-Community/releases/download/v1.0.0/MAC-Desktop-1.0.0-Windows-x64-Portable.zip)　·　[发布说明与校验值](https://github.com/ximu5004-source/MAC-Desktop-Community/releases/tag/v1.0.0)

| 时间 | 操作 |
| --- | --- |
| 00:00 | 悬停放大 Dock 图标，打开启动台，切换「我的应用」和「全部应用」 |
| 00:06 | 拖动应用归组，展开文件夹，将应用拖至 Dock 固定，再搜索应用 |
| 00:17 | 展开 Dock 的扇形文件夹堆叠，逐项浏览 |
| 00:22 | 翻转天气卡片，添加待办并勾选完成 |
| 00:31 | 展开灵动岛，翻月并切换待办和专注面板 |
| 00:40 | 编辑控制中心，拖动磁贴换位，添加静音按钮 |
| 00:50 | 拖动玻璃不透明度滑杆，切换强调色和浅色外观，收起设置侧栏 |

演示在隔离环境中通过自动化鼠标和键盘操作录制，使用示例数据。成片按输入轨迹叠加指针与点击提示，并加入局部特写和配乐。首页为节选，完整版保留操作原速。

## 项目与许可

桌面和 DesktopKit 使用 Rust。随附文件管理器 MAC Desktop Files 基于 [Arke v0.15.1](https://github.com/Koimsurai/Arke/releases/tag/v0.15.1)，任务管理组件基于 [Argus v0.9.2](https://github.com/Ray-lea/Argus/releases/tag/v0.9.2)，均按需在独立进程中运行。项目提供源码、安装版、便携版和本机构建方法。第三方名称和标志的使用要求见 [Arke 标志说明](Arke-Tahoe-Glass/Arke/TRADEMARK.md)。

项目保留根目录 [AGPL](LICENSE)。JONA 在 Desktop 和 DesktopKit 中可独立授权的原创代码适用 [Desktop/LICENSE](Desktop/LICENSE)。上游组件、素材及运行库沿用各自声明。请参阅[授权范围](LICENSING.md)和[源码出处](UPSTREAM.md)。

## 安装与退出

Windows 安装包未经代码签名。建议首次使用从便携版的 **预览启动台.cmd** 开始。正式运行会按个人设置管理任务栏与桌面图标。点击顶栏头像菜单退出，或在启用全局快捷键时按 **Ctrl + Alt + Q** 恢复原桌面。

启动前先退出其他版本的 MAC Desktop。运行 `*-Setup.exe` 后，从开始菜单打开 MAC Desktop。使用便携版时，完整解压 `*-Portable.zip`，保留同一目录中的 `mac-desktop.exe`、`arke.exe` 和 `argus.exe`，双击 `mac-desktop.exe` 启动。

- **设置 → 通用 → 默认工具** 提供内置文件管理器和 Argus 任务管理器两个独立开关。关闭后，相应入口改用 Windows 原生工具。参阅[本版组件验证记录](docs/verification.md)。
- 顶栏右侧的小箭头可展开系统托盘。右击箭头查看图标总数、管理固定项或 **重新读取隐藏图标**。详见 [preview.27 托盘验证](Desktop/验证记录-preview.27.md)。
- 右击 Dock 空白处或按 **Ctrl + Alt + S** 打开设置。在 **外观 → 液态玻璃** 中分别调节 **面板不透明度** 和 **Dock 不透明度**。后者也在 **桌面与 Dock** 中，紧挨图标大小。开启减少动态效果会固定光源，关闭系统透明效果或使用高对比度会切换为实色。
- 文件管理器的照片墙按格子大小调整文件夹和文件图标。Argus 的普通窗口沿用文件管理器的圆角和标题栏按钮布局，最大化时取消圆角。
- 玻璃边缘可以折射预览图及已知的静态填充壁纸。其他应用覆盖桌面、使用动态壁纸或无法确认背景时，面板使用实时背景模糊和局部高光。桌面不会为此截取其他应用画面。
- 顶栏和 **设置 → 网络与蓝牙** 共用无线设备列表，可加入个人 Wi-Fi、搜索和配对蓝牙设备、连接和断开支持直接控制的耳机。详见 [preview.25 连接与玻璃验证](Desktop/验证记录-preview.25.md)。
- 通过顶栏头像菜单或 **Ctrl + Alt + Q** 退出桌面并恢复 Windows 任务栏和桌面图标。关闭全局快捷键时使用菜单退出。
- 双击 **预览启动台.cmd** 即可在窗口中试用，预览配置存入 `%LOCALAPPDATA%\MAC Desktop\Preview`。也可手动设置 `MAC_DESKTOP_PROFILE` 后运行 `.\mac-desktop.exe --preview --launchpad`。
- 反馈问题时，在顶栏头像菜单点 **导出诊断日志**，附上选中的 .log 文件、故障时间和操作步骤。桌面无法启动时，双击程序旁的 **导出诊断日志.cmd**。

打开顶栏 **控制中心 → 编辑控制** 可调整卡片顺序、尺寸和显示项目。点击 **完成** 保存，按 Esc 放弃本次修改。使用多个显示器时，在亮度上方选择屏幕编号。控制中心和设置窗口可以分别查看不同屏幕的亮度与 HDR。更多操作见[使用说明](docs/guide.md)。当前版本的 Windows 设置清单随本机生成的完整包提供。

## 快速验证

建议先在便携预览中核对启动台和设置，退出后再启动完整桌面。文件和任务管理器需要与主程序放在同一目录。测试范围见 [1.1.6 顶栏与灵动岛](docs/island-1.1.6.md)、[1.1.5 文件夹配色](docs/folder-colors-1.1.5.md)、[1.1.4 修复与验证](docs/fixes-1.1.4.md)、[1.1.3 界面验证](docs/glass-1.1.3.md)、[1.1.2 玻璃材质验证](docs/glass-1.1.2.md) 和 [1.1.1 验证记录](docs/verification.md)。

## 排查问题

排查输入卡顿或反复闪烁时，可在启动前设置 `MAC_DESKTOP_FRAME_METRICS=1`。查看日志中的 `startup.work` 和 `frame.views`。后者约每 6 秒汇总各窗口的绘制次数，`board`、`bar`、`dock` 分别表示主屏桌面、顶栏、Dock，`other_` 开头的字段合计其他屏幕，`overlay` 和 `settings` 分别是弹层和设置窗口。窗口化预览共用一个画布，统计在 `overlay` 中。音乐播放和消息闪烁会持续更新顶栏。计数只代表进入渲染函数的次数。

从 preview.5 开始，主程序和守护进程在用户配置目录下的 `logs` 中分开写入滚动日志。导出的文件位于 `feedback`，开头是采集时的状态和最近 20 条警告及错误，后面是按本地时间排序的历史记录。可以用以下线索定位问题。

| 现象 | 查看哪些记录 |
| --- | --- |
| 第二块屏幕有留边或任务栏重新出现 | 对照屏幕的 origin、work_ltrb 和 taskbar 的 region。region=empty 表示窗口仍存在，显示区域已清空。检查 taskbar.watch 和 guard.taskbar。taskbar.remask 的 bar、left 和 wake 分别标出主副屏、左边坐标和触发原因。taskbar.autohide 记录自动隐藏状态。 |
| Dock 没有自动收起 | 对照同一屏幕的 display.mode、dock.visibility 和 heartbeat 中的隐藏选项。 |
| 托盘图标缺失 | 比较 tray.live 与 tray.scan 的 main、overflow、cached 和 pending。tray.sources 记录各视图数量和去重情况。overflow_expected 为 0 时可能是 Windows 未提供总数。tray.open 中 grid_items 是网格条目数，tray_pins 是保存的固定项数，pins_matched 是其中匹配到的不同按钮数。 |
| 意外退出 | 按进程号查 session、PANIC 和 guard.detach。异常退出码用十六进制显示。缺少结束标记也可能是程序还在运行。 |
| 点击 Dock 或托盘后出现错误窗口 | 查看 dock.click、tray.click、tray.result、dock.restore 和 dock.minimize。accepted 表示调用已被受理。Ready 表示窗口已在前台，Focus 表示已找到窗口并请求激活，MovedOn 表示前台已切换。 |
| 灵动岛歌词拖动后不同步 | 查看 lyrics.clock 的 timeline、player_bar、synchronized 和 lyrics.seek 的校正来源。没有可用的时间来源时只能按上一次进度估算。 |
| 最大化窗口跳动、操作卡顿 | 对照 watch.windows、watch.activity 与 display.mode。window_events 表示收到的窗口事件，frame_changes 表示合并后与实际窗口状态相关的变化。task_reads 是后台窗口清单读取次数，task_read_max_us 是最长读取时间，mode_checks 是全屏判断次数。 |
| 其他应用输入卡顿 | hotkey.mode 中的 dedicated_thread 表示 Win 键映射在独立线程处理，registered_only 表示本进程没有安装键盘钩子。watch.activity 中的 ime_reads 是顶栏后台查询输入法的次数，max_tick_gap_ms 是桌面主循环两次定时回调的最大间隔，目标间隔为 180 毫秒。该数值不能直接反映其他应用的输入延迟。 |

从 preview.6 起，切换前台应用、窗口移动或缩放、游戏模式及显示器变化会触发窗口检查。移动过程中合并事件，停止后再确认一次。Windows 事件注册失败时，日志会标记 fallback，并启用低频检查。桌面目录使用文件系统变更通知。

普通应用需要没有 WS_THICKFRAME 且覆盖整块屏幕才算全屏，容许每条边相差 1 像素。各屏幕按最上方的应用决定顶栏显隐，等待 100 毫秒合并切换。守护进程在隐藏任务栏时临时启用 Windows 任务栏自动隐藏，退出或重新显示任务栏时还原。主副屏保留独立遮罩。守护进程不再遍历或调整应用窗口，也不再写入系统工作区。

保留 Win 键映射时，独立消息线程处理键盘钩子，通过窗口消息异步通知桌面。开启 **桌面与 Dock → 仅使用 Ctrl + Alt 快捷键** 可停用键盘钩子和系统开始菜单、搜索面板的接管，同时保留六组 RegisterHotKey 快捷键。输入法监测线程每秒检查一次，最近 350 毫秒内有键鼠输入时跳过本次查询。前台窗口、键盘布局和输入活动保持不变时，每 15 秒复查一次。第三方输入法只读取图标，不向编辑器查询中英文模式。诊断日志不记录输入文字、按键或最后输入时间。

preview.12 将顶栏工作区预留限制在注册成功后。同一任务栏会话和屏幕位置下，Windows 对位置提交的回调不会持续触发相同的提交。诊断时检查 `menu.reservation` 的 `submitted` 字段和 `display.refresh` 的 `rebuild` 字段。显示器名称和镜像信息单独变化时保留窗口，分辨率、缩放和屏幕拓扑变化时重新布局。

在 **设置 → 鼠标与键盘 → 全局快捷键** 可以关闭所有全局快捷键，也可以只保留六组 Ctrl + Alt 快捷键。前一项会同时停止 Win 键映射。更改后仍可从顶栏或 Dock 菜单打开设置。检查 `hotkey.bindings` 和 `heartbeat` 中的 `hotkeys`、`keyboard_hook`，可确认本进程注册成功的快捷键数和钩子线程的安装状态。

启动前设置环境变量 `MAC_DESKTOP_FRAME_METRICS=1` 可记录启动台与 Dock 动画的帧间隔。查看 `frame.intervals` 的阶段名、采样数量、P95 和超过 25 毫秒的次数。这些是程序渲染回调的间隔，显示器实际呈现时间还会受到合成器与刷新率影响。

排查启动台卡顿时，先看 `launch.catalog` 的应用数和扫描耗时。开启帧诊断后，`launch.prepare` 记录等待应用列表的阶段，`launch.enter` 记录图标入场。一次启动台绘制用时达到 12 毫秒时，`frame.work` 会列出构建、布局、绘制回调和延迟处理的耗时，单位为微秒。切换自定义壁纸时，可用 `wallpaper.decode` 和 `glass.filter` 区分图片读取和玻璃处理。

排查 Dock 唤起时，按时间查看 `dock.probe`、`dock.click` 和 `dock.restore`。其中 `fresh_tray=true` 表示在常规扫描前补查到了托盘入口。`shell.open` 的 `accepted=true` 只表示 Windows 接受了打开请求。应用自行决定何时创建窗口，Windows 决定是否允许它获取前台焦点。

执行 `mac-desktop.exe --export-logs --no-open` 可静默导出，无需先启动桌面。可将环境变量 `MAC_DESKTOP_PROFILE` 指向独立测试目录。为了保护用户隐私，事件只记录指定的状态、错误类别、源码位置或系统错误码。日志不含内存转储。

## 从源码构建

需要 Windows 11 x64、PowerShell 7.2 以上、Rust 1.100.0 的 MSVC 工具链、Visual Studio C++ 生成工具、Windows SDK 与 Node.js。构建完整安装包还需要 NSIS 3 及其 COPYING。请保留两个独立程序各自的 Cargo.lock。

在仓库根目录执行以下命令检查桌面。交互测试使用隔离的 Windows 桌面和临时配置。

```powershell
cargo test --locked --workspace --features visual-tests
.\tools\Test-Desktop.ps1 -Scenario Island,QuickLook,Launcher,Settings,Workload,Radios,Render
```

### 生成 Windows 试用包

```powershell
.\Desktop\installer\Build-Release.ps1 -MakeNsis "C:\Program Files (x86)\NSIS\makensis.exe"
```

脚本会编译随附的文件管理器和 Argus、构建并测试桌面、核对三个程序的架构和版本，生成使用说明、Windows 设置清单和第三方声明。安装版、便携版及 SHA256SUMS.txt 位于 `发布\v1.1.6`。脚本拒绝覆盖已有版本。需要并行保留两份构建时，用 `-OutputRoot` 指定另一目录。

也可先运行 `.\Desktop\installer\Build-Components.ps1`，再将同一源码版本构建的两个程序路径通过 `-ArkeExe` 和 `-ArgusExe` 传给打包脚本。完整解压便携版后，用以下命令检查实际程序的启动、还原、页面切换和搜索。

```powershell
.\tools\Test-Desktop.ps1 -Scenario Package -PackageDirectory "D:\Test\MAC Desktop"
```

## 源码目录

| 路径 | 内容 |
| --- | --- |
| Desktop、DesktopKit | 桌面、快速查看、控制中心、设置和界面组件 |
| Runtime | Windows 运行库及补丁 |
| Arke-Tahoe-Glass/Arke | 内置的 MAC Desktop Files 文件管理器（基于 Arke） |
| Argus | 活动监视器、原生窗口和界面 |
| Desktop/assets/Icons | 桌面标志、启动台与回收站图标 |
| Arke | 早期版本存档，不参与构建 |
| tools、Desktop/installer | 验证、生成清单和打包 |

本仓库中的 1.0.0 演示与发布包对应原版本。历史试用记录和示例保留在各自目录。
