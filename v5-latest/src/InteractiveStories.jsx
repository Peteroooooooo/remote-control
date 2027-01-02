import React, { useEffect, useRef, useState } from 'react'
import { DeviceFrame } from './DeviceFrame'
import { releases, mirror, ReleaseDownload, installGuide } from './ReleaseDownload'
import { CopyButton } from './CopyButton'
import { useSegment, SegIndicator } from './useSegment'
import './interactive-stories.css'

const transferItems = {
  zh: [
    { name: 'design-kit.zip', size: '18.4 MB', kind: 'archive', state: '断点续传 · 82%', pct: 82 },
    { name: 'ui-tokens.json', size: '42 KB', kind: 'code', state: '已校验 SHA-256', pct: 100 },
    { name: 'build-report.pdf', size: '3.2 MB', kind: 'doc', state: '接收确认通过', pct: 100 },
  ],
  en: [
    { name: 'design-kit.zip', size: '18.4 MB', kind: 'archive', state: 'Resuming · 82%', pct: 82 },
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

// The progress bar is the clock. Pausing it keeps the current example and its remaining time in sync.
function useDemoPlayback() {
  const ref = useRef(null)
  const [visible, setVisible] = useState(false)
  const [reduced, setReduced] = useState(() => matchMedia('(prefers-reduced-motion: reduce)').matches)
  const [auto, setAuto] = useState(true)
  useEffect(() => {
    const motion = matchMedia('(prefers-reduced-motion: reduce)')
    let inView = false
    const update = () => {
      setVisible(inView && !document.hidden)
      setReduced(motion.matches)
    }
    const watch = new IntersectionObserver(([entry]) => {
      inView = entry.intersectionRatio >= 0.35
      update()
    }, { threshold: 0.35 })
    watch.observe(ref.current)
    document.addEventListener('visibilitychange', update)
    motion.addEventListener('change', update)
    return () => {
      watch.disconnect()
      document.removeEventListener('visibilitychange', update)
      motion.removeEventListener('change', update)
    }
  }, [])
  return { ref, visible, reduced, playing: auto && !reduced, setAuto }
}

function PlaybackButton({ demo, zh, name, onPlay }) {
  if (demo.reduced) return null
  const label = demo.playing ? (zh ? '暂停演示' : 'Pause demo') : (zh ? '自动演示' : 'Play demo')
  return (
    <button type="button" className="story-playback" aria-label={label + ' · ' + name}
      onClick={() => {
        if (!demo.playing) onPlay?.()
        demo.setAuto(!demo.playing)
      }}>
      <svg width="14" height="14" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">
        <path d={demo.playing ? 'M3 2h4v12H3zm6 0h4v12H9z' : 'M4 2v12l10-6Z'} />
      </svg>
      {label}
    </button>
  )
}

function TransferScene({ zh }) {
  const [direction, setDirection] = useState('send')
  const [activeFile, setActiveFile] = useState(0)
  const [confirmed, setConfirmed] = useState(true)
  const demo = useDemoPlayback()
  const [replay, setReplay] = useState(0)
  const items = transferItems[zh ? 'zh' : 'en']
  const takeOver = () => {
    demo.setAuto(false)
    setReplay(n => n + 1)
  }
  const active = items[activeFile]
  const directions = [
    { id: 'send', label: zh ? '电脑 → 手机' : 'Desktop → Phone' },
    { id: 'pull', label: zh ? '手机 → 电脑' : 'Phone → Desktop' },
  ]
  const phoneStatus = !confirmed ? (zh ? '等待确认接收' : 'Awaiting approval')
    : active.pct === 100 ? (zh ? '传输完成' : 'Transfer complete')
    : direction === 'send' ? (zh ? '手机正在接收' : 'Receiving') : (zh ? '正在发送到电脑' : 'Sending')

  return (
    <article className="scene-row" aria-labelledby="transfer-story-title">
      <div className="scene-copy reveal">
        <span className="scene-tag">{zh ? '文件传输' : 'File transfer'}</span>
        <h3 id="transfer-story-title">{zh ? '文件，随手就到' : 'Files, right where you need them'}</h3>
        <p>
          {zh
            ? '六个平台都能互传文件、文件夹和文本，无需经过网盘。接收前可以先确认，断线后从断点继续，锁屏或撤销授权时自动中断。'
            : 'Send files, folders and text between all six platforms without cloud staging. Approve incoming transfers, resume after a drop, and stop automatically on lock or revoke.'}
        </p>
        <div className="scene-stats">
          <p><strong>6{zh && <em>端</em>}</strong><small>{zh ? '双向互传' : 'platforms, both ways'}</small></p>
          <p><strong>0</strong><small>{zh ? '网盘中转' : 'cloud staging'}</small></p>
        </div>
        <Toggle label={zh ? '传输方向' : 'Transfer direction'} items={directions} value={direction}
          onChange={id => { takeOver(); setDirection(id) }} />
      </div>

      <figure className="scene-visual transfer-visual reveal" ref={demo.ref} data-visible={demo.visible}
        data-direction={direction} data-confirmed={confirmed}>
        <div className="tf-laptop">
          <DeviceFrame model="windows-laptop">
            <div className="tf-desktop">
              <div className="tf-window">
                <div className="tf-window-head">
                  <span className="status-dot" />
                  <strong>{zh ? 'Studio 工作站' : 'Studio Desktop'}</strong>
                  <small>Windows</small>
                </div>
                {items.map((item, idx) => (
                  <button type="button" key={item.name} className={'tf-row' + (activeFile === idx ? ' is-active' : '')}
                    aria-pressed={activeFile === idx} onClick={() => { takeOver(); setActiveFile(idx) }}>
                    <FileGlyph kind={item.kind} />
                    <span className="file-meta">
                      <b>{item.name}</b>
                      <small>{item.size} · {activeFile === idx && !confirmed ? phoneStatus : item.state}</small>
                    </span>
                    {demo.playing && activeFile === idx && <span className="story-countdown" aria-hidden="true"
                      onAnimationEnd={() => setActiveFile(v => (v + 1) % items.length)} />}
                  </button>
                ))}
              </div>
            </div>
          </DeviceFrame>
        </div>

        <div className="tf-phone">
          <DeviceFrame model="iphone-17">
            <div className="tf-receive">
              <small>{phoneStatus}</small>
              <div className="tf-ring" style={{ '--pct': confirmed ? active.pct / 100 : 0.06 }}>
                <svg viewBox="0 0 100 100" aria-hidden="true">
                  <circle cx="50" cy="50" r="42" />
                  <circle cx="50" cy="50" r="42" pathLength="100" />
                </svg>
                <b>{confirmed ? `${active.pct}%` : (zh ? '待确认' : 'Paused')}</b>
              </div>
              <strong>{active.name}</strong>
              <span>{active.size} · {confirmed ? (zh ? '端到端加密' : 'Encrypted') : (zh ? '已暂停' : 'Paused')}</span>
              <button type="button" className={'confirm-chip' + (confirmed ? ' is-accepted' : '')} aria-pressed={confirmed}
                onClick={() => { takeOver(); setConfirmed(v => !v) }}>
                {confirmed ? (zh ? '✓ 已确认接收' : '✓ Accepted') : (zh ? '点此确认' : 'Tap to accept')}
              </button>
            </div>
          </DeviceFrame>
        </div>

        {/* The arc's control point sits at mid x, so x is linear in time and the CSS flight keyframes trace it exactly. */}
        <svg className="tf-arc" viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">
          <path d="M50 34 Q68.75 -26.6 87.5 54" />
        </svg>
        <span className="tf-flight" aria-hidden="true" key={`${activeFile}-${replay}`}>
          <span><FileGlyph kind={active.kind} /></span>
        </span>
        <figcaption className="story-meta">
          <span aria-live={demo.playing ? 'off' : 'polite'}>{active.name} · {confirmed ? active.state : phoneStatus}</span>
          <PlaybackButton demo={demo} zh={zh} name={zh ? '文件传输' : 'File transfer'}
            onPlay={() => { setConfirmed(true); setReplay(n => n + 1) }} />
        </figcaption>
      </figure>
    </article>
  )
}

function PadGlyph() {
  return (
    <svg viewBox="0 0 24 24" width="26" height="26" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M7.6 7h8.8a5 5 0 0 1 4.9 6l-.7 3.5a2.3 2.3 0 0 1-4 1.1L15 16H9l-1.6 1.6a2.3 2.3 0 0 1-4-1.1L2.7 13a5 5 0 0 1 4.9-6Z" />
      <path d="M7.5 10v3M6 11.5h3M15.6 10.6h.01M17.6 12.4h.01" />
    </svg>
  )
}

function GamingScene({ zh, ZoomButton }) {
  const [mode, setMode] = useState('gamepad')
  const demo = useDemoPlayback()
  const modes = zh
    ? [
        { id: 'gamepad', label: '屏幕虚拟手柄', caption: 'Android 虚拟手柄采用 Xbox 360 布局，支持震动和自定义', src: '/assets/android-gamepad.webp' },
        { id: 'kbm', label: '虚拟键鼠', caption: 'Android 虚拟键鼠支持 FPS / MMO 预设、轮盘、连发与陀螺仪', src: '/assets/android-kbm.webp' },
      ]
    : [
        { id: 'gamepad', label: 'Virtual gamepad', caption: 'Android virtual Xbox 360 controller with haptics and custom layouts', src: '/assets/android-gamepad.webp' },
        { id: 'kbm', label: 'Keyboard & mouse', caption: 'Android virtual keyboard and mouse with presets, radial wheels and gyro', src: '/assets/android-kbm.webp' },
      ]
  const current = modes.find(m => m.id === mode)
  const facts = zh
    ? ['Android 外接键鼠时自动切换 3D 视角模式', '布局可导出分享码，换设备直接导入']
    : ['Automatic 3D mouse capture with a physical mouse on Android', 'Share layouts with a code and import them on another device']

  return (
    <article className="scene-row is-flipped" data-mode={mode} aria-labelledby="gaming-story-title">
      <div className="scene-copy reveal">
        <span className="scene-tag">{zh ? '游戏与外设' : 'Gaming & peripherals'}</span>
        <h3 id="gaming-story-title">{zh ? '换个屏幕，继续游戏' : 'Keep playing on another screen'}</h3>
        <p>
          {zh
            ? '连接 Windows 游戏电脑，Windows、macOS、Android、iOS 都能直通实体 Xbox 手柄。Android 与鸿蒙另有屏幕虚拟手柄和虚拟键鼠。'
            : 'Connect to a Windows gaming PC and pass through a physical Xbox controller from Windows, macOS, Android or iOS. Android and HarmonyOS add on-screen gamepads and keyboard and mouse.'}
        </p>
        <Toggle label={zh ? '切换外设视图' : 'Switch peripheral view'} items={modes} value={mode} onChange={setMode} />
        <div className="pad-meter" ref={demo.ref} data-visible={demo.visible}>
          <strong>4</strong>
          <div>
            <span className="pad-row" aria-hidden="true">{[0, 1, 2, 3].map(i => <PadGlyph key={i} />)}</span>
            <small>{zh ? '个 Xbox 手柄可同时接入，支持震动' : 'Xbox controllers at once, with rumble'}</small>
          </div>
        </div>
        <ul className="scene-facts">
          {facts.map(item => <li key={item}>{item}</li>)}
        </ul>
      </div>

      <figure className="scene-visual gaming-visual reveal">
        <div className="galaxy">
          <DeviceFrame model="galaxy-s26-ultra">
            <div className="landscape-screen">
              {modes.map(item => <img key={item.id} src={item.src} loading="lazy" decoding="async"
                alt={item.label} aria-hidden={item.id !== mode} />)}
            </div>
          </DeviceFrame>
        </div>
        <figcaption>
          <span aria-live="polite">{current.caption}</span>
          {ZoomButton && <ZoomButton source={current.src} text={current.label} zh={zh} />}
        </figcaption>
      </figure>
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
      <TransferScene zh={zh} />
      <GamingScene zh={zh} ZoomButton={ZoomButton} />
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

const routeIcons = {
  direct: <path d="M4 12h16m-5-5 5 5-5 5" />,
  easytier: <><circle cx="6" cy="7" r="2.2" /><circle cx="18" cy="7" r="2.2" /><circle cx="12" cy="17.5" r="2.2" /><path d="M8.2 7h7.6M7.2 8.9l3.7 6.7m5.9-6.7-3.7 6.7" /></>,
  relay: <><rect x="4" y="4" width="16" height="6.5" rx="1.8" /><rect x="4" y="13.5" width="16" height="6.5" rx="1.8" /><path d="M8 7.25h.01M8 16.75h.01" /></>,
}

// Paths share the viewBox with the percentage-positioned nodes, so both stay aligned at any aspect ratio.
const routePaths = {
  easytier: 'M9 50 C 24 50, 30 14, 50 14 S 76 50, 91 50',
  direct: 'M9 50 L 91 50',
  relay: 'M9 50 C 24 50, 30 86, 50 86 S 76 50, 91 50',
}

// Use the actual SVG centerline, but keep the packet circular when the map changes aspect ratio.
function RoutePulse({ path, visible }) {
  const packet = useRef(null)
  const flight = useRef(null)
  useEffect(() => {
    const line = path.current
    if (!line || !packet.current.animate) return
    const length = line.getTotalLength()
    const points = Array.from({ length: 33 }, (_, i) => {
      const point = line.getPointAtLength(length * i / 32)
      return { left: point.x + '%', top: point.y + '%' }
    })
    const animation = packet.current.animate(points, { duration: 600, easing: 'cubic-bezier(.32,0,.26,1)' })
    flight.current = animation
    animation.pause()
    return () => animation.cancel()
  }, [path])
  useEffect(() => {
    const animation = flight.current
    if (!animation || animation.playState === 'finished') return
    if (visible) animation.play()
    else animation.pause()
  }, [visible])
  return <span ref={packet} className="route-pulse" aria-hidden="true" />
}

function RouteMap({ zh }) {
  const [route, setRoute] = useState('direct')
  const [replay, setReplay] = useState(0)
  const demo = useDemoPlayback()
  const line = useRef(null)
  const pulseKey = route + replay
  const routes = zh
    ? [
        { id: 'direct', label: 'QUIC 直连', detail: '同一局域网或打洞成功时，两端直接建立加密通道，不经过任何中转。', latency: '点对点 · BBRv3' },
        { id: 'easytier', label: 'EasyTier 组网', detail: '校园网或公司内网不便直连时，可用 EasyTier 将两端加入同一个虚拟网络。', latency: '6 端内置' },
        { id: 'relay', label: '自建 rc-relay', detail: '单文件开源中转程序，只转发端到端加密后的数据，服务器由你自己掌控。', latency: '自有服务器' },
      ]
    : [
        { id: 'direct', label: 'Direct QUIC', detail: 'On the same LAN or after a successful hole punch, both ends open an encrypted link with no relay in between.', latency: 'Peer to peer · BBRv3' },
        { id: 'easytier', label: 'EasyTier mesh', detail: 'Built into all six apps. Turn it on to bridge campus networks, office LANs and symmetric NATs.', latency: 'All 6 platforms' },
        { id: 'relay', label: 'Your rc-relay', detail: 'A single-binary open-source relay that forwards only end-to-end encrypted data, on a server you control.', latency: 'Your server' },
      ]
  const current = routes.find(r => r.id === route)

  return (
    <div className="route-band reveal" data-visible={demo.visible}>
      <div className="route-copy">
        <div>
          <span className="scene-tag">{zh ? '连接路径' : 'Connection path'}</span>
          <h3>{zh ? '直连不通，也有退路' : 'A way through when direct fails'}</h3>
        </div>
        <div className="route-details" aria-live={demo.playing ? 'off' : 'polite'}>
          {routes.map(r => <p key={r.id} aria-hidden={r.id !== route}>{r.detail}</p>)}
        </div>
      </div>

      <div className="route-map" data-route={route} ref={demo.ref}>
        <svg className="route-lines" viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">
          {routes.map(r => <path key={r.id} d={routePaths[r.id]} ref={route === r.id ? line : null}
            className={route === r.id ? 'is-active' : ''} />)}
        </svg>
        {!demo.reduced && <RoutePulse key={pulseKey} path={line} visible={demo.visible} />}

        <div className="route-end is-start">
          <span className="route-icon" aria-hidden="true">
            <svg viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
              <rect x="6" y="2.5" width="12" height="19" rx="2.5" /><path d="M10.5 18.5h3" />
            </svg>
          </span>
          <strong>{zh ? '主控端' : 'Controller'}</strong>
          <small>QUIC · TLS 1.3</small>
        </div>
        <div className="route-end is-end">
          <span className="route-icon" aria-hidden="true">
            {!demo.reduced && <i className="route-arrival" key={pulseKey} />}
            <svg viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
              <rect x="3" y="4" width="18" height="12" rx="2" /><path d="M8 20h8M12 16v4" />
            </svg>
          </span>
          <strong>{zh ? '被控电脑' : 'Host PC'}</strong>
          <small>Windows · macOS · Linux</small>
        </div>

        <div className="route-hops" role="group" aria-label={zh ? '连接路径' : 'Connection path'}>
          {routes.map((r, index) => (
            <button type="button" key={r.id} className="route-hop" data-id={r.id} aria-pressed={route === r.id}
              onClick={() => { demo.setAuto(false); setRoute(r.id); setReplay(n => n + 1) }}>
              <svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                {routeIcons[r.id]}
              </svg>
              {r.label}
              {demo.playing && route === r.id && <span className="story-countdown" aria-hidden="true"
                onAnimationEnd={() => setRoute(routes[(index + 1) % routes.length].id)} />}
            </button>
          ))}
        </div>
      </div>
      <div className="story-meta route-meta">
        <span><LockIcon size={15} />{current.latency} · {zh ? '全程端到端加密' : 'End-to-end encrypted'}</span>
        <PlaybackButton demo={demo} zh={zh} name={zh ? '连接路径' : 'Connection path'}
          onPlay={() => setReplay(n => n + 1)} />
      </div>
    </div>
  )
}

function PrivacyCompare({ zh, theme }) {
  const [split, setSplit] = useState(50)
  const desktop = zh ? `/assets/lobby-devices-${theme}.png` : `/assets/lobby-devices-en-${theme}.webp`
  return (
    <figure className="privacy-compare reveal" style={{ '--split': `${split}%` }}>
      <div className="privacy-device">
        <DeviceFrame model="windows-desktop">
          <div className="pc-screen">
            <img className="pc-wallpaper" src="/assets/alpine.webp" alt="" loading="lazy" />
            <img className="pc-window" src={desktop} alt="" loading="lazy" />
            <span className="pc-taskbar" />
            <div className="pc-veil">
              <LockIcon size={26} />
              <b>{zh ? '远程会话进行中' : 'Remote session in progress'}</b>
              <small>{zh ? '本地键鼠已锁定' : 'Local keyboard and mouse locked'}</small>
            </div>
            <span className="pc-handle" aria-hidden="true">
              <i>
                <svg viewBox="0 0 20 20" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
                  <path d="m7 5-4 5 4 5M13 5l4 5-4 5" />
                </svg>
              </i>
            </span>
            <input className="pc-range" type="range" min="4" max="96" value={split} onChange={e => setSplit(Number(e.target.value))}
              aria-valuetext={zh ? `本地隐私屏 ${split}%，远端画面 ${100 - split}%` : `Host privacy screen ${split}%, remote view ${100 - split}%`}
              aria-label={zh ? '拖动对比被控电脑显示器与远端画面' : 'Drag to compare the host monitor with the remote view'} />
          </div>
        </DeviceFrame>
      </div>
      <figcaption className="pc-legend">
        <button type="button" aria-pressed={split === 96} onClick={() => setSplit(split === 96 ? 50 : 96)}>
          {zh ? '被控端显示器' : 'Host monitor'}
        </button>
        <button type="button" className="pc-reset" onClick={() => setSplit(50)} aria-label={zh ? '恢复并排对比' : 'Reset comparison'}>
          <svg width="18" height="18" viewBox="0 0 20 20" stroke="currentColor" fill="none" strokeWidth="1.6" strokeLinecap="round" aria-hidden="true">
            <path d="M10 2v16M7 7l-3 3 3 3m6-6 3 3-3 3" />
          </svg>
        </button>
        <button type="button" aria-pressed={split === 4} onClick={() => setSplit(split === 4 ? 50 : 4)}>
          {zh ? '远端画面' : 'Remote view'}
        </button>
      </figcaption>
    </figure>
  )
}

function OpsStack({ zh }) {
  const [front, setFront] = useState(0)
  const items = [
    {
      tag: zh ? '客户端设置页' : 'Desktop settings',
      title: zh ? '批量运维与 AI 集成' : 'Fleet tools & AI integration',
      body: zh ? '一键安装或更新 AI Skill，同步自建中转列表，批量升级旧版设备，或导出免确认部署配置 deploy.toml。' : 'Install AI skills, sync relay lists, upgrade older machines in bulk or export a deploy.toml for unattended setup.',
      src: '/assets/fleet-deploy-settings.png', size: [940, 624],
      alt: zh ? 'Remote Control 批量运维与 AI 集成设置界面' : 'Remote Control fleet deployment and AI settings',
    },
    {
      tag: zh ? 'rc-relay · 终端示意' : 'rc-relay · Terminal preview',
      title: zh ? '私有中转，状态一目了然' : 'Your relay, in plain view',
      body: zh ? '支持 IPv4 / IPv6 双栈，在终端里查看连接码分组、信任状态与在线时长。' : 'IPv4 and IPv6 dual stack, with a terminal view of relay codes, trusted peers and uptime.',
      src: '/assets/relay-illustration.svg', size: [960, 600],
      alt: zh ? 'rc-relay 自建中转终端示意' : 'Illustration of the rc-relay terminal',
    },
  ]
  return (
    <div className="ops-row">
      <div className="ops-list reveal" role="group" aria-label={zh ? '运维界面' : 'Fleet previews'}>
        {items.map((item, i) => (
          <div key={item.src} className={'ops-item' + (front === i ? ' is-front' : '')}
            onPointerEnter={e => { if (e.pointerType === 'mouse') setFront(i) }}>
            <span className="scene-tag">{item.tag}</span>
            <h3><button type="button" aria-pressed={front === i} aria-controls={`ops-preview-${i}`}
              onClick={() => setFront(i)}>{item.title}</button></h3>
            <p>{item.body}</p>
          </div>
        ))}
      </div>
      <figure className="ops-stack reveal">
        {items.map((item, i) => (
          <div key={item.src} id={`ops-preview-${i}`} className={`ops-window ops-window-${i}` + (front === i ? ' is-front' : '')}>
            {front === i ? (
              <img src={item.src} width={item.size[0]} height={item.size[1]} loading="lazy" decoding="async" draggable={false} alt={item.alt} />
            ) : <button type="button" className="ops-bring-forward" onClick={() => setFront(i)}
              aria-label={item.title} tabIndex={-1}>
              <img src={item.src} width={item.size[0]} height={item.size[1]} loading="lazy" alt="" />
            </button>}
          </div>
        ))}
      </figure>
    </div>
  )
}

export function NetworkStory({ zh, theme }) {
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

      <RouteMap zh={zh} />

      <div className="privacy-row">
        <div className="scene-copy reveal">
          <span className="scene-tag">Windows · macOS</span>
          <h3>{zh ? '一键隐私屏' : 'Privacy screen'}</h3>
          <p>{zh ? '遮住被控电脑的实体显示器并锁定本地键鼠，断开连接后自动锁屏。你在远端照常操作，旁人只看到黑屏。' : 'Blank the host monitor, lock its local keyboard and mouse, and lock the screen when you disconnect. You keep working remotely while anyone nearby sees a black screen.'}</p>
        </div>
        <PrivacyCompare zh={zh} theme={theme} />
      </div>

      <OpsStack zh={zh} />
    </section>
  )
}

export function DownloadHub({ zh, platform, onSelectPlatform, platforms, release, Icon }) {
  const desktopKeys = ['windows', 'macos', 'linux']
  const mobileKeys = ['android', 'ios', 'harmony']
  const labels = zh ? {
    macos: '选择芯片', linux: '选择安装包', ios: '获取 IPA', harmony: '获取 HAP',
    windows: '下载 EXE', android: '下载 APK',
  } : {
    macos: 'Choose chip', linux: 'Choose package', ios: 'Get IPA', harmony: 'Get HAP',
    windows: 'Download EXE', android: 'Download APK',
  }

  const renderPlatform = key => {
    const info = platforms[key]
    const files = release?.packages[key] ?? []
    const selected = platform === key
    const label = zh && key === 'harmony' ? '鸿蒙 NEXT' : info.label
    const detail = files.length > 1
      ? (zh ? `共 ${files.length} 个` : `${files.length} builds`)
      : files.length === 1 ? `${files[0].size} MB` : ''

    return (
      <article key={key} data-platform={key} aria-labelledby={`download-${key}`}
        className={'download-card' + (selected ? ' is-current' : '')}>
        <div className="download-card-title">
          <span className="platform-icon-box" aria-hidden="true">
            <Icon name={info.icon} size={30} />
          </span>
          <div>
            <h3 id={`download-${key}`}>{label}</h3>
            <small>{info.system}</small>
          </div>
        </div>
        <p className="download-card-desc">{info[zh ? 'zh' : 'en']}</p>
        <div className="download-card-files">
          <ReleaseDownload current={info} platform={key} zh={zh} release={release} className="pkg-link">
            <span>{files.length ? labels[key] : (zh ? '前往 GitHub Releases' : 'GitHub Releases')}</span>
            {detail && <small>{detail}</small>}
          </ReleaseDownload>
        </div>
        <div className="download-card-foot">
          <button type="button" className="link-btn" aria-pressed={selected} onClick={() => onSelectPlatform(key)}
            aria-label={zh ? `设为首选平台，${label}` : `Set as default platform, ${label}`}>
            {selected && <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="m2.5 8 3.5 3.5L13.5 4"/></svg>}
            {selected ? (zh ? '首选平台' : 'Preferred') : (zh ? '设为首选' : 'Set as default')}
          </button>
          <a href={installGuide(key, zh)} target="_blank" rel="noreferrer"
            aria-label={zh ? `安装说明，${label}` : `Setup guide for ${label}`}>
            {zh ? '安装说明' : 'Setup guide'} <span aria-hidden="true">↗</span>
          </a>
          {mobileKeys.includes(key) && files.length === 1 && (
            <CopyButton text={files[0].href} zh={zh} className="copy-link-btn"
              label={zh ? '复制链接' : 'Copy link'} copiedLabel={zh ? '已复制' : 'Copied'}
              aria-label={zh ? `复制链接，${label} 安装包` : `Copy link for ${label}`} />
          )}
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
            {release && <>{release.tag} · </>}
            {zh ? '安装包来自 GitHub Releases，也可以从国内 CNB 镜像下载。' : 'Download from GitHub Releases or use the CNB mirror in China.'}
          </p>
        </div>
        <div className="hub-channels">
          <a className="secondary-button" href={releases} target="_blank" rel="noreferrer">GitHub Releases</a>
          <a className="secondary-button" href={mirror} target="_blank" rel="noreferrer">
            {zh ? '国内 CNB 镜像' : 'CNB Mirror'}
          </a>
        </div>
      </div>
      <div className="hub-group">
        <div className="hub-group-label">{zh ? '桌面端 · 三端互控' : 'Desktop · Host & controller'}</div>
        <div className="download-grid reveal">{desktopKeys.map(renderPlatform)}</div>
      </div>
      <div className="hub-group">
        <div className="hub-group-label">{zh ? '移动端 · 控制电脑' : 'Mobile · Controller only'}</div>
        <div className="download-grid reveal">{mobileKeys.map(renderPlatform)}</div>
      </div>
      <p className="hub-notice">
        {zh
          ? '大版本之间可能不兼容。升级时，请将桌面端、移动端和自建中转（rc-relay）一起更新到同一版本。'
          : 'Major versions may be incompatible. Update desktop, mobile and self-hosted rc-relay instances together.'}
      </p>
    </section>
  )
}

const faqItems = {
  zh: [
    ['需要注册账号或付费吗？', '不需要。Remote Control 采用 AGPL-3.0 开源协议，免费使用。设备通过密钥和一次性配对码建立连接。'],
    ['手机和平板可以被电脑远程控制吗？', '不可以。Windows、macOS 和 Linux 电脑可以互相控制。Android、iOS 和鸿蒙设备只能作为主控端来控制电脑。'],
    ['跨网或公司内网直连不通怎么办？', '可以在两端开启内置的 EasyTier 虚拟组网。若网络仍限制直连，也可以部署自己的 rc-relay 中转服务器。'],
    ['如何让 Claude Code 或 Codex 控制其他电脑？', '在主控电脑上打开 Remote Control，进入「插件」，找到「AI 集成」并点击「安装」。安装 Skill 后，可以让 Claude Code 或 Codex 在已授权的电脑上截屏、运行命令或传文件。'],
    ['iOS 和鸿蒙的安装包要怎么签名？', '下载中心提供未签名的安装包。iPhone 和 iPad 可以使用 AltStore 或 SideStore 签名安装 IPA。鸿蒙设备可通过 DevEco Studio 签名安装 HAP。'],
  ],
  en: [
    ['Do I need an account or subscription?', 'No. Remote Control is free and open source under AGPL-3.0. Devices pair directly with cryptographic keys and one-time codes.'],
    ['Can a computer control my phone or tablet?', 'No. Windows, macOS and Linux can control each other. Android, iOS and HarmonyOS NEXT devices act as controllers only.'],
    ['What if direct peer-to-peer connections are blocked?', 'Enable the built-in EasyTier mesh network on both devices. If the network still blocks direct connections, you can also host your own rc-relay server.'],
    ['How do I connect Claude Code or Codex?', 'On the controlling computer, open Plugins in Remote Control. Find AI Integration and select Install. The skill lets Claude Code or Codex take screenshots, run commands and transfer files on authorized computers.'],
    ['How do I sign the iOS and HarmonyOS packages?', 'The downloads are unsigned. On iPhone and iPad, use AltStore or SideStore to sign and install the IPA. For HarmonyOS, sign and install the HAP using DevEco Studio.'],
  ],
}

export function FaqSection({ zh }) {
  const [openIndex, setOpenIndex] = useState(0)
  const items = faqItems[zh ? 'zh' : 'en']
  const buttons = useRef([])
  function navigate(event, index) {
    const count = items.length
    const next = { ArrowUp: (index + count - 1) % count, ArrowDown: (index + 1) % count, Home: 0, End: count - 1 }[event.key]
    if (next === undefined || event.altKey || event.ctrlKey || event.metaKey) return
    event.preventDefault()
    buttons.current[next].focus()
  }

  return (
    <section className="faq-section" id="faq" aria-labelledby="faq-title">
      <div className="faq-head reveal">
        <span className="section-kicker">{zh ? '常见问题' : 'FAQ'}</span>
        <h2 id="faq-title">{zh ? <><span className="nobr">开始前，</span><span className="nobr">你可能想了解</span></> : 'Before you get started'}</h2>
        <p className="faq-sub">
          {zh ? '了解设备支持、跨网连接、AI 集成和安装方式。' : 'Device support, networking, AI integration and installation.'}
        </p>
      </div>
      <div className="faq-list reveal">
        {items.map(([q, a], idx) => {
          const open = openIndex === idx
          return (
            <div key={idx} className={'faq-item' + (open ? ' is-open' : '')}>
              <h3>
                <button ref={el => { buttons.current[idx] = el }} type="button"
                  className="faq-trigger" id={`faq-question-${idx}`} aria-expanded={open}
                  aria-controls={`faq-answer-${idx}`} onKeyDown={e => navigate(e, idx)}
                  onClick={() => setOpenIndex(open ? -1 : idx)}>
                  <span>{q}</span>
                  <i aria-hidden="true" />
                </button>
              </h3>
              <div className="faq-panel" id={`faq-answer-${idx}`} role="region" aria-hidden={!open}
                aria-labelledby={`faq-question-${idx}`}>
                <div><p>{a}</p></div>
              </div>
            </div>
          )
        })}
      </div>
    </section>
  )
}
