# Remote Control Website Versions (`v1` – `v5`)

本分支存放 Remote Control 官网从早期到当前的 5 个完整源码版本（已排除 `node_modules`、`dist` 与本地测试截图 `artifacts`），方便对比和接手继续优化。

## 版本列表

| 目录 | 技术栈 | 来源 | 说明 |
|---|---|---|---|
| `v1-astro/` | Astro | 早期独立项目 | 2026 年 12 月初的 Astro 版本（含 `DESIGN.md`、`ARCHITECTURE.md`） |
| `v2-master/` | Vite + React 19 | `master` (`3d3b629`) | Vite + React 早期版（含 AgentScenario 多机与 MiraMotionField 动画） |
| `v3-redesign/` | Vite + React 19 | `redesign` (`e79d4ac`) | 去方框改版前的原版快照（画质演示、卡片式传文件/游戏、Bento 网络区、卡片下载中心） |
| `v4-unbox/` | Vite + React 19 | `redesign-unbox` (`4752f15`) | 「去方框」整体改版（交替设备图文、文件飞行弧线、整宽路线图、隐私屏拖动对比、细线下载栏、底部一行开源链接） |
| `v5-latest/` | Vite + React 19 | `redesign-unbox` 最新工作区 | 在 `v4-unbox` 基础上继续迭代的最新版本（新增 `MobileDemo`、`ScreenshotLens`、`CopyButton` 及 SVG 插画等） |

## 本地运行

只拉取本分支（不拉主仓库历史）：

```bash
git clone -b website --single-branch https://github.com/Peteroooooooo/remote-control.git rc-website
cd rc-website/v5-latest   # 或切换任意版本目录
npm install
npm run dev               # 本地预览
npm run build             # 构建生产静态产物（输出到 dist/）
```
