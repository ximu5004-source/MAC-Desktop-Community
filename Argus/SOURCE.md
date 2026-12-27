# MAC Desktop 活动监视器

基于 [Ray-lea/Argus v0.9.2](https://github.com/Ray-lea/Argus/tree/44461ebd2980238940e4406cdfa9691e69db6ed2)，原作者为 Argus contributors。代码保留 GNU AGPL 3.0 or later 及第三方声明，详见本目录的 LICENSE 和 THIRD-PARTY-NOTICES.txt。

JONA 于 2026-12-27 为 MAC Desktop 适配了窗口和桌面入口。左上角提供关闭、最小化和最大化控件。导航栏、设备列表、设置卡片、按钮、搜索框和表格使用统一的间距与深浅色配色。桌面传入目标页面时，已在运行的实例会还原窗口并切换到相应页面。

1.1.3 集成版参照 Arke 对齐窗口圆角和标题栏。外框、图表与遮罩的统一裁剪位于 vendor/gpui_platform_windows 和 vendor/gpui_renderer_d3d11，补丁说明见两处的 ARGUS-PATCHES.md。内部布局还调整了菜单、性能概览、紧凑表格与底部说明。

发布构建按应用标识区分测试配置与日常配置，避免将本机工程目录带入组件。源码位于 MAC Desktop 的 Argus 目录。界面改动主要集中在 src-gpui/src/frontend，窗口请求由 src-gpui/src 中的 Windows 平台和原生运行模块转交。构建方式见根目录 README.md。

桌面在用户打开活动监视器时按需启动 argus.exe。安装桌面不会注册替代 Windows 的默认任务管理器，也不会主动安装 Argus 特权服务。此版本为 MAC Desktop 集成构建，支持和问题反馈请使用 [MAC Desktop 项目](https://github.com/ximu5004-source/MAC-Desktop-Community)。
