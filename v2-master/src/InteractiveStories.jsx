import React, { useEffect, useState } from 'react'
import { DeviceFrame } from './DeviceFrame'
import { repo, releases, mirror } from './ReleaseDownload'
import './interactive-stories.css'

const transferItems = {
  zh: [
    { name: 'release-v1.5.6-arm64.zip', size: '18.4 MB', kind: 'archive', state: '断点续传 · 82%', pct: 82 },
    { name: 'ui-tokens.json', size: '42 KB', kind: 'code', state: '已校验 SHA-256', pct: 100 },
    { name: 'build-report.pdf', size: '3.2 MB', kind: 'doc', state: '接收确认通过', pct: 100 },
  ],
  en: [
    { name: 'release-v1.5.6-arm64.zip', size: '18.4 MB', kind: 'archive', state: 'Resumable · 82%', pct: 82 },
    { name: 'ui-tokens.json', size: '42 KB', kind: 'code', state: 'SHA-256 verified', pct: 100 },
    { name: 'build-report.pdf', size: '3.2 MB', kind: 'doc', state: 'Accepted on host', pct: 100 },
  ],
}

function FileGlyph({ kind }) {
  if (kind === 'code') {
    return (
      <span className="file-glyph kind-code" aria-hidden="true">
        <svg viewBox="0 0 20 20" width="15" height="15" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round">
          <path d="M7 6 3.5 10 7 14M13 6l3.5 4L13 14M11 4.5 9 15.5" />
        </svg>
      </span>
    )
  }
  if (kind === 'doc') {
    return (
      <span className="file-glyph kind-doc" aria-hidden="true">
        <svg viewBox="0 0 20 20" width="15" height="15" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round">
          <path d="M5 3h7l4 4v10a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1Z" />
          <path d="M12 3v4h4M7 11h6M7 14h4" />
        </svg>
      </span>
    )
  }
  return (
    <span className="file-glyph kind-archive" aria-hidden="true">
      <svg viewBox="0 0 20 20" width="15" height="15" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round">
        <rect x="3" y="4" width="14" height="12" rx="2.5" />
        <path d="M3 8.5h14M10 8.5v7.5" />
      </svg>
    </span>
  )
}

