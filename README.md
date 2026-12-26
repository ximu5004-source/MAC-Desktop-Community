# MAC Desktop

本分支独立保存自研文件管理器（Files）和活动监视器（Activity），开发进度与验证范围见[功能对照](docs/verification.md)。使用 Arke 和 Argus 的正式版请查看 [main](https://github.com/ximu5004-source/MAC-Desktop-Community/tree/main)。

Windows 11 x64 上的 Rust 桌面环境。桌面、文件管理器和活动监视器可以一起使用，两个工具也能独立启动。当前开发版本为 **1.1.0-preview.3**。

[使用说明](docs/guide.md) · [功能对照与验证](docs/verification.md) · [文件接口](docs/files-api.md) · [组件来源](UPSTREAM.md) · [许可范围](LICENSING.md)

## 先试用

完整解压便携包，双击 **预览启动台.cmd**。预览保留 Windows 任务栏，使用独立的桌面配置。按 Esc 收起启动台，预览窗口有焦点时按 Ctrl + Q 退出。预览中的系统设置仍会操作本机。

要进入完整桌面，先退出其他桌面替代程序，再打开 `mac-desktop.exe`。右击 Dock 空白处进入设置。在「通用」中可以分别切换文件管理器、任务管理器和登录时启动。按 **Ctrl + Alt + Q** 或在设置中选择「退出」可返回 Windows 桌面。若关闭了全局快捷键，请使用设置退出。

个人设置默认保存在 `%LOCALAPPDATA%\MAC Desktop`。切换预览版本前建议退出三个程序并备份该目录。预览版安装器使用独立的程序目录，普通启动仍沿用用户配置。

## 功能

| 入口 | 可以完成的操作 |
| --- | --- |
| 菜单栏与灵动岛 | 查看待办、媒体和系统状态。在窗口最大化时，微信、企业微信和飞书的提醒分别停留 5 秒。点应用名称可尝试还原对应窗口。 |
| 桌面与 Dock | 选择整理框或堆叠，固定应用，查看窗口，映射文件夹。窗口最大化和无边框全屏分别处理。 |
| 启动台 | 切换我的应用与全部应用，搜索、翻页、拖动排序、建文件夹或拖到 Dock 固定。 |
| 设置 | 查找桌面选项与 Windows 设置，调整专注时段、触发角、菜单栏、墙纸、小组件、透明度与动态效果。 |
| 文件管理器 | 使用多标签和分栏、快速查看、组合搜索、本机名称索引、传输队列、压缩包、远程连接和文件占用查询。 |
| 活动监视器 | 浏览进程树、硬件指标、网络连接、服务、启动项与性能历史。可按需启用托盘、监视小窗和本机只读查询。 |

系统版本、设备、权限和应用是否公开通知都会影响可用功能。发行包附带可搜索的 `Windows设置清单.html`，标注每项的实际入口。已知差异与测试范围见[功能对照与验证](docs/verification.md) · [文件接口](docs/files-api.md)。

## 从源码构建

检出 `feature/native-files-activity` 分支。在 Windows 11 x64 上安装 Rustup、Visual Studio 的 C++ 桌面开发工具和 Windows SDK。仓库固定 Rust 1.100.0 和 `x86_64-pc-windows-msvc` 目标。从工作区根目录执行下列命令。首次构建需要下载依赖。

```powershell
cargo build --locked --workspace
cargo test --locked --workspace --features visual-tests -- --test-threads=1
cargo clippy --locked --workspace --all-targets --no-deps --features visual-tests
```

调试版程序生成在 `Desktop\target\debug`。要在本机单独打开预览，可在项目根目录执行下列命令。

```powershell
$previous = $env:MAC_DESKTOP_PROFILE
try {
    $env:MAC_DESKTOP_PROFILE = Join-Path $env:LOCALAPPDATA 'MAC Desktop\Preview'
    & '.\Desktop\target\debug\mac-desktop.exe' --preview --preserve-explorer --keep-taskbar --launchpad
} finally {
    $env:MAC_DESKTOP_PROFILE = $previous
}
```

要验证窗口和交互，请参阅[图形会话测试](docs/verification.md#重复执行交互验证)。这组测试由仓库的 `tools/Test-Desktop.ps1` 单独运行。

单独构建优化版本可执行 `cargo build --locked --profile dist --workspace`。三个可执行文件位于 `Desktop\target\dist`。保留它们在同一目录中，以便桌面调用两个配套工具。

### 生成安装包和便携包

使用 PowerShell 7.2 或更高版本、包含 COPYING 的完整 NSIS 发行包。已用 NSIS 3.13 测试。将下方示例路径换成本机的 `makensis.exe`，或将它加入 PATH 后省略 `-MakeNsis` 参数。

```powershell
& '.\Desktop\installer\Build-Release.ps1' -MakeNsis 'C:\Program Files (x86)\NSIS\makensis.exe'
```

脚本编译和测试工作区，生成离线说明、设置清单及依赖许可，输出安装程序、便携 ZIP 和 `SHA256SUMS.txt` 到 `发布\v1.1.0-preview.3`。脚本不会覆盖已存在的版本目录。重复打包时可用 `-OutputRoot` 指定其他输出目录。脚本不对程序签名。

## 源码结构

| 目录 | 用途 |
| --- | --- |
| [Desktop](Desktop) | 桌面与系统集成，生成 `mac-desktop.exe` |
| [Files](Files) | 文件窗口及供桌面调用的搜索库，生成 `desktop-files.exe` |
| [Activity](Activity) | 活动监视与诊断，生成 `desktop-activity.exe` |
| [DesktopKit](DesktopKit) | 公共控件、输入、图标、窗口与本机通信 |
| [Runtime](Runtime) | GPUI 与 AccessKit 的 Windows 补丁及上游许可 |
| [tools](tools) | 生成设置清单和第三方许可说明 |

## 许可

本分支中由 JONA 独立授权的内容使用 [MIT + NO CLAUDE License 1.0](LICENSE)，含特定使用和再分发限制。各第三方组件保留自己的许可。详见[许可范围](LICENSING.md)与[组件来源](UPSTREAM.md)。

[1.0.0](https://github.com/ximu5004-source/MAC-Desktop-Community/tree/f423374) 继续适用该版本的授权条款。
