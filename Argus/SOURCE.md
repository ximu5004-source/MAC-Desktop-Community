# Argus 活动监视器

本版基于 [Ray-lea/Argus 0.9.1](https://github.com/Ray-lea/Argus/tree/cb23ea3087b80a3883da607ca2cd9ab21f02e5e8) 构建。上游作者为 Argus contributors。原始许可证为 GNU AGPL 3.0 or later，详见同目录的 LICENSE 和 THIRD-PARTY-NOTICES.txt。

MAC Desktop 于 2026-12-18 修改了界面和桌面入口。窗口的关闭、最小化和最大化控件位于左上角，侧栏、工具栏、搜索框及表格使用统一的布局与深浅色配色。完整 Rust 源码位于 MAC Desktop 项目的 Argus 目录，构建方式见项目根目录的 README.md。界面改动集中在 src-gpui/src/frontend 目录下的 caption.rs、layout.rs、pages.rs、theme.rs、widgets.rs 和 tables/delegate.rs。

MAC Desktop 只在用户打开活动监视器时启动随附的 argus.exe。安装桌面不会将 Argus 注册为 Windows 默认任务管理器，也不会安装 Argus 特权服务。
