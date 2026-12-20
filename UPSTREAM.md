# MAC Desktop 1.0.0 源码出处

## Seelen UI 版本对照

| 核对项 | [v2.3.6 · b1ac670](https://github.com/eythaann/Seelen-UI/tree/b1ac670ab86738708d296dde42536f66f2be7d2e) | [MAC UI 来源记录所列版本 · 3907ad6](https://github.com/eythaann/Seelen-UI/tree/3907ad68c08a49f71a6649c7d5dc3e61e74623f8) |
| --- | --- | --- |
| Windows 夜间模式 | 全量存档中未检出 nightlight、bluelightreduction、CompactBinaryReader 或 cloudstore_unwrap 等标识 | 下表 7 个夜间模式辅助文件内容相同 |
| 默认播放设备 | [media/domain.rs](https://github.com/eythaann/Seelen-UI/blob/v2.3.6/src/background/modules/media/domain.rs) 包含 IPolicyConfig，和本项目音频接口最长有 48 行连续相同的代码。文件整体不同 | 音频接口文件内容相同 |
| GPU | 未找到同路径文件 | 未找到同路径文件 |

对照用于说明相同内容，不据此推断作者、移植先后或上游是否展示了同名界面。夜间模式指 Windows 屏幕色温，深色主题由外观设置控制。

桌面 [night.rs](Desktop/src/night.rs) 引用了 bond 和 cloudstore，[controls.rs](Desktop/src/controls.rs) 调用 night::get_enabled 和 night::set_enabled。[main.rs](Desktop/src/main.rs) 导入 audio_policy，[system.rs](Desktop/src/system.rs) 在 set_default 中使用 IPolicyConfig。[版本来源](MAC-UI/SOURCE-PROVENANCE.json) 和 [上游声明](MAC-UI/NOTICE.md) 随附。

## 编译依赖

[Desktop/Cargo.toml](Desktop/Cargo.toml) 直接链接 [arke-ui](Arke/crates/ui/Cargo.toml) 和 [desktop-app-icons](Arke-Tahoe-Glass/Arke/crates/app-icons/Cargo.toml)，两个工作区分别为 Arke 0.12.3 和 0.14.0。文件管理器可执行程序来自后者。Argus 是单独运行的程序，见 [Argus/SOURCE.md](Argus/SOURCE.md)。

## 对照文件

下列路径相对于源码中的 MAC-UI 目录，Git blob 以仓库换行规范计算。对照版本为 3907ad68c08a49f71a6649c7d5dc3e61e74623f8。

| 路径 | Git blob |
| --- | --- |
| [src/background/modules/system_settings/nightlight/bond/mod.rs](https://github.com/eythaann/Seelen-UI/blob/3907ad68c08a49f71a6649c7d5dc3e61e74623f8/src/background/modules/system_settings/nightlight/bond/mod.rs) | 5f1f6d266070ca9a03777b460155a38b5cd405ec |
| [src/background/modules/system_settings/nightlight/bond/reader.rs](https://github.com/eythaann/Seelen-UI/blob/3907ad68c08a49f71a6649c7d5dc3e61e74623f8/src/background/modules/system_settings/nightlight/bond/reader.rs) | d086efd9f9cad023cf12bd7a33ba662e8b049fb2 |
| [src/background/modules/system_settings/nightlight/bond/types.rs](https://github.com/eythaann/Seelen-UI/blob/3907ad68c08a49f71a6649c7d5dc3e61e74623f8/src/background/modules/system_settings/nightlight/bond/types.rs) | e3c6fe2b28dbff7082d735e1cdb6094785ce7ec8 |
| [src/background/modules/system_settings/nightlight/bond/value.rs](https://github.com/eythaann/Seelen-UI/blob/3907ad68c08a49f71a6649c7d5dc3e61e74623f8/src/background/modules/system_settings/nightlight/bond/value.rs) | f65bc3d389a49c2874ca50fdf48a6ac92152fd92 |
| [src/background/modules/system_settings/nightlight/bond/varint.rs](https://github.com/eythaann/Seelen-UI/blob/3907ad68c08a49f71a6649c7d5dc3e61e74623f8/src/background/modules/system_settings/nightlight/bond/varint.rs) | aeca69b2b95aa1857b8d3b5fd623eebe045b0013 |
| [src/background/modules/system_settings/nightlight/bond/writer.rs](https://github.com/eythaann/Seelen-UI/blob/3907ad68c08a49f71a6649c7d5dc3e61e74623f8/src/background/modules/system_settings/nightlight/bond/writer.rs) | b199765c562b9b467fda1a78a57db1c49524ccd7 |
| [src/background/modules/system_settings/nightlight/cloudstore.rs](https://github.com/eythaann/Seelen-UI/blob/3907ad68c08a49f71a6649c7d5dc3e61e74623f8/src/background/modules/system_settings/nightlight/cloudstore.rs) | 781602c92a42c8181ed720c018d5c8ca778e9baa |
| [src/background/windows_api/undocumented/audio_policy_config.rs](https://github.com/eythaann/Seelen-UI/blob/3907ad68c08a49f71a6649c7d5dc3e61e74623f8/src/background/windows_api/undocumented/audio_policy_config.rs) | 3b2a3b1b8c370822062cbed2bb72ea9359fd8292 |

## Arke 界面定制

Arke 原作者为 Koimsurai。文件管理器基于 [Arke v0.14.0](https://github.com/Koimsurai/Arke/tree/9b32d3f2f003e0d6b50d49cf118b2f1f237bfdfc)，JONA 负责本版本的 Tahoe 风格界面美化与桌面整合，包括导航、工具栏、文件夹外观和玻璃效果。桌面还直接使用 Arke 的 Windows 窗框代码。详见 Arke-Tahoe-Glass/Arke/NOTICE。默认工具开关只切换打开方式，不删除编译时的依赖。

本版发布页与对应源码位于 https://github.com/ximu5004-source/MAC-Desktop-Community/releases/tag/v1.0.0 。
