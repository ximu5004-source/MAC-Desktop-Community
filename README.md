# MAC Desktop 1.0.0

Windows 11 x64 上的 Rust 桌面环境。用 Dock 管理窗口，在启动台整理应用，从顶栏打开控制中心、日历和待办事项。

[![MAC Desktop 动态演示，点击查看60 秒交互演示](Motion/Flow.webp)](https://github.com/ximu5004-source/MAC-Desktop-Community/releases/download/v1.0.0/MAC-Desktop-1.0.0-Flow.mp4)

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

JONA 为 [Koimsurai/Arke](https://github.com/Koimsurai/Arke) 0.14.0 定制 Tahoe 风格界面、工具栏、导航和玻璃效果。桌面还引用了 Arke 的 UI、图标库和 Windows 窗框代码。活动监视器基于 [Ray-lea/Argus](https://github.com/Ray-lea/Argus) 0.9.1，调整了窗口控件和布局。

MAC Desktop、原创演示视频及配乐统一采用 [GNU Affero General Public License v3.0](LICENSE)（AGPL-3.0-only）。第三方项目和图标沿用各自许可，具体范围见[授权说明](LICENSING.md)和[源码出处](UPSTREAM.md)。

## 安装与退出

Windows 安装包未经代码签名。建议首次使用从便携版的 **预览启动台.cmd** 开始。正式运行会按个人设置管理任务栏与桌面图标。点击顶栏头像菜单退出，或在启用全局快捷键时按 **Ctrl + Alt + Q** 恢复原桌面。


启动前先退出原版 MAC UI 和其他版本的 MAC Desktop。运行 `*-Setup.exe` 后，从开始菜单打开 MAC Desktop。使用便携版时，完整解压 `*-Portable.zip`，保留同一目录中的 `mac-desktop.exe`、`arke.exe` 和 `argus.exe`，双击 `mac-desktop.exe` 启动。

- **设置 → 通用 → 默认工具** 提供 Arke 文件管理器和 Argus 任务管理器两个独立开关。关闭后，相应入口改用 Windows 原生工具。详见 [preview.28 默认工具与启动台验证](Desktop/验证记录-preview.28.md)。
- 顶栏右侧的小箭头可展开系统托盘。右击箭头查看图标总数、管理固定项或 **重新读取隐藏图标**。详见 [preview.27 托盘验证](Desktop/验证记录-preview.27.md)。
- 右击 Dock 空白处或按 **Ctrl + Alt + S** 打开设置。在 **外观** 中预览液态玻璃并调整主题、强调色和不透明度。Dock 保持默认玻璃效果。详见 [preview.26 控制中心与双屏验证](Desktop/验证记录-preview.26.md)。
- 顶栏和 **设置 → 网络与蓝牙** 共用无线设备列表，可加入个人 Wi-Fi、搜索和配对蓝牙设备、连接和断开支持直接控制的耳机。详见 [preview.25 连接与玻璃验证](Desktop/验证记录-preview.25.md)。
- 通过顶栏头像菜单或 **Ctrl + Alt + Q** 退出桌面并恢复 Windows 任务栏和桌面图标。关闭全局快捷键时使用菜单退出。
- 双击 **预览启动台.cmd** 即可在窗口中试用，预览配置存入 `%LOCALAPPDATA%\MAC Desktop\Preview`。也可手动设置 `MAC_DESKTOP_PROFILE` 后运行 `.\mac-desktop.exe --preview --launchpad`。
- 反馈问题时，在顶栏头像菜单点 **导出诊断日志**，附上选中的 .log 文件、故障时间和操作步骤。桌面无法启动时，双击程序旁的 **导出诊断日志.cmd**。

打开顶栏 **控制中心 → 编辑控制** 可调整卡片顺序、尺寸和显示项目。点击 **完成** 保存，按 Esc 放弃本次修改。使用多个显示器时，在亮度上方选择屏幕编号。控制中心和设置窗口可以分别查看不同屏幕的亮度与 HDR。更多操作见[使用说明](试用版/使用说明.md)和 [Windows 设置清单](试用版/Windows设置清单.html)。

1.0.0 构建通过 423 项常规测试，另有 52 项默认跳过。已用便携包验证启动台、控制中心和设置的启动、响应与退出。未验证所有外设、实体双屏组合与覆盖安装。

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

preview.7 参考 MAC UI v4.3.9 的全屏与任务栏处理。普通应用需要没有 WS_THICKFRAME 且覆盖整块屏幕才算全屏，容许每条边相差 1 像素。各屏幕按最上方的应用决定顶栏显隐，等待 100 毫秒合并切换。守护进程在隐藏任务栏时临时启用 Windows 任务栏自动隐藏，退出或重新显示任务栏时还原。主副屏保留独立遮罩。守护进程不再遍历或调整应用窗口，也不再写入系统工作区。

保留 Win 键映射时，独立消息线程处理键盘钩子，通过窗口消息异步通知桌面。开启 **桌面与 Dock → 仅使用 Ctrl + Alt 快捷键** 可停用键盘钩子和系统开始菜单、搜索面板的接管，同时保留六组 RegisterHotKey 快捷键。输入法监测线程每秒检查一次，最近 350 毫秒内有键鼠输入时跳过本次查询。前台窗口、键盘布局和输入活动保持不变时，每 15 秒复查一次。第三方输入法只读取图标，不向编辑器查询中英文模式。诊断日志不记录输入文字、按键或最后输入时间。

preview.12 将顶栏工作区预留限制在注册成功后。同一任务栏会话和屏幕位置下，Windows 对位置提交的回调不会持续触发相同的提交。诊断时检查 `menu.reservation` 的 `submitted` 字段和 `display.refresh` 的 `rebuild` 字段。显示器名称和镜像信息单独变化时保留窗口，分辨率、缩放和屏幕拓扑变化时重新布局。

在 **设置 → 鼠标与键盘 → 全局快捷键** 可以关闭所有全局快捷键，也可以只保留六组 Ctrl + Alt 快捷键。前一项会同时停止 Win 键映射。更改后仍可从顶栏或 Dock 菜单打开设置。检查 `hotkey.bindings` 和 `heartbeat` 中的 `hotkeys`、`keyboard_hook`，可确认本进程注册成功的快捷键数和钩子线程的安装状态。

启动前设置环境变量 `MAC_DESKTOP_FRAME_METRICS=1` 可记录启动台与 Dock 动画的帧间隔。查看 `frame.intervals` 的阶段名、采样数量、P95 和超过 25 毫秒的次数。这些是程序渲染回调的间隔，显示器实际呈现时间还会受到合成器与刷新率影响。

排查启动台卡顿时，先看 `launch.catalog` 的应用数和扫描耗时。开启帧诊断后，`launch.prepare` 记录等待应用列表的阶段，`launch.enter` 记录图标入场。一次启动台绘制用时达到 12 毫秒时，`frame.work` 会列出构建、布局、绘制回调和延迟处理的耗时，单位为微秒。切换自定义壁纸时，可用 `wallpaper.decode` 和 `glass.filter` 区分图片读取和玻璃处理。

排查 Dock 唤起时，按时间查看 `dock.probe`、`dock.click` 和 `dock.restore`。其中 `fresh_tray=true` 表示在常规扫描前补查到了托盘入口。`shell.open` 的 `accepted=true` 只表示 Windows 接受了打开请求。应用自行决定何时创建窗口，Windows 决定是否允许它获取前台焦点。

执行 `mac-desktop.exe --export-logs --no-open` 可静默导出，无需先启动桌面。可将环境变量 `MAC_DESKTOP_PROFILE` 指向独立测试目录。为了保护用户隐私，事件只记录指定的状态、错误类别、源码位置或系统错误码。日志不含内存转储。

## 从源码构建

在 Windows 上安装 Rustup、Visual Studio C++ 生成工具和 Windows SDK。项目使用 Rust 1.100.0 和 x64 MSVC 工具链。在仓库根目录的 PowerShell 7 中逐项执行以下命令。

```powershell
Push-Location -LiteralPath .\Arke-Tahoe-Glass\Arke
cargo build --locked --profile release-fast --bin arke --target-dir ..\..\build-arke
Pop-Location

Push-Location -LiteralPath .\Argus
$env:ARGUS_BUILD_METADATA = 'macdesktop.24'
cargo build --locked --profile quick -p argus-service --bins --target-dir ..\build-argus
cargo build --locked --profile quick -p argus --bin argus --target-dir ..\build-argus
Remove-Item Env:\ARGUS_BUILD_METADATA
Pop-Location

Push-Location -LiteralPath .\Desktop
cargo build --locked --profile dist --bin mac-desktop
cargo test --locked --profile dist --bin mac-desktop -- --test-threads=1
Pop-Location
```

构建产物分别位于 `build-arke\release-fast\arke.exe`、`build-argus\quick\argus.exe` 和 `Desktop\target\dist\mac-desktop.exe`。分发时将三个程序放在同一目录，并保留[许可证和归属说明](试用版/licenses)与 [Argus 说明](Argus/SOURCE.md)。

## 生成 Windows 发布包

在仓库根目录使用 PowerShell 7 和支持 Unicode 的 NSIS 3。先按上文构建 Arke 和 Argus，或通过 `-ArkeExe` 和 `-ArgusExe` 分别传入已验证的可执行文件。若 makensis 不在 PATH 中，可通过 `-MakeNsis` 指定路径。

```powershell
./Desktop/installer/Build-Release.ps1 -OutputRoot ./发布
```

脚本从 Desktop/Cargo.toml 获取版本，构建并测试桌面主程序，生成安装包、便携 ZIP 和 SHA256SUMS.txt。输出目录为 `<OutputRoot>/v<版本>`。已存在的版本不会覆盖。更新版本时请同步修改 Desktop/Cargo.lock 中的 mac-desktop 条目。打包脚本不签名，也不会发布到远程。

## 源码目录

| 目录 | 内容 |
| --- | --- |
| `Desktop` | Rust 桌面主程序、资源和测试 |
| `Argus` | 活动监视器、配色与窗口定制，详见 [来源与许可](Argus/SOURCE.md) |
| `Arke-Tahoe-Glass/Arke` | 随桌面分发的文件管理器和共用图标库 |
| `Arke` | 主程序引用的 UI 库、核心组件和 GPUI 修改版本 |
| `MAC-UI` | 主程序直接使用的 Rust 模块、图标及其来源说明 |

项目使用相对路径引用本地依赖，构建时请保留以上目录结构。