export function FileTransferStory({ zh }) {
  const [direction, setDirection] = useState('send')
  const [activeFile, setActiveFile] = useState(0)
  const [confirmed, setConfirmed] = useState(true)
  const [autoPlay, setAutoPlay] = useState(true)
  const items = transferItems[zh ? 'zh' : 'en']

  useEffect(() => {
    if (!autoPlay || !confirmed) return
    if (matchMedia('(prefers-reduced-motion: reduce)').matches) return
    const timer = setInterval(() => {
      setActiveFile(v => (v + 1) % items.length)
    }, 3600)
    return () => clearInterval(timer)
  }, [autoPlay, confirmed, items.length])

  const active = items[activeFile]
  const displayPct = confirmed ? active.pct / 100 : 0.06

  return (
    <section className="story-section transfer-story reveal-block" aria-labelledby="transfer-story-title">
      <div className="story-copy">
        <span className="section-kicker">{zh ? '文件传输' : 'File transfer'}</span>
        <h2 id="transfer-story-title">{zh ? '文件，随手就到' : 'Files, right where you need them'}</h2>
        <p>
          {zh
            ? '全 6 端支持双向直传文件、文件夹与文本。传输前支持接收确认，大文件中断后可断点续传，锁屏或撤权时自动中断保护。'
            : 'Send files, folders and text directly across all six platforms. Confirm incoming transfers, resume interrupted downloads and stop automatically if locked or revoked.'}
        </p>
        <div className="pill-toggle" role="group" aria-label={zh ? '传输方向' : 'Transfer direction'}>
          <button type="button" aria-pressed={direction === 'send'} onClick={() => { setAutoPlay(false); setDirection('send') }}>
            {zh ? '电脑 → 手机' : 'Desktop → Phone'}
          </button>
          <button type="button" aria-pressed={direction === 'pull'} onClick={() => { setAutoPlay(false); setDirection('pull') }}>
            {zh ? '手机 → 电脑' : 'Phone → Desktop'}
          </button>
        </div>
        <ul className="feature-points">
          <li>{zh ? '双向文件与文本直传，不经第三方网盘中转' : 'Direct two-way file and text transfers without cloud staging'}</li>
          <li>{zh ? '断点续传与离线队列，弱网中断自动恢复' : 'Resumable transfers and offline queue on unstable links'}</li>
          <li>{zh ? '接收确认与锁屏/撤权实时中断保护' : 'Approval prompt with automatic lock and revoke cutoff'}</li>
        </ul>
      </div>

      <div className="glass-stage glass-sheen transfer-stage" data-direction={direction} data-confirmed={confirmed ? 'true' : 'false'}>
        <div className="transfer-grid">
          <div className="transfer-node">
            <div className="transfer-node-head">
              <span className="status-dot" />
              <strong>{zh ? 'Studio 工作站' : 'Studio Desktop'}</strong>
              <small>Windows</small>
            </div>
            <div className="transfer-list">
              {items.map((item, idx) => (
                <button
                  type="button"
                  key={item.name}
                  className={'transfer-row' + (activeFile === idx ? ' is-active' : '')}
                  onClick={() => { setAutoPlay(false); setActiveFile(idx) }}
                >
                  <FileGlyph kind={item.kind} />
                  <span className="file-meta">
                    <b>{item.name}</b>
                    <small>{item.size} · {item.state}</small>
                  </span>
                </button>
              ))}
            </div>
          </div>

          <div className="transfer-lane" aria-hidden="true">
            <div className="transfer-track">
              <span className="transfer-packet" key={`${direction}-${activeFile}`} />
            </div>
            <span className="transfer-badge">
              <span className="dir-h">{direction === 'send' ? 'QUIC · →' : '← · QUIC'}</span>
              <span className="dir-v">{direction === 'send' ? 'QUIC · ↓' : '↑ · QUIC'}</span>
            </span>
          </div>

          <div className="transfer-node transfer-receiver">
            <div className="transfer-node-head">
              <span className="status-dot" />
              <strong>{zh ? '随身设备' : 'Mobile Device'}</strong>
              <small>6 {zh ? '端通用' : 'platforms'}</small>
            </div>
            <div className="transfer-card">
              <div className="transfer-card-top">
                <small>
                  {!confirmed
                    ? (zh ? '等待对端确认接收' : 'Waiting for approval')
                    : direction === 'send'
                      ? (zh ? '待接收文件' : 'Incoming file')
                      : (zh ? '发送至电脑' : 'Sending to host')}
                </small>
                <span className="transfer-pct">{confirmed ? `${active.pct}%` : (zh ? '待确认' : 'Paused')}</span>
              </div>
              <strong>{active.name}</strong>
              <div className="transfer-bar">
                <i style={{ '--pct': displayPct }} />
              </div>
              <div className="transfer-card-foot">
                <span>{active.size} · {confirmed ? (zh ? '端到端加密' : 'Encrypted') : (zh ? '已暂停等待确认' : 'Paused pending OK')}</span>
                <button
                  type="button"
                  className={'confirm-chip' + (confirmed ? ' is-accepted' : '')}
                  onClick={() => setConfirmed(v => !v)}
                >
                  {confirmed ? (zh ? '✓ 已确认接收' : '✓ Accepted') : (zh ? '等待确认' : 'Awaiting OK')}
                </button>
              </div>
            </div>
          </div>
        </div>
      </div>
    </section>
  )
}

