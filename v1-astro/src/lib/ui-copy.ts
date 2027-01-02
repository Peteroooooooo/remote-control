// Shared UI strings for nav, download CTA, footer, 404 and strings used by several sections.
// Copied verbatim from DESIGN.md 2.2, 2.3, 2.5 and 2.7. Do not edit here without editing
// DESIGN.md first (and facts.md for any product claim).
// Footer href tokens (DEMO, RELEASES, CNB, REPO, ISSUES, ANDROID_GUIDE, HOME_RELAY, RELAY_DOCS)
// are resolved in Footer.astro (DESIGN.md 2.5).

export const nav = {
  zh: {
    skip: '跳到正文',
    home: 'Remote Control 首页',
    links: [
      { href: '#desktop', label: '远程桌面' },
      { href: '#agent', label: 'AI Agent' },
      { href: '#mobile', label: '手机' },
      { href: '#network', label: '网络' },
      { href: '#relay', label: '自建中转' },
      { href: '#download', label: '下载' },
    ],
    menu: '菜单',
    langSwitch: 'EN',
    langSwitchLabel: 'Switch to English',
    stars: 'GitHub',
    starsLabel: 'GitHub 仓库，{n} 个 Star',
    starsLabelNoCount: 'GitHub 仓库',
    download: '下载',
  },
  en: {
    skip: 'Skip to content',
    home: 'Remote Control home',
    links: [
      { href: '#desktop', label: 'Desktop' },
      { href: '#agent', label: 'AI agents' },
      { href: '#mobile', label: 'Mobile' },
      { href: '#network', label: 'Network' },
      { href: '#relay', label: 'Relay' },
      { href: '#download', label: 'Download' },
    ],
    menu: 'Menu',
    langSwitch: '中文',
    langSwitchLabel: '切换到中文',
    stars: 'GitHub',
    starsLabel: 'GitHub repository, {n} stars',
    starsLabelNoCount: 'GitHub repository',
    download: 'Download',
  },
} as const;

export const cta = {
  zh: {
    windows: { label: '下载 Windows 版', meta: 'v{version} · {size} · 单 exe，免安装', mirror: '国内镜像（CNB）' },
    android: { label: '下载 Android 版', meta: 'v{version} · {size} · Android 10+ · arm64 · 只做主控', mirror: '国内镜像（CNB）' },
    ios: { label: 'iOS 预发布版', meta: 'ios-v{version} · {size} · 未签名，需侧载', more: '查看安装步骤' },
    other: {
      note: '电脑端目前只支持 Windows 10/11。这台电脑可以用 Docker 运行自建中转，手机和平板可以做主控。',
      windows: '下载 Windows 版',
      relay: '部署中转',
    },
  },
  en: {
    windows: { label: 'Download for Windows', meta: 'v{version} · {size} · single exe, no installer', mirror: 'CNB mirror (China)' },
    android: { label: 'Download for Android', meta: 'v{version} · {size} · Android 10+ · arm64 · controller only', mirror: 'CNB mirror (China)' },
    ios: { label: 'iOS prerelease', meta: 'ios-v{version} · {size} · unsigned, sideload required', more: 'See install steps' },
    other: {
      note: 'The desktop app runs on Windows 10/11 only. This computer can run the private relay in Docker, and phones and tablets can be controllers.',
      windows: 'Download for Windows',
      relay: 'Deploy a relay',
    },
  },
} as const;

