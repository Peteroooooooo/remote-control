import React, { useEffect, useState } from 'react'
import { DeviceFrame } from './DeviceFrame'
import { repo, releases, mirror } from './ReleaseDownload'
import { useSegment, SegIndicator } from './useSegment'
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

function Toggle({ label, items, value, onChange }) {
  const ref = useSegment([value, items.map(item => item.label).join('|')])
  return (
    <div className="pill-toggle" role="group" aria-label={label} ref={ref}>
      <SegIndicator />
      {items.map(item => (
        <button key={item.id} type="button" aria-pressed={value === item.id} onClick={() => onChange(item.id)}>
          {item.label}
        </button>
      ))}
    </div>
  )
}

function TransferScene({ zh }) {
  const [direction, setDirection] = useState('send')
  const [activeFile, setActiveFile] = useState(0)
  const [confirmed, setConfirmed] = useState(true)
  const [autoPlay, setAutoPlay] = useState(true)
  const items = transferItems[zh ? 'zh' : 'en']

  useEffect(() => {
    if (!autoPlay || !confirmed) return
    if (matchMedia('(prefers-reduced-motion: reduce)').matches) return
    const timer = setInterval(() => setActiveFile(v => (v + 1) % items.length), 3600)
    return () => clearInterval(timer)
  }, [autoPlay, confirmed, items.length])

  const active = items[activeFile]
  const directions = [
    { id: 'send', label: zh ? '电脑 → 手机' : 'Desktop → Phone' },
    { id: 'pull', label: zh ? '手机 → 电脑' : 'Phone → Desktop' },
  ]

  return (
    <article className="scene-card reveal" aria-labelledby="transfer-story-title">
      <div className="scene-copy">
        <span className="scene-tag">{zh ? '文件传输' : 'File transfer'}</span>
        <h3 id="transfer-story-title">{zh ? '文件，随手就到' : 'Files, right where you need them'}</h3>
        <p>
          {zh
            ? '6 端之间双向直传文件、文件夹和文本，不经网盘中转。接收前可以先确认，断线后从断点继续，锁屏或撤销授权时自动中断。'
            : 'Send files, folders and text between all six platforms without cloud staging. Approve incoming transfers, resume after a drop, and stop automatically on lock or revoke.'}
        </p>
        <Toggle label={zh ? '传输方向' : 'Transfer direction'} items={directions} value={direction}
          onChange={id => { setAutoPlay(false); setDirection(id) }} />
      </div>

      <div className="scene-stage transfer-stage" data-direction={direction} data-confirmed={confirmed}>
        <div className="transfer-node">
          <div className="transfer-node-head">
            <span className="status-dot" />
            <strong>{zh ? 'Studio 工作站' : 'Studio Desktop'}</strong>
            <small>Windows</small>
          </div>
          <div className="transfer-list">
            {items.map((item, idx) => (
              <button type="button" key={item.name} className={'transfer-row' + (activeFile === idx ? ' is-active' : '')}
                onClick={() => { setAutoPlay(false); setActiveFile(idx) }}>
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
          <div className="transfer-track"><span className="transfer-packet" key={`${direction}-${activeFile}`} /></div>
          <span className="transfer-badge">QUIC · {direction === 'send' ? '↓' : '↑'}</span>
        </div>

        <div className="transfer-node transfer-receiver">
          <div className="transfer-card-top">
            <small>
              {!confirmed
                ? (zh ? '等待对端确认接收' : 'Waiting for approval')
                : direction === 'send' ? (zh ? '手机正在接收' : 'Phone receiving') : (zh ? '正在发送到电脑' : 'Sending to desktop')}
            </small>
            <span className="transfer-pct">{confirmed ? `${active.pct}%` : (zh ? '待确认' : 'Paused')}</span>
          </div>
          <strong>{active.name}</strong>
          <div className="transfer-bar"><i style={{ '--pct': confirmed ? active.pct / 100 : 0.06 }} /></div>
          <div className="transfer-card-foot">
            <span>{active.size} · {confirmed ? (zh ? '端到端加密' : 'Encrypted') : (zh ? '已暂停' : 'Paused')}</span>
            <button type="button" className={'confirm-chip' + (confirmed ? ' is-accepted' : '')} aria-pressed={confirmed}
              onClick={() => setConfirmed(v => !v)}>
              {confirmed ? (zh ? '✓ 已确认接收' : '✓ Accepted') : (zh ? '点此确认' : 'Tap to accept')}
            </button>
          </div>
        </div>
      </div>
    </article>
  )
}

function GamingScene({ zh, ZoomButton }) {
  const [mode, setMode] = useState('gamepad')
  const modes = zh
    ? [
        { id: 'gamepad', label: '屏幕虚拟手柄', caption: 'Android 屏幕虚拟手柄：Xbox 360 布局，支持震动与自定义', src: '/assets/android-gamepad.webp' },
        { id: 'kbm', label: '虚拟键鼠', caption: 'Android 虚拟键鼠：FPS / MMO 预设、轮盘、连发与陀螺仪', src: '/assets/android-kbm.webp' },
      ]
    : [
        { id: 'gamepad', label: 'Virtual gamepad', caption: 'Android virtual Xbox 360 controller with haptics and custom layouts', src: '/assets/android-gamepad.webp' },
        { id: 'kbm', label: 'Keyboard & mouse', caption: 'Android virtual keyboard and mouse with presets, radial wheels and gyro', src: '/assets/android-kbm.webp' },
      ]
  const current = modes.find(m => m.id === mode)
  const points = zh
    ? ['最多 4 个实体 Xbox 手柄，支持震动', 'Android 外接键鼠时自动切换 3D 视角模式', '布局可导出分享码，换设备直接导入']
    : ['Physical Xbox passthrough, up to 4 controllers with rumble', 'Automatic 3D mouse capture with a physical mouse on Android', 'Share layouts with a code and import them on another device']

  return (
    <article className="scene-card reveal reveal-late" data-mode={mode} aria-labelledby="gaming-story-title">
      <div className="scene-copy">
        <span className="scene-tag">{zh ? '游戏与外设' : 'Gaming & peripherals'}</span>
        <h3 id="gaming-story-title">{zh ? '换个屏幕，继续游戏' : 'Keep playing on another screen'}</h3>
        <p>
          {zh
            ? '连接 Windows 游戏电脑，Windows、macOS、Android、iOS 都能直通实体 Xbox 手柄。Android 与鸿蒙另有屏幕虚拟手柄和虚拟键鼠。'
            : 'Connect to a Windows gaming PC and pass through a physical Xbox controller from Windows, macOS, Android or iOS. Android and HarmonyOS add on-screen gamepads and keyboard and mouse.'}
        </p>
        <Toggle label={zh ? '切换外设视图' : 'Switch peripheral view'} items={modes} value={mode} onChange={setMode} />
      </div>

      <figure className="scene-stage gaming-stage">
        <div className="galaxy">
          <DeviceFrame model="galaxy-s26-ultra">
            <div className="landscape-screen"><img key={current.id} src={current.src} alt={current.label} /></div>
          </DeviceFrame>
        </div>
        <figcaption>
          <span>{current.caption}</span>
          {ZoomButton && <ZoomButton source={current.src} text={current.label} zh={zh} />}
        </figcaption>
      </figure>

      <ul className="scene-points">
        {points.map(item => <li key={item}>{item}</li>)}
      </ul>
    </article>
  )
}

export function ScenesPair({ zh, ZoomButton }) {
  return (
    <section className="scenes" aria-labelledby="scenes-title">
      <div className="section-head is-center reveal">
        <span className="section-kicker">{zh ? '日常使用' : 'Everyday use'}</span>
        <h2 id="scenes-title">
          {zh ? <><span className="nobr">传文件、打游戏，</span><span className="nobr">一个应用就够</span></> : 'Files and games in the same app'}
        </h2>
      </div>
      <div className="scenes-grid">
        <TransferScene zh={zh} />
        <GamingScene zh={zh} ZoomButton={ZoomButton} />
      </div>
    </section>
  )
}

function LockIcon({ size = 16 }) {
  return (
    <svg viewBox="0 0 20 20" width={size} height={size} fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <rect x="4" y="9" width="12" height="8" rx="2" />
      <path d="M7 9V6.5a3 3 0 0 1 6 0V9" />
    </svg>
  )
}

export function CapabilityBento({ zh, ZoomButton }) {
  const [route, setRoute] = useState('direct')
  const [privacyOn, setPrivacyOn] = useState(true)

  const routes = zh
    ? [
        { id: 'direct', label: '直连优先', hop: 'QUIC 直连', mid: null, detail: '同一局域网或打洞成功时，两端直接建立加密通道，不经过任何中转。', latency: '点对点 · BBRv3' },
        { id: 'easytier', label: '内置 EasyTier', hop: 'EasyTier 虚拟组网', mid: 'EasyTier Mesh', detail: '6 端都内置 EasyTier。校园网、公司内网或对称 NAT 之间，开启即可互通。', latency: '6 端内置' },
        { id: 'relay', label: '自建中转', hop: '私有 rc-relay 中转', mid: 'rc-relay', detail: '单文件开源中转程序，只转发端到端加密后的数据，服务器由你自己掌控。', latency: '自有服务器' },
      ]
    : [
        { id: 'direct', label: 'Direct first', hop: 'Direct QUIC', mid: null, detail: 'On the same LAN or after a successful hole punch, both ends open an encrypted link with no relay in between.', latency: 'Peer to peer · BBRv3' },
        { id: 'easytier', label: 'EasyTier', hop: 'EasyTier mesh link', mid: 'EasyTier Mesh', detail: 'Built into all six apps. Turn it on to bridge campus networks, office LANs and symmetric NATs.', latency: 'All 6 platforms' },
        { id: 'relay', label: 'Self-hosted relay', hop: 'Private rc-relay', mid: 'rc-relay', detail: 'A single-binary open-source relay that forwards only end-to-end encrypted data, on a server you control.', latency: 'Your server' },
      ]
  const current = routes.find(r => r.id === route)

  return (
    <section className="capability" id="network" aria-labelledby="capability-title">
      <div className="section-head is-center reveal">
        <span className="section-kicker">{zh ? '网络、隐私与运维' : 'Network, privacy & fleet'}</span>
        <h2 id="capability-title">
          {zh ? <><span className="nobr">连接方式与设备，</span><span className="nobr">都由你掌握</span></> : 'Your network, your devices, your rules'}
        </h2>
        <p>
          {zh
            ? '基于 Rust 与 iroh 的端到端加密连接，不需要注册账号。直连、组网和自建中转按需切换，批量运维工具也内置在客户端里。'
            : 'End-to-end encrypted links built on Rust and iroh, with no account. Switch between direct, mesh and self-hosted relay, and manage many machines from the desktop client.'}
        </p>
      </div>

      <div className="bento">
        <article className="bento-cell cell-route reveal" data-route={route}>
          <div className="cell-copy">
            <span className="scene-tag">{zh ? '连接路径' : 'Connection path'}</span>
            <h3>{zh ? '直连不通，也有退路' : 'A way through when direct fails'}</h3>
            <p aria-live="polite">{current.detail}</p>
          </div>
          <Toggle label={zh ? '连接路径' : 'Connection path'} items={routes} value={route} onChange={setRoute} />
          <div className="network-topology">
            <div className="topo-node">
              <div className="topo-icon" aria-hidden="true">
                <svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round">
                  <rect x="6" y="2.5" width="12" height="19" rx="2.5" /><path d="M10.5 18.5h3" />
                </svg>
              </div>
              <strong>{zh ? '主控端' : 'Controller'}</strong>
              <small>QUIC · TLS 1.3</small>
            </div>
            <div className={'topo-link' + (current.mid ? ' is-two-hop' : '')}>
              {current.mid ? (
                <div className="topo-hops" key={route}>
                  <div className="topo-line"><span className="topo-pulse" /></div>
                  <div className="topo-mid-node"><i aria-hidden="true" /><span>{current.mid}</span></div>
                  <div className="topo-line"><span className="topo-pulse topo-pulse-b" /></div>
                </div>
              ) : (
                <>
                  <div className="topo-line"><span className="topo-pulse" key={route} /></div>
                  <div className="topo-pill">{current.hop}</div>
                </>
              )}
              <small>{current.latency} · {zh ? '全程端到端加密' : 'End\u2011to\u2011end encrypted'}</small>
            </div>
            <div className="topo-node">
              <div className="topo-icon" aria-hidden="true">
                <svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round">
                  <rect x="3" y="4" width="18" height="12" rx="2" /><path d="M8 20h8M12 16v4" />
                </svg>
              </div>
              <strong>{zh ? '被控电脑' : 'Host PC'}</strong>
              <small>Windows · macOS · Linux</small>
            </div>
          </div>
        </article>

        <article className="bento-cell cell-privacy reveal reveal-late" data-private={privacyOn}>
          <div className="cell-copy">
            <span className="scene-tag">Windows · macOS</span>
            <h3>{zh ? '一键隐私屏' : 'Privacy screen'}</h3>
            <p>{zh ? '遮住被控电脑的实体显示器并锁定本地键鼠，断开连接后自动锁屏。' : 'Blank the host monitor, lock its local keyboard and mouse, and lock the screen when you disconnect.'}</p>
          </div>
          <div className="privacy-monitor" aria-hidden="true">
            <div className="privacy-screen">
              <div className="live-mini-ui"><i /><i /><i /><i /></div>
              <div className="privacy-veil"><LockIcon size={22} /><span>{zh ? '远程会话进行中' : 'Remote session in progress'}</span></div>
            </div>
            <span className="privacy-stand" />
          </div>
          <button type="button" className="switch-row" role="switch" aria-checked={privacyOn} onClick={() => setPrivacyOn(v => !v)}>
            <span>{zh ? '隐私屏' : 'Privacy screen'}</span>
            <span className="switch-track"><i /></span>
          </button>
        </article>

        <article className="bento-cell cell-shot reveal">
          <div className="cell-head">
            <div className="cell-copy">
              <span className="scene-tag">{zh ? '客户端设置页' : 'Desktop settings'}</span>
              <h3>{zh ? '批量运维与 AI 集成' : 'Fleet tools & AI integration'}</h3>
              <p>{zh ? '一键安装或更新 AI Skill，同步自建中转列表，批量升级旧版设备，或导出免确认部署配置 deploy.toml。' : 'Install AI skills, sync relay lists, upgrade older machines in bulk or export a deploy.toml for unattended setup.'}</p>
            </div>
            {ZoomButton && <ZoomButton source="/assets/fleet-deploy-settings.png" text={zh ? '批量部署与 AI 集成设置界面' : 'Fleet deployment and AI settings'} zh={zh} />}
          </div>
          <div className="shot-frame">
            <img src="/assets/fleet-deploy-settings.png" width="940" height="624" loading="lazy" alt={zh ? 'Remote Control 批量运维与 AI 集成设置界面' : 'Remote Control fleet deployment and AI settings'} />
          </div>
        </article>

        <article className="bento-cell cell-shot cell-dark reveal reveal-late">
          <div className="cell-head">
            <div className="cell-copy">
              <span className="scene-tag">rc-relay · TUI</span>
              <h3>{zh ? '私有中转，状态一目了然' : 'Your relay, in plain view'}</h3>
              <p>{zh ? '支持 IPv4 / IPv6 双栈，在终端里查看连接码分组、信任状态与在线时长。' : 'IPv4 and IPv6 dual stack, with a terminal view of relay codes, trusted peers and uptime.'}</p>
            </div>
            {ZoomButton && <ZoomButton source="/assets/relay-tui.png" text={zh ? 'rc-relay 自建中转终端界面' : 'rc-relay terminal interface'} zh={zh} />}
          </div>
          <div className="shot-frame">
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
      <article key={key} className={'download-card' + (isCurrent ? ' is-current' : '')}>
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
    <section className="download-hub" id="download-center" aria-labelledby="download-hub-title">
      <div className="section-head-row reveal">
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
        <div className="download-grid reveal">{desktopKeys.map(renderCard)}</div>
      </div>

      <div className="hub-group">
        <div className="hub-group-label">{zh ? '移动端 · 专注主控电脑' : 'Mobile · Controller only'}</div>
        <div className="download-grid reveal">{mobileKeys.map(renderCard)}</div>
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
    <section className="faq-section" id="faq" aria-labelledby="faq-title">
      <div className="faq-head reveal">
        <span className="section-kicker">{zh ? '常见问题' : 'FAQ'}</span>
        <h2 id="faq-title">{zh ? <><span className="nobr">开始前，</span><span className="nobr">你可能想了解</span></> : 'Before you get started'}</h2>
        <p className="faq-sub">
          {zh
            ? '关于开源协议、跨网连接与 AI Skill 权限的常见说明。'
            : 'Common questions about licensing, networking and AI skill permissions.'}
        </p>
      </div>
      <div className="faq-list reveal">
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