export function GamingStory({ zh, ZoomButton }) {
  const [mode, setMode] = useState('gamepad')
  const [tilt, setTilt] = useState({ rx: 0, ry: 0 })
  const modes = zh
    ? [
        { id: 'gamepad', label: '屏幕虚拟手柄', caption: 'Android 屏幕虚拟手柄（Xbox 360，支持震动与自定义布局）', src: '/assets/android-gamepad.webp' },
        { id: 'kbm', label: '虚拟键鼠', caption: 'Android 虚拟键鼠（FPS / MMO 预设、轮盘、连发、陀螺仪）', src: '/assets/android-kbm.webp' },
      ]
    : [
        { id: 'gamepad', label: 'Virtual gamepad', caption: 'Android virtual Xbox 360 controller with haptics and custom layouts', src: '/assets/android-gamepad.webp' },
        { id: 'kbm', label: 'Virtual keyboard & mouse', caption: 'Android virtual keyboard and mouse with presets, radial wheels and gyro', src: '/assets/android-kbm.webp' },
      ]
  const current = modes.find(m => m.id === mode) || modes[0]
  const chips = zh
    ? ['实体 Xbox 手柄直通 · 最多 4 手柄与震动', 'Android 外接键鼠 3D 视角自动切换', '虚拟键鼠预设 · 轮盘 · 陀螺仪 · 布局分享码']
    : ['Physical Xbox passthrough · up to 4 controllers', 'Automatic 3D mouse capture on Android', 'Presets · radial wheels · gyro · share codes']

  const onTiltMove = e => {
    if (e.pointerType === 'touch') return
    if (matchMedia('(prefers-reduced-motion: reduce)').matches) return
    const rect = e.currentTarget.getBoundingClientRect()
    const nx = (e.clientX - rect.left) / rect.width - 0.5
    const ny = (e.clientY - rect.top) / rect.height - 0.5
    setTilt({ rx: (-ny * 6.5).toFixed(2), ry: (nx * 8).toFixed(2) })
  }

  return (
    <section className="gaming-spotlight glass-sheen reveal-block" data-mode={mode} aria-labelledby="gaming-story-title">
      <div className="gaming-spotlight-head">
        <span className="section-kicker">{zh ? '游戏与外设' : 'Gaming & peripherals'}</span>
        <h2 id="gaming-story-title">{zh ? '换个屏幕，继续游戏' : 'Keep playing on another screen'}</h2>
        <p>
          {zh
            ? '连接 Windows 游戏电脑，支持实体 Xbox 手柄直通（Windows、macOS、Android、iOS）。Android 与鸿蒙还内置屏幕虚拟手柄与虚拟键鼠，支持自定义布局与分享码。'
            : 'Connect to a Windows gaming PC with physical Xbox controller passthrough on Windows, macOS, Android and iOS. Android and HarmonyOS also include virtual gamepads, keyboards and mice.'}
        </p>
        <div className="pill-toggle" role="group" aria-label={zh ? '切换外设视图' : 'Switch peripheral view'}>
          {modes.map(item => (
            <button key={item.id} type="button" aria-pressed={mode === item.id} onClick={() => setMode(item.id)}>
              {item.label}
            </button>
          ))}
        </div>
      </div>

      <figure className="gaming-visual gaming-stage-wrap" onPointerMove={onTiltMove} onPointerLeave={() => setTilt({ rx: 0, ry: 0 })}>
        <div className="gaming-tilt-shell" data-parallax="-10" style={{ '--rx': `${tilt.rx}deg`, '--ry': `${tilt.ry}deg` }}>
          <div className="galaxy gaming-galaxy">
            <DeviceFrame model="galaxy-s26-ultra">
              <div className="landscape-screen">
                <img key={current.id} src={current.src} alt={current.label} />
              </div>
            </DeviceFrame>
          </div>
        </div>
        <figcaption>
          <span>{current.caption}</span>
          {ZoomButton && <ZoomButton source={current.src} text={current.label} zh={zh} />}
        </figcaption>
      </figure>

      <div className="gaming-float-badges" aria-label={zh ? '游戏外设特性' : 'Gaming peripheral highlights'}>
        {chips.map(item => (
          <span key={item} className="gaming-chip"><i aria-hidden="true" />{item}</span>
        ))}
      </div>
    </section>
  )
}

