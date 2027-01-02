# Remote Control Website Versions (`v1` – `v5`)

> **参考建议**：**仅推荐参考 `v2-master/` 与 `v5-latest/`**。其余版本（`v1-astro/`、`v3-redesign/`、`v4-unbox/`）仅作历史归档，**请勿参考**。

本分支存放 Remote Control 官网从早期到当前的 5 个完整源码版本（已排除 `node_modules`、`dist` 与本地测试截图 `artifacts`）。

## 版本列表

| 目录 | 参考建议 | 技术栈 | 来源 | 说明 |
|---|---|---|---|---|
| `v5-latest/` | **推荐参考** | Vite + React 19 | `redesign-unbox` 最新工作区 | 当前最新迭代版（在去方框版基础上新增 `MobileDemo`、`ScreenshotLens`、`CopyButton` 及 SVG 插画等） |
| `v2-master/` | **推荐参考** | Vite + React 19 | `master` (`3d3b629`) | Vite + React 早期版（含 AgentScenario 多机与 MiraMotionField 动画） |
| `v4-unbox/` | 请勿参考 | Vite + React 19 | `redesign-unbox` (`4752f15`) | 历史中间版本（已被 `v5-latest` 替代，请勿参考） |
| `v3-redesign/` | 请勿参考 | Vite + React 19 | `redesign` (`e79d4ac`) | 去方框改版前的卡片布局历史快照（请勿参考） |
| `v1-astro/` | 请勿参考 | Astro | 早期独立项目 | 2026 年 12 月初的 Astro 历史版本（请勿参考） |

## 本地运行

只拉取本分支（不拉主仓库历史）：

```bash
git clone -b website --single-branch https://github.com/Peteroooooooo/remote-control.git rc-website
cd rc-website/v5-latest   # 或 cd rc-website/v2-master
npm install
npm run dev               # 本地预览
npm run build             # 构建生产静态产物（输出到 dist/）
```
