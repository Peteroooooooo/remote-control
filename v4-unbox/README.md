# Remote Control 官网

独立的 Vite + React 首页。使用 `npm install` 和 `npm run dev` 启动 [本地预览](http://localhost:4173/)。`npm run build` 生成静态文件到 `dist/`。

## 首页体验

页面自上而下为：首屏下载与设备组合、[画质演示](http://localhost:4173/#features)、手机与平板、传文件与游戏场景、[Agent 协作](http://localhost:4173/#agent-scenario)（深色章节，含命令行示例）、[网络、隐私与运维](http://localhost:4173/#network)、[下载中心](http://localhost:4173/#download-center)、[常见问题](http://localhost:4173/#faq) 和结尾下载。

- 画质演示由 `src/ClarityStory.jsx` 实现。显示器在滚动区间内固定，画面随滚动从字符画、马赛克过渡到原图，角标同步显示分辨率、帧率和色度采样。减少动态效果时直接显示原图。
- 首屏设备组合在桌面宽度下随页面滚动展开，区块进入视口时淡入。两者都使用 CSS 滚动时间线，浏览器不支持或开启减少动态效果时保持静态。
- 传文件、游戏、网络与运维三段由 `src/InteractiveStories.jsx` 实现，图文左右交替排列，只有可点击元素和设备外框带边框。文件传输和连接路径进入视口后自动轮播，点击任一选项后停止；隐私屏可拖动分隔线对比被控显示器和远端画面。减少动态效果时不播放文件飞行和路径流动。
- 分段选择器共用 `src/useSegment.jsx` 的滑动背景。导航栏经过深色章节时自动切换为深色。
- 在首屏选平台，系统识别只决定首次推荐。用户手动选择后保存偏好。语言跟随浏览器，外观默认跟随系统，可在页脚恢复跟随系统。
- [下载选择器](http://localhost:4173/#platforms) 和底部按钮共用版本数据。客户端向 GitHub 查询正式发布清单，按资源名和发布地址筛选安装包。会话缓存有效期为 15 分钟，超时、限流或缺少对应资源时打开官方发布页。只有点击下载链接才会下载。
- Windows 和 Android 使用官方截图，Linux 使用标明来源的通用桌面展示。macOS、iOS 和鸿蒙使用示意界面。设备图层由 `src/DeviceFrame.jsx` 提供，展示和交互由 `src/ProductViews.jsx` 管理。手机可点放大镜查看截图并左右滑动。
- 在 [Agent 演示](http://localhost:4173/#agent-scenario) 的「Skill 安装演示」中选择「插件」和「安装」，可返回六台电脑的分发演示。界面示意依据发布版桌面端的 `lobby/ui/chrome.rs` 与 `lobby/ui/plugins.rs`。网页不会安装插件或连接真实设备。
- [首屏原始探索](docs/hero-explorations.md) 保留最初三种方向。首页当前采用单行标题、居中下载和设备组合。

## 本地验证

运行 `npm run build` 后，在已安装 Python Playwright、Pillow 和 Chrome 的环境下执行以下命令。

```powershell
python artifacts/layout/check.py review
python artifacts/devices/scene-test.py review
```

第一项在临时本地服务器上检查生产构建，使用保存的 GitHub 官方响应，覆盖 12 种宽度、两种语言、深浅色、平台选择、弹窗、主题偏好、设备识别和接口故障，测试时不会下载安装包。第二项验证多机动画、暂停和减少动态效果。

`artifacts/layout/before` 与 `v1` 至 `v4` 保存布局迭代。对比图、录屏和测试数据在 [final](artifacts/layout/final) 中。运行 `python artifacts/layout/record.py` 可以录制本地交互，需先启动开发服务器，并将 FFmpeg 加入 PATH。原始素材处理脚本为 `artifacts/layout/landscape.py`，需 NumPy 和 Pillow。手机大厅画面由 `python scripts/crop-hub.py <上游仓库 docs/images 目录>` 从上游 README 截图按原分辨率裁出。

## 字体

英文使用 Inter Variable（`@fontsource-variable/inter`，SIL OFL 1.1）。中文标题使用 `public/fonts/rc-display-sc.woff2`，它是 Noto Sans SC（SIL OFL 1.1）按页面标题字符裁出的子集，字重 500–700，约 34 KB。中文正文使用系统字体。

修改任何中文标题后需重建子集。启动开发服务器后运行 `python scripts/build-display-font.py`，脚本用本地 Chrome 打开页面，收集所有使用标题字体的字符，再从 Noto Sans SC 可变字体生成子集。默认读取 `C:/Windows/Fonts/NotoSansSC-VF.ttf`，也可依次传入页面地址和字体路径。需要 Python Playwright 与 fontTools（含 brotli）。

## 设备素材与本地预览

启动开发服务器后，打开 [空屏预览](http://localhost:4173/devices.html) 可切换 11 种正视机身。拖入或粘贴本地 PNG、JPEG、WebP 截图，可选择完整显示或等比铺满，并导出原始机身尺寸的 PNG。清空后导出透明设备图。预览工具只用于开发，Vite 的生产构建入口仍是 index.html。

本地素材清单和来源保留在 [devices.json](src/devices.json) 与 [device-sources.json](docs/device-sources.json)。发布使用这些品牌素材前需核对适用授权。Mate X8 外屏来自展开状态背面图的右半部。内屏原图裁切后为 550 × 568，建议在二倍像素密度下限制展示宽度为 275 CSS 像素。

```jsx
import { DeviceFrame } from './DeviceFrame'

<DeviceFrame model="mate-x8" />
<DeviceFrame model="windows-desktop">
  <img src="/assets/lobby-devices-light.png" alt="设备大厅" />
</DeviceFrame>
```

父容器指定展示宽度即可。组件按原图比例定位屏幕，保留摄像头及刘海遮挡。也可在子节点中传入 video 或 React 界面。运行 `python artifacts/devices/pack.py` 可从现有 WebP 与设备清单重建 PNG、总览和 ZIP，需要 Pillow 和中文字体。

## Agent 场景验证

[首页协作演示](http://localhost:4173/#agent-scenario) 使用独立的设备层和示意 UI。主控 iMac 展示 Claude Code，外围六个工位均为可被控的桌面端。演示只在进入视口后播放，支持手动切换和减少动态效果，不会连接设备。宽度不足 690 像素时，改为主机上下各三台电脑。

本次更改前的源文件、两轮对比和构建后截图分别保存在 artifacts/devices 下的 before、v1、v2 和 final。开发服务器运行时可执行 `python artifacts/devices/preview-test.py` 验证导出。运行 `npm run build` 后执行 `python artifacts/devices/scene-test.py final` 会用本地 Chrome 测试生产包并保存截图。测试需要 Python Playwright 与 Pillow。