export function NetworkPrivacyStory({ zh, ZoomButton }) {
  const [route, setRoute] = useState('direct')
  const [privacyOn, setPrivacyOn] = useState(true)

  const routes = zh
    ? [
        { id: 'direct', label: '直连优先', hop: 'QUIC + BBRv3 直连', mid: null, detail: '同局域网或穿透成功时点对点直接建立加密通道，零中转延迟。', latency: '点对点直连' },
        { id: 'easytier', label: '内置 EasyTier', hop: 'EasyTier 虚拟组网', mid: 'EasyTier Mesh', detail: '全 6 端内置 EasyTier，跨校园网、公司内网或对称 NAT 一键互通。', latency: '全 6 端内置' },
        { id: 'relay', label: '自建中转', hop: '私有 rc-relay 中转', mid: 'rc-relay', detail: '单文件开源中转程序，仅转发端到端加密密文，流量完全由你掌控。', latency: '自有服务器' },
      ]
    : [
        { id: 'direct', label: 'Direct first', hop: 'Direct QUIC + BBRv3', mid: null, detail: 'Direct encrypted peer-to-peer link whenever LAN or hole punching succeeds.', latency: 'Direct P2P' },
        { id: 'easytier', label: 'Built-in EasyTier', hop: 'EasyTier mesh link', mid: 'EasyTier Mesh', detail: 'Built-in across all 6 platforms to bridge strict NATs and separate networks.', latency: 'All 6 platforms' },
        { id: 'relay', label: 'Self-hosted relay', hop: 'Private rc-relay', mid: 'rc-relay', detail: 'Open-source relay binary forwards only end-to-end encrypted packets.', latency: 'Your server' },
      ]

  const current = routes.find(r => r.id === route) || routes[0]

  return (
    <section className="story-section network-story reveal-block" aria-labelledby="network-story-title">
      <div className="story-copy">
        <span className="section-kicker">{zh ? '网络与隐私' : 'Network & privacy'}</span>
        <h2 id="network-story-title">{zh ? '连接方式，由你掌握' : 'Your network, your rules'}</h2>
        <p>
          {zh
            ? '基于 Rust 与 iroh 的端到端加密连接，无需注册账号。直连不通时可切换全 6 端内置 EasyTier 组网或自建中转服务器，配合信任设备列表与一键隐私屏保护现场安全。'
            : 'Built on Rust and iroh with end-to-end encryption and no account required. Fall back to built-in EasyTier or a self-hosted relay when needed, paired with trusted devices and a privacy screen.'}
        </p>
        <div className="pill-toggle" role="group" aria-label={zh ? '连接路径' : 'Connection path'}>
          {routes.map(item => (
            <button key={item.id} type="button" aria-pressed={route === item.id} onClick={() => setRoute(item.id)}>
              {item.label}
            </button>
          ))}
        </div>
        <p className="route-note" aria-live="polite">{current.detail}</p>
      </div>

      <div className="glass-stage glass-sheen network-stage" data-route={route}>
        <div className="network-topology">
          <div className="topo-node">
            <div className="topo-icon" aria-hidden="true">
              <svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round">
                <rect x="3" y="4" width="18" height="12" rx="2" />
                <path d="M2 20h20" />
              </svg>
            </div>
            <div className="topo-meta">
              <strong><span className="status-dot" />{zh ? '主控端' : 'Controller'}</strong>
              <small>QUIC · TLS 1.3</small>
            </div>
          </div>

          <div className={'topo-link' + (current.mid ? ' is-two-hop' : '')}>
            {current.mid ? (
              <div className="topo-hops" key={route}>
                <div className="topo-line topo-line-a">
                  <span className="topo-pulse" />
                </div>
                <div className="topo-mid-node">
                  <i aria-hidden="true" />
                  <span>{current.mid}</span>
                </div>
                <div className="topo-line topo-line-b">
                  <span className="topo-pulse topo-pulse-b" />
                </div>
              </div>
            ) : (
              <>
                <div className="topo-line">
                  <span className="topo-pulse" key={route} />
                </div>
                <div className="topo-pill">{current.hop}</div>
              </>
            )}
            <small>{current.latency} · {zh ? '全程端到端加密' : 'End-to-end encrypted'}</small>
          </div>

          <div className={'topo-node topo-host' + (privacyOn ? ' is-private' : '')}>
            <div className="host-mini-screen" aria-hidden="true">
              {privacyOn ? (
                <div className="privacy-veil">
                  <svg viewBox="0 0 20 20" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round">
                    <rect x="4" y="9" width="12" height="8" rx="2" />
                    <path d="M7 9V6.5a3 3 0 0 1 6 0V9" />
                  </svg>
                  <span>{zh ? '已遮屏' : 'Masked'}</span>
                </div>
              ) : (
                <div className="live-mini-ui">
                  <i /><i /><i />
                </div>
              )}
            </div>
            <div className="topo-meta">
              <strong><span className="status-dot" />{zh ? '被控电脑' : 'Host PC'}</strong>
              <small>{privacyOn ? (zh ? '本地屏幕已遮蔽' : 'Local monitor masked') : (zh ? '本地屏幕可见' : 'Local screen visible')}</small>
            </div>
          </div>
        </div>

        {route === 'relay' && (
          <div className="relay-preview-box">
            <div className="relay-preview-head">
              <span><i className="status-dot" aria-hidden="true" />{zh ? 'rc-relay 开源中转实时终端界面' : 'rc-relay self-hosted terminal monitor'}</span>
              {ZoomButton && <ZoomButton source="/assets/relay-tui.png" text="rc-relay TUI" zh={zh} />}
            </div>
            <img className="relay-preview-img" src="/assets/relay-tui.png" width="935" height="552" loading="lazy" alt={zh ? 'rc-relay 自建中转终端界面' : 'rc-relay terminal interface'} />
          </div>
        )}

        <div className="privacy-bar">
          <div>
            <strong>{zh ? '一键隐私屏（Windows / macOS）' : 'Privacy screen (Windows / macOS)'}</strong>
            <small>{zh ? '遮蔽远端实体显示器并锁定本地键鼠，断开后自动锁屏。' : 'Blank the remote monitor, lock local input and lock on disconnect.'}</small>
          </div>
          <button
            type="button"
            className={'switch-pill' + (privacyOn ? ' is-on' : '')}
            role="switch"
            aria-checked={privacyOn}
            onClick={() => setPrivacyOn(v => !v)}
          >
            <span>{privacyOn ? (zh ? '已开启' : 'On') : (zh ? '已关闭' : 'Off')}</span>
          </button>
        </div>
      </div>
    </section>
  )
}

export function FleetRelayBento({ zh, ZoomButton }) {
  return (
    <section className="fleet-bento reveal-block" aria-labelledby="fleet-bento-title">
      <div className="fleet-bento-head">
        <div>
          <span className="section-kicker">{zh ? '运维与自建中转' : 'Fleet ops & self-hosted relay'}</span>
          <h2 id="fleet-bento-title">{zh ? '管理多台电脑，一套界面搞定' : 'Manage a whole fleet in one place'}</h2>
          <p>
            {zh
              ? '除了点对点日常远控，客户端内置 AI Skill 一键配置、批量远程升级与 deploy.toml 导出，也能随时搭配开源 rc-relay 掌控自己的中转节点。'
              : 'Beyond everyday remote sessions, the desktop client includes one-click AI Skill setup, batch remote upgrades, deploy.toml export and a self-hosted rc-relay monitor.'}
          </p>
        </div>
      </div>

      <div className="bento-grid">
        <article className="bento-card glass-sheen">
          <div className="bento-card-top">
            <div className="bento-card-meta">
              <span className="bento-tag">{zh ? '真实客户端界面' : 'Desktop settings UI'}</span>
              <h3>{zh ? '批量远程运维与 AI 集成' : 'Fleet deployment & AI integration'}</h3>
              <p>
                {zh
                  ? '在设置页即可一键安装或更新 AI Skills，同步自建中转列表、批量升级旧版设备，或导出免确认批量部署配置。'
                  : 'Install AI Skills, sync relay lists across online machines, trigger batch upgrades or export deploy.toml directly from settings.'}
              </p>
            </div>
            {ZoomButton && <ZoomButton source="/assets/fleet-deploy-settings.png" text={zh ? '批量部署与 AI 集成设置界面' : 'Fleet deployment and AI settings'} zh={zh} />}
          </div>
          <div className="bento-pills">
            <span>{zh ? '配置 AI Skills' : 'AI Skills setup'}</span>
            <span>{zh ? '批量远程升级' : 'Batch upgrade'}</span>
            <span>{zh ? '仅被控模式' : 'Host-only mode'}</span>
            <span>deploy.toml</span>
          </div>
          <div className="bento-shot-frame">
            <img src="/assets/fleet-deploy-settings.png" width="940" height="624" loading="lazy" alt={zh ? 'Remote Control 批量运维与 AI 集成设置界面' : 'Remote Control fleet deployment and AI settings screenshot'} />
          </div>
        </article>

        <article className="bento-card bento-card-dark glass-sheen">
          <div className="bento-card-top">
            <div className="bento-card-meta">
              <span className="bento-tag">rc-relay · TUI</span>
              <h3>{zh ? '私有中转，实时可观测' : 'Self-hosted relay, live TUI'}</h3>
              <p>
                {zh
                  ? '单文件开源中转程序支持 IPv4 与 IPv6 双栈，在终端里直观查看连接码分组、信任状态与在线时长，仅转发端到端加密密文。'
                  : 'Single-binary open-source relay with IPv4/IPv6 support and a live TUI for relay codes, trusted peers and uptime while forwarding encrypted packets only.'}
              </p>
            </div>
            {ZoomButton && <ZoomButton source="/assets/relay-tui.png" text={zh ? 'rc-relay 自建中转终端界面' : 'rc-relay terminal interface'} zh={zh} />}
          </div>
          <div className="bento-pills">
            <span>QUIC · TLS 1.3</span>
            <span>{zh ? '分组连接码' : 'Grouped codes'}</span>
            <span>{zh ? '仅转发密文' : 'Encrypted only'}</span>
          </div>
          <div className="bento-shot-frame">
            <img src="/assets/relay-tui.png" width="935" height="552" loading="lazy" alt={zh ? 'rc-relay 自建中转终端界面' : 'rc-relay self-hosted terminal interface'} />
          </div>
        </article>
      </div>
    </section>
  )
}

export function DownloadHub({ zh, platform, onSelectPlatform, platforms, release, Icon }) {
  const [copiedKey, setCopiedKey] = useState('')
  const desktopKeys = ['windows', 'macos', 'linux']
  const mobileKeys = ['android', 'ios', 'harmony']
  const version = release?.tag || (zh ? '最新版本' : 'Latest')

  const copyLink = (key, url) => {
    if (navigator.clipboard?.writeText) {
      navigator.clipboard.writeText(url).catch(() => {})
    }
    setCopiedKey(key)
    window.setTimeout(() => {
      setCopiedKey(cur => (cur === key ? '' : cur))
    }, 1800)
  }

  const guideMap = {
    windows: repo + '#1-电脑互控windows--macos--linux',
    macos: repo + '/blob/main/docs/guides/macos.md',
    linux: repo + '/blob/main/apps/remote-control/src/linux/PACKAGING.md',
    android: repo + '/blob/main/docs/guides/android.md',
    ios: repo + '/blob/main/docs/guides/' + (zh ? 'ios.md' : 'ios.en.md'),
    harmony: repo + '#2-手机--平板控制电脑android--ios--harmonyos-next',
  }

  const renderCard = key => {
    const info = platforms[key]
    const pkgs = release?.packages?.[key] || []
    const isCurrent = platform === key
    const label = zh && key === 'harmony' ? '鸿蒙 NEXT' : info.label
    const primaryHref = pkgs[0]?.href || releases + '/latest'

    return (
      <article key={key} className={'download-card glass-sheen' + (isCurrent ? ' is-current' : '')}>
        <div className="download-card-head">
          <div className="download-card-title">
            <span className="platform-icon-box" aria-hidden="true">
              {Icon && <Icon name={info.icon} size={20} />}
            </span>
            <div>
              <h3>{label}</h3>
              <small>{info.system}</small>
            </div>
          </div>
          {isCurrent && <span className="current-tag">{zh ? '当前设备' : 'This device'}</span>}
        </div>
        <p className="download-card-desc">{info[zh ? 'zh' : 'en']}</p>
        <div className="download-card-files">
          {pkgs.length > 0 ? (
            pkgs.slice(0, 3).map(file => (
              <a key={file.name} href={file.href} className="pkg-link">
                <span>{file.arch}{file.kind ? ` · ${file.kind}` : ''}</span>
                <small>{file.size} MB ↓</small>
              </a>
            ))
          ) : (
            <a href={primaryHref} target="_blank" rel="noreferrer" className="pkg-link">
              <span>{zh ? '前往 GitHub Releases 获取' : 'Download on GitHub Releases'}</span>
              <small>↗</small>
            </a>
          )}
        </div>
        <div className="download-card-foot">
          <button
            type="button"
            className="link-btn"
            onClick={() => {
              onSelectPlatform(key)
              document.getElementById('platforms')?.scrollIntoView({ behavior: 'smooth', block: 'center' })
            }}
          >
            {isCurrent ? (zh ? '当前首选平台' : 'Selected') : (zh ? '设为首选平台' : 'Set as primary')}
          </button>
          <div className="download-card-actions">
            {mobileKeys.includes(key) && (
              <button
                type="button"
                className={'copy-link-btn' + (copiedKey === key ? ' is-copied' : '')}
                onClick={() => copyLink(key, primaryHref)}
              >
                {copiedKey === key
                  ? (zh ? '已复制链接' : 'Copied')
                  : (zh ? '复制下载链接' : 'Copy link')}
              </button>
            )}
            <a href={guideMap[key]} target="_blank" rel="noreferrer">
              {zh ? '安装说明 ↗' : 'Setup guide ↗'}
            </a>
          </div>
        </div>
      </article>
    )
  }

  return (
    <section className="download-hub reveal-block" id="download-center" aria-labelledby="download-hub-title">
      <div className="section-head-row">
        <div>
          <span className="section-kicker">{zh ? '下载中心' : 'Download center'}</span>
          <h2 id="download-hub-title">{zh ? '全平台官方发行版' : 'Official builds for every platform'}</h2>
          <p className="hub-sub">
            {zh
              ? `当前发行版本 ${version} · 所有安装包直接来自官方 GitHub Releases，同步提供国内 CNB 镜像。`
              : `Current release ${version} · All packages come directly from official GitHub Releases with a CNB mirror.`}
          </p>
        </div>
        <div className="hub-channels">
          <a className="secondary-button" href={releases} target="_blank" rel="noreferrer">
            GitHub Releases
          </a>
          <a className="secondary-button" href={mirror} target="_blank" rel="noreferrer">
            {zh ? '国内 CNB 镜像' : 'CNB Mirror'}
          </a>
        </div>
      </div>

      <div className="hub-group">
        <div className="hub-group-label">{zh ? '桌面端 · 三端互控' : 'Desktop · Host & controller'}</div>
        <div className="download-grid">{desktopKeys.map(renderCard)}</div>
      </div>

      <div className="hub-group">
        <div className="hub-group-label">{zh ? '移动端 · 专注主控电脑' : 'Mobile · Controller only'}</div>
        <div className="download-grid">{mobileKeys.map(renderCard)}</div>
      </div>

      <p className="hub-notice">
        {zh
          ? '升级说明：大版本迭代不保证向后兼容，升级时请将所有桌面端、移动端及自建中转（rc-relay）同步更新至同一版本。'
          : 'Upgrade note: major releases are not guaranteed to be backward compatible. Update all desktop, mobile and self-hosted rc-relay instances together.'}
      </p>
    </section>
  )
}

