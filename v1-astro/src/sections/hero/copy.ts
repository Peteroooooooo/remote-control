// Section hero copy: verbatim from DESIGN.md 3.1 as amended by section 8.1 (v0.5.7).
export const copy = {
  zh: {
    eyebrow: 'Windows 远程桌面 · 远程终端 · AI Agent',
    h1: '把另一台电脑放进这块屏幕',
    sub: '单个 exe，免安装、免账号。基于 Rust 与 iroh，默认打洞直连，同一局域网延迟 1~5 ms。装上 Skill 后，Claude Code 和 Codex 也能在你的其他 Windows 电脑上执行命令、传文件。',
    allPlatforms: '所有平台与国内镜像',
    meta: 'v{version} · {date} · AGPL-3.0',
    stats: [
      { value: '144 fps', label: '画面菜单最高档；自动帧率跟随主控端屏幕的刷新率' },
      { value: '1~5 ms', label: '同一局域网直连' },
      { value: '{size}', label: '一个 exe，免安装' },
      { value: '0', label: '个账号。设备靠本地密钥和连接码识别' },
    ],
    lobby: {
      title: 'Remote Control',
      me: '主力机', meStatus: '本机 · 在线',
      navDevices: '设备', navDevicesCount: '4', navSettings: '设置',
      relaysTitle: '自建中转', relayA: 'relay-a', relayAState: '已连', relayB: 'relay-b', relayBState: '备用',
      heading: '设备', copyCode: '复制本机连接码', paste: '粘贴对方连接码，加入设备列表',
      groups: [
        { title: '我的设备', note: '连入本机免确认', tier: 'mine', rows: [
          { name: '笔记本', status: '在线 · 9 ms · 直连', device: 'laptop', action: '控制', target: true } ] },
        { title: '信任设备', note: '连入本机需确认', tier: 'trusted', rows: [
          { name: '台式机', status: '在线 · 3 ms · 直连', device: 'desktop', action: '控制' },
          { name: '公司电脑', status: '无法连接', device: 'desktop', online: false, action: '查看原因' } ] },
        { title: '临时设备', note: '关窗口后移除', tier: 'temp', rows: [
          { name: '书房笔记本', status: '在线 · 1 ms · 直连 · 局域网', device: 'laptop', extra: '+ 记住', action: '控制' } ] },
      ],
    },
    desktop: {
      notepadTitle: 'README.md — 记事本',
      notepadLines: ['- 画面优先走两端直连', '- 剪贴板在会话内自动同步', '- 装上后台服务后，锁屏、登录界面与 UAC 弹窗下照常控制'],
      clock: '10:24',
    },
    badge: '直连 · 9 ms',
    banner: '「主力机」正在控制',
    bannerAction: '断开',
    termTitle: 'Agent 终端 · 主力机',
    termCommand: String.raw`remote-control exec 笔记本 --cwd 'D:\proj' 'git status --short'`,
    termOut: [' M src/main.rs', '?? build.log'],
    exitChip: 'exit 0',
    pause: '暂停动画', resume: '继续', replay: '重播',
    live: { arrived: '已连接笔记本：直连，9 ms（示意）', done: '命令完成，退出码 0' },
  },
  en: {
    eyebrow: 'Windows remote desktop · remote terminal · AI agents',
    h1: 'Put your other PC on this screen',
    sub: 'One portable exe with no installer and no account. Built with Rust and iroh, it hole-punches a direct connection by default and takes 1–5 ms on the same LAN. With the Skill installed, Claude Code and Codex can run commands and copy files on your other Windows PCs.',
    allPlatforms: 'All platforms and mirrors',
    meta: 'v{version} · {date} · AGPL-3.0',
    stats: [
      { value: '144 fps', label: 'Top of the picture menu; Auto follows the viewer screen’s refresh rate' },
      { value: '1–5 ms', label: 'Direct on the same LAN' },
      { value: '{size}', label: 'One portable exe' },
      { value: '0', label: 'accounts. Devices are identified by local keys and connection codes' },
    ],
    lobby: {
      title: 'Remote Control',
      me: 'Main PC', meStatus: 'This PC · Online',
      navDevices: 'Devices', navDevicesCount: '4', navSettings: 'Settings',
      relaysTitle: 'Private Relays', relayA: 'relay-a', relayAState: 'Active', relayB: 'relay-b', relayBState: 'Standby',
      heading: 'Devices', copyCode: 'Copy Connection Code', paste: 'Paste peer connection code to add device',
      groups: [
        { title: 'My Devices', note: 'Auto-accept incoming', tier: 'mine', rows: [
          { name: 'Laptop', status: 'Online · 9 ms · Direct', device: 'laptop', action: 'Control', target: true } ] },
        { title: 'Trusted Devices', note: 'Prompt on incoming', tier: 'trusted', rows: [
          { name: 'Desktop', status: 'Online · 3 ms · Direct', device: 'desktop', action: 'Control' },
          { name: 'Work PC', status: 'Unreachable', device: 'desktop', online: false, action: 'Details' } ] },
        { title: 'Temporary Devices', note: 'Removed when closed', tier: 'temp', rows: [
          { name: 'Study Laptop', status: 'Online · 1 ms · Direct · LAN', device: 'laptop', extra: '+ Remember', action: 'Control' } ] },
      ],
    },
    desktop: {
      notepadTitle: 'README.md — Notepad',
      notepadLines: ['- Video prefers direct P2P connection', '- Clipboard syncs automatically during the session', '- With Background Service installed, lock screen, sign-in & UAC prompts remain controllable'],
      clock: '10:24',
    },
    badge: 'Direct · 9 ms',
    banner: 'Main PC is controlling this PC',
    bannerAction: 'Disconnect',
    termTitle: 'Agent terminal · Main PC',
    termCommand: String.raw`remote-control exec laptop --cwd 'D:\proj' 'git status --short'`,
    termOut: [' M src/main.rs', '?? build.log'],
    exitChip: 'exit 0',
    pause: 'Pause animation', resume: 'Resume', replay: 'Replay',
    live: { arrived: 'Connected to Laptop: direct, 9 ms (illustrative)', done: 'Command finished, exit code 0' },
  },
} as const;