export const footer = {
  zh: {
    oneLiner: '单 exe、P2P 直连优先的 Windows 远程桌面、终端与 AI Agent 跨设备控制工具',
    cols: [
      { title: '产品', links: [
        { label: '远程桌面', href: '#desktop' }, { label: 'AI Agent 与命令行', href: '#agent' },
        { label: '手机与平板', href: '#mobile' }, { label: '网络', href: '#network' },
        { label: '自建中转', href: '#relay' }, { label: '在线试一试（网页交互预览）', href: 'DEMO' } ] },
      { title: '下载', links: [
        { label: 'GitHub Releases', href: 'RELEASES' }, { label: 'CNB 国内镜像', href: 'CNB' },
        { label: '中转镜像 ghcr.io', href: '#relay' } ] },
      { title: '文档', links: [
        { label: 'README', href: 'REPO' }, { label: 'Android 使用指南', href: 'ANDROID_GUIDE' },
        { label: '家用中转指南', href: 'HOME_RELAY' }, { label: '中转文档', href: 'RELAY_DOCS' } ] },
      { title: '社区', links: [
        { label: 'GitHub', href: 'REPO' }, { label: 'Issues', href: 'ISSUES' },
        { label: 'LINUX DO', href: 'https://linux.do' } ] },
    ],
    license: 'AGPL-3.0 开源 · 源代码 github.com/Peteroooooooo/remote-control',
    stamp: 'exit 0 · 构建于 {built} · v{win} · ios-v{ios} · 版本数据来自 GitHub API',
    stampFallback: 'exit 0 · 构建于 {built} · v{win} · ios-v{ios} · 版本数据来自内置快照（2026-12-01）',
  },
  en: {
    oneLiner: 'Single-exe, P2P-first Windows remote desktop, terminal & AI Agent cross-device control tool',
    cols: [
      { title: 'Product', links: [
        { label: 'Remote desktop', href: '#desktop' }, { label: 'AI agents and CLI', href: '#agent' },
        { label: 'Phones and tablets', href: '#mobile' }, { label: 'Networking', href: '#network' },
        { label: 'Private relay', href: '#relay' }, { label: 'Online demo (interactive web preview)', href: 'DEMO' } ] },
      { title: 'Download', links: [
        { label: 'GitHub Releases', href: 'RELEASES' }, { label: 'CNB mirror (China)', href: 'CNB' },
        { label: 'Relay image on ghcr.io', href: '#relay' } ] },
      { title: 'Docs', links: [
        { label: 'README', href: 'REPO' }, { label: 'Android guide', href: 'ANDROID_GUIDE' },
        { label: 'Home relay guide', href: 'HOME_RELAY' }, { label: 'Relay docs', href: 'RELAY_DOCS' } ] },
      { title: 'Community', links: [
        { label: 'GitHub', href: 'REPO' }, { label: 'Issues', href: 'ISSUES' },
        { label: 'LINUX DO (Chinese community)', href: 'https://linux.do' } ] },
    ],
    license: 'Open source under AGPL-3.0 · Source github.com/Peteroooooooo/remote-control',
    stamp: 'exit 0 · built {built} · v{win} · ios-v{ios} · release data from the GitHub API',
    stampFallback: 'exit 0 · built {built} · v{win} · ios-v{ios} · release data from the built-in snapshot (2026-12-01)',
  },
} as const;

export const notFound = {
  code: 'exit 255',
  zh: { line: '连不上对方：没有回应（对方没开机、没联网、睡着了，或者找不到通路）', body: '这个页面不存在。', home: '回到首页' },
  en: { line: 'Could not connect to peer: no response (device may be powered off, offline, asleep, or unreachable)', body: 'This page does not exist.', home: 'Back to the home page' },
} as const;

export const shared = {
  zh: {
    illustration: '界面示意',
    illustrative: '示意',
    simulated: '模拟视图 · 包速放慢 100×',
    speed10: '×10 快进（仅演示）',
    speed1: '×1 实时',
    pause: '暂停',
    play: '播放',
    replay: '重播',
    step: '下一步',
    reset: '重置',
    copy: '复制',
    copied: '已复制',
    source: '源码',
    prerelease: '预发布',
    demo: '在线试一试',
    demoCaveat: '网页交互预览：大厅界面的网页模拟，不连接任何电脑。',
  },
  en: {
    illustration: 'Illustration',
    illustrative: 'illustrative',
    simulated: 'Simulated · packets slowed 100×',
    speed10: '×10 speed (demo only)',
    speed1: '×1 real time',
    pause: 'Pause',
    play: 'Play',
    replay: 'Replay',
    step: 'Next step',
    reset: 'Reset',
    copy: 'Copy',
    copied: 'Copied',
    source: 'source',
    prerelease: 'Prerelease',
    demo: 'Try the online demo',
    demoCaveat: 'Interactive web preview: a web mock-up of the lobby that connects to no computer.',
  },
} as const;