const faqItems = {
  zh: [
    ['需要注册账号或付费吗？', '不需要。Remote Control 采用 AGPL-3.0 开源协议，完全免费且无需注册账号，通过设备密钥与一次性配对码建立信任连接。'],
    ['手机和平板可以被电脑远程控制吗？', '不可以。Windows、macOS、Linux 三端支持互相控制；Android、iOS、HarmonyOS NEXT 仅作为主控端用于控制电脑。'],
    ['跨网或公司内网直连不通怎么办？', '全 6 端均内置 EasyTier 虚拟组网，开启后即可穿透复杂 NAT；也可以部署开源的 rc-relay 自建私有中转服务器。'],
    ['如何让 Claude Code 或 Codex 控制其他电脑？', '在主控电脑的 Remote Control 中进入「设置 → AI 集成」一键安装 Skill，即可在 Claude Code 或 Codex 中直接执行截屏、控件操作、远程命令与文件传输。'],
    ['iOS 和鸿蒙版为什么需要自签安装？', '目前 iOS（IPA）与 HarmonyOS NEXT（HAP）尚未上架官方应用商店，可通过 AltStore / SideStore 官方源或 DevEco Studio 自签安装。'],
  ],
  en: [
    ['Do I need an account or subscription?', 'No. Remote Control is open source under AGPL-3.0, free to use and requires no account. Devices pair directly with cryptographic keys and one-time codes.'],
    ['Can a computer control my phone or tablet?', 'No. Windows, macOS and Linux can control each other. Android, iOS and HarmonyOS NEXT act as controllers only.'],
    ['What if direct peer-to-peer connections are blocked?', 'All six platforms include built-in EasyTier mesh networking. You can also host your own open-source rc-relay server.'],
    ['How do I connect Claude Code or Codex?', 'Open Settings → AI Integration in the desktop app and install the Remote Control skill to run remote commands, transfer files and automate desktop UI.'],
    ['Why do iOS and HarmonyOS require self-signing?', 'iOS (IPA) and HarmonyOS NEXT (HAP) builds are currently distributed outside app stores. Install via the official AltStore/SideStore source or DevEco Studio.'],
  ],
}

export function FaqSection({ zh }) {
  const [openIndex, setOpenIndex] = useState(0)
  const items = faqItems[zh ? 'zh' : 'en']

  return (
    <section className="faq-section reveal-block" id="faq" aria-labelledby="faq-title">
      <div className="faq-head">
        <span className="section-kicker">{zh ? '常见问题' : 'FAQ'}</span>
        <h2 id="faq-title">{zh ? '开始前，你可能想了解' : 'Before you get started'}</h2>
        <p className="faq-sub">
          {zh
            ? '关于开源协议、跨网连接与 AI Skill 权限的常见说明。'
            : 'Common questions about licensing, networking and AI skill permissions.'}
        </p>
      </div>
      <div className="faq-list">
        {items.map(([q, a], idx) => {
          const open = openIndex === idx
          return (
            <div key={q} className={'faq-item' + (open ? ' is-open' : '')}>
              <button
                type="button"
                className="faq-trigger"
                aria-expanded={open}
                onClick={() => setOpenIndex(open ? -1 : idx)}
              >
                <span>{q}</span>
                <i aria-hidden="true" />
              </button>
              <div className="faq-panel" hidden={!open}>
                <p>{a}</p>
              </div>
            </div>
          )
        })}
      </div>
    </section>
  )
}
