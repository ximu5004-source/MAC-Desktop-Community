# Flow · MAC Desktop 1.0

40 秒的产品动效短片。1920 × 1080、60 fps，配乐为程序合成的 120 BPM 双声道音轨。工程采用 HyperFrames 与 GSAP，可编辑镜头、图层和时间线。画面按演示节奏编排，不能用于衡量软件操作速度。

## 本地渲染

推荐 Windows 11、Chrome、Node.js 22 或更新版本、FFmpeg 和 FFprobe。使用系统安装的 Bahnschrift 和 Microsoft YaHei UI。字体不随工程分发。进入 Motion 目录运行以下命令。

```powershell
npm ci
npm run check
npm run render
```

执行 `npm run preview` 可预览。音轨已包含在 assets 中。修改 score.py 后可在安装 NumPy 的环境中运行 `python score.py` 重新合成。wall.cjs 是演示壁纸生成器，在标准路径安装 Chrome 的 Windows 电脑上执行 `node wall.cjs` 生成 wall.png。已录制的界面不会自动切换壁纸。

## 素材与授权

- 原创镜头设计、排版、自绘波形、音乐和脚本采用 [GNU AGPL-3.0-only](LICENSE)。第三方依赖沿用各自许可，GSAP 脚本由本地安装的 npm 包提供。
- 界面素材来自独立配置的 MAC Desktop 窗口、启动台与设置渲染，包含演示账户和精选应用。玻璃控件按镜头分层，演示中调整了动画和画面构图。
- 分栏视图取自 [Arke 上游演示](../Arke-Tahoe-Glass/Arke/.github/assets/split-view-dark.webp)，活动监视器使用 [Argus](../Argus/SOURCE.md) 测试视图。标志、应用图标、界面及上游示例保留各自权利。详见[许可说明](../LICENSING.md)。