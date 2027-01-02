# Remote Control 官网

独立的 Vite + React 首页。使用 `npm install` 和 `npm run dev` 启动 [本地预览](http://localhost:4173/)。`npm run build` 生成静态文件到 `dist/`。

## 首页体验

页面自上而下为：首屏下载与设备组合、[画质演示](http://localhost:4173/#features)、手机与平板、传文件与游戏场景、[Agent 协作](http://localhost:4173/#agent-scenario)（含命令行示例）、[网络、隐私与运维](http://localhost:4173/#network)、[下载中心](http://localhost:4173/#download-center)、[常见问题](http://localhost:4173/#faq) 和结尾下载。

- 在首屏选择平台。系统识别决定首次推荐，手动选择会保存为首选平台，并同步到下载中心和页尾。语言和外观默认跟随浏览器与系统。
- 导航高亮当前章节，滚动经过六机协作与命令行时保持全站配色。窄屏下可用 Esc 关闭菜单，也可按 Tab 跳到菜单链接。分段选择器共用 `src/useSegment.jsx`。
- 首屏设备组合在桌面宽度下随滚动展开。浏览器不支持滚动时间线或开启减少动态效果时，页面保持静态。画质演示由 `src/ClarityStory.jsx` 实现，画面由字符画、马赛克过渡到原图，角标数值是示意。短屏和减少动态效果模式直接显示原图。
- 在画质演示中，鼠标悬停在清晰画面上可放大局部。带放大镜按钮的图片支持全屏预览、点按放大、平移和适应窗口。关闭后焦点回到原按钮。
- `src/MobileDemo.jsx` 提供本地模拟。点选导播台的七个窗口后可返回。触控板模式先滑动光标再轻点，直接触控模式可点选文件夹、双指放大与平移。方向键移动光标，回车选择，Esc 重置。
- 文件传输、手柄和连接路径演示仅在可见时自动切换，手选后停止，点击播放可恢复。选中连接路径时光点只走一次，再次点选可重播。隐私屏支持滑动对比、两端预设和重置。开启减少动态效果时保留手动切换。
- 在 [Agent 演示](http://localhost:4173/#agent-scenario) 的「Skill 安装演示」中选择「插件」和「安装」，可返回六机分发演示。选择工位查看当前任务，Esc 关闭提示。命令行示例可用方向键、Home 和 End 切换。网页不会执行示例命令、安装插件或连接设备。
- [下载选择器](http://localhost:4173/#platforms) 和底部按钮共用正式发布清单。GitHub 响应按文件名和发布地址筛选，会话缓存 15 分钟。请求超时、限流或缺少资源时保留官方发布页链接。只有点击下载链接才会下载。
- Windows 和 Android 可直接下载。macOS 可选芯片，Linux 按运行环境和架构分组，iOS 和鸿蒙显示签名说明。选择器在窄屏贴底显示。命令与安装包链接共用 `src/CopyButton.jsx`，写入剪贴板成功才提示已复制，失败时显示可手动复制的文本。
- Windows 和 Android 主要使用客户端截图，Linux 标注通用桌面示例的来源。macOS、iOS、鸿蒙折叠屏导播台和中转终端使用示意界面。设备外框由 `src/DeviceFrame.jsx` 提供。Vite 会将 `public/` 内容复制到生产包，含私人消息或配对资料的原始截图应保留在公开目录之外。
- [首屏原始探索](docs/hero-explorations.md) 保留最初三种方向。首页当前采用单行标题、居中下载和设备组合。

## 本地验证

运行 `npm run build` 后，在已安装 Python Playwright 和 Chrome 的环境下执行以下命令。

```powershell
python scripts/check-interactions.py
```

脚本使用临时本地服务器和合成发布清单，覆盖菜单、焦点、放大、手势、六机协作、复制失败与成功、安装包分组、FAQ 键盘操作和动态切换减少动效。脚本拦截外部请求，无需下载客户端。

本地另有 `artifacts/` 测试资料和 Pillow 时，可运行完整的布局和设备测试。

```powershell
python artifacts/layout/check.py review
python artifacts/devices/scene-test.py review
```

布局测试使用保存的 GitHub 响应，覆盖 12 种宽度、两种语言、深浅色、平台选择、弹窗、主题偏好、设备识别和接口故障。设备测试验证多机动画、暂停和减少动态效果。

`artifacts/layout/before` 与 `v1` 至 `v4` 保存布局迭代。对比图、录屏和测试数据在 [final](artifacts/layout/final) 中。运行 `python artifacts/layout/record.py` 可以录制本地交互，需先启动开发服务器，并将 FFmpeg 加入 PATH。原始素材处理脚本为 `artifacts/layout/landscape.py`，需 NumPy 和 Pillow。手机大厅画面由 `python scripts/crop-hub.py <上游仓库 docs/images 目录>` 从上游 README 截图按原分辨率裁出。

## 字体

英文使用 Inter Variable（`@fontsource-variable/inter`，SIL OFL 1.1）。中文标题使用 `public/fonts/rc-display-sc.woff2`，它是 Noto Sans SC（SIL OFL 1.1）按页面标题字符裁出的子集，字重 500–700，约 42 KB。中文正文使用系统字体。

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
