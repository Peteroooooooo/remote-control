import React, { useLayoutEffect, useRef, useState } from 'react'
import { DeviceFrame } from './DeviceFrame'
import { AgentTerminal } from './AgentScenario'
import './product-views.css'

const lobby = (theme, zh) => zh ? `/assets/lobby-devices-${theme}.png` : `/assets/lobby-devices-en-${theme}.webp`
const hub = zh => '/assets/hub-screen' + (zh ? '' : '-en') + '.webp'

export function FloatingObjects() {
  return <div className="hero-objects" aria-hidden="true">
    <div className="trinket trinket-windows"><div><i/><i/></div></div>
    <div className="trinket trinket-key"><div><i>Ctrl</i></div></div>
    <div className="trinket trinket-folder"><div><i/><i/><i/></div></div>
    <div className="trinket trinket-cursor"><div><img src="/assets/pixel-cursor.svg" alt=""/></div></div>
  </div>
}

// Demo names only. This is an illustrative controller view, not a capture of an iOS/HarmonyOS client.
function MobileIllustration({ zh }) {
  const devices = ['Studio', 'MacBook Air', zh ? '书房电脑' : 'Home PC']
  return <div className="mobile-illustration">
    <div className="demo-mobile-head">Remote Control <span>＋</span></div>
    <p>{zh ? '我的电脑' : 'My computers'}</p>
    {devices.map((name,i) => <div key={name} className="demo-machine">
      <i/><div><strong>{name}</strong><small>{i===2 ? (zh ? '离线' : 'Offline') : (zh ? '在线' : 'Online')}</small></div><b>···</b>
    </div>)}
    <div className="demo-home-bar"/>
  </div>
}

function Galaxy({ children, priority=false }) {
  return <div className="galaxy">
    <DeviceFrame model="galaxy-s26-ultra" loading={priority ? 'eager' : 'lazy'}>
      <div className="landscape-screen">{children}</div>
    </DeviceFrame>
  </div>
}

function Zoom({ source, text, dismiss }) {
  const el = useRef(null)
  const [magnified, setMagnified] = useState(() => innerWidth <= 740)
  const zh = document.documentElement.lang !== 'en'
  useLayoutEffect(() => {
    const dialog = el.current
    dialog.showModal()
    return () => dialog.close()
  }, [])
  return <dialog className="screenshot-dialog" aria-label={text} ref={el}
    onCancel={dismiss} onClick={e => { if(e.target === el.current) dismiss() }}>
    <div className="zoom-canvas" data-magnified={magnified} onClick={e => { if(e.currentTarget === e.target) dismiss() }}>
      <button type="button" className="zoom-image" aria-pressed={magnified}
        aria-label={zh ? '切换截图缩放' : 'Toggle image zoom'} onClick={() => setMagnified(!magnified)}>
        <img src={source} alt={text}/>
      </button>
    </div>
    <button className="zoom-close" type="button" aria-label={zh ? '关闭预览' : 'Close preview'} onClick={dismiss}>×</button>
  </dialog>
}

export function ZoomButton({ source, text, zh }) {
  const [open, setOpen] = useState(false)
  return <>
    <button className="zoom-button" type="button" onClick={() => setOpen(true)} aria-label={zh ? '放大截图' : 'Enlarge screenshot'}>
      <svg width="16" height="16" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round"><circle cx="8" cy="8" r="6"/><path d="m13 13 5 5M5.5 8H10.5M8 5.5v5"/></svg>
    </button>
    {open && <Zoom source={source} text={text} dismiss={() => setOpen(false)}/>}
  </>
}

export function ProductShowcase({ platform, theme, language }) {
  const zh = language === 'zh'
  const isPhone = platform === 'android'
  const isMobile = platform === 'ios' || platform === 'harmony'
  const isMac = platform === 'macos'
  const desktop = lobby(theme, zh)
  const mobile = hub(zh)
  const mainImage = isMobile ? null : isPhone ? mobile : isMac ? '/assets/macos-devicehub-illustration.svg' : desktop
  const label = ({
    windows: zh ? 'Windows 设备大厅 · Android 导播台' : 'Windows devices · Android hub',
    macos: zh ? 'macOS 设备大厅示意' : 'macOS layout illustration',
    linux: zh ? '桌面端通用展示 · Windows 设备大厅' : 'Desktop example · Windows devices',
    ios: zh ? 'iPhone 与 iPad 控制电脑示意' : 'iPhone and iPad control illustration',
    android: zh ? 'Android 多窗口导播台' : 'Android multi-window hub',
    harmony: zh ? '鸿蒙手机控制电脑示意' : 'HarmonyOS controller illustration',
  })[platform]
  return <figure className="hero-stage" id="showcase" data-platform={platform}>
    <div className="hero-set" key={platform}>
      {isMobile ? <>
        <div className="display-tablet"><DeviceFrame model={platform === 'ios' ? 'ipad-pro' : 'mate-x8'} loading="eager">
          <div className="demo-session"><img src="/assets/alpine.webp" alt=""/><span>Studio</span><img src="/assets/pixel-cursor.svg" alt=""/></div>
        </DeviceFrame></div>
        <div className="display-mobile"><DeviceFrame model={platform === 'ios' ? 'iphone-17' : 'mate-x8-folded'} loading="eager">
          <MobileIllustration zh={zh}/>
        </DeviceFrame></div>
      </> : isPhone ? <div className="display-android"><Galaxy priority><img src={mobile} alt={label}/></Galaxy></div> : <>
        <div className="display-desktop">
          <DeviceFrame model={isMac ? 'macbook-air' : platform === 'linux' ? 'studio-display' : 'windows-desktop'} loading="eager">
            <img fetchPriority="high" className="lobby-shot" src={mainImage} alt={label}/>
          </DeviceFrame>
        </div>
        {!isMac && <a className="display-agent" href="#agent-scenario" aria-label={zh ? '观看 Agent 多机协作演示' : 'See the multi-computer agent demo'}>
          <DeviceFrame model="macbook-air">
            <AgentTerminal language={language}/>
          </DeviceFrame>
          <span className="agent-preview-link">
            <svg width="12" height="12" viewBox="0 0 12 12" fill="currentColor" aria-hidden="true"><path d="M2 1l9 5-9 5Z"/></svg>
            {zh ? '观看协作演示' : 'Watch demo'}
          </span>
        </a>}
        <div className="display-handset"><Galaxy priority>
          <img src={mobile} alt={zh ? 'Android 横屏导播台' : 'Android hub in landscape'}/>
        </Galaxy></div>
      </>}
    </div>
    <figcaption>{label}{mainImage && <ZoomButton source={mainImage} text={label} zh={zh}/>}</figcaption>
  </figure>
}

export function DevicePair({ zh, theme }) {
  const [focused, setFocused] = useState('desktop')
  const items = zh
    ? [
        { id: 'desktop', label: '桌面互控', caption: 'Surface Studio 2+ · Windows 设备大厅' },
        { id: 'tablet', label: '平板主控', caption: 'iPad Pro + Pencil · 远程操控示意' },
        { id: 'phone', label: '手机主控', caption: 'Mate X8 · 移动主控端示意' },
      ]
    : [
        { id: 'desktop', label: 'Desktop host', caption: 'Surface Studio 2+ · Windows device lobby' },
        { id: 'tablet', label: 'Tablet control', caption: 'iPad Pro + Pencil · Remote session view' },
        { id: 'phone', label: 'Phone control', caption: 'Mate X8 · Mobile controller view' },
      ]
  const active = items.find(i => i.id === focused) || items[0]

  return <figure className="constellation">
    <svg className="constellation-arcs" viewBox="0 0 600 440" preserveAspectRatio="none" aria-hidden="true">
      <defs>
        <linearGradient id="constellation-grad" x1="0%" y1="0%" x2="100%" y2="0%">
          <stop offset="0%" stopColor="#6a9bd5" stopOpacity="0"/>
          <stop offset="50%" stopColor="#6a9bd5" stopOpacity="1"/>
          <stop offset="100%" stopColor="#46cf73" stopOpacity="1"/>
        </linearGradient>
      </defs>
      <path className="constellation-path" d="M 155 310 Q 175 180 285 165"/>
      <path className="constellation-pulse" d="M 155 310 Q 175 180 285 165"/>
      <path className="constellation-path" d="M 520 315 Q 485 190 385 170"/>
      <path className="constellation-pulse is-delayed" d="M 520 315 Q 485 190 385 170"/>
    </svg>

    <button
      type="button"
      data-parallax="14"
      className={'constellation-device constellation-desktop' + (focused === 'desktop' ? ' is-focused' : '')}
      onClick={() => setFocused('desktop')}
      aria-label={items[0].caption}
    >
      <DeviceFrame model="windows-desktop">
        <img className="lobby-shot" loading="lazy" src={lobby(theme, zh)} alt={zh ? 'Windows 设备大厅' : 'Windows device lobby'}/>
      </DeviceFrame>
      <span className="constellation-tag"><i aria-hidden="true"/>{items[0].label}</span>
    </button>

    <button
      type="button"
      data-parallax="-18"
      className={'constellation-device constellation-tablet' + (focused === 'tablet' ? ' is-focused' : '')}
      onClick={() => setFocused('tablet')}
      aria-label={items[1].caption}
    >
      <DeviceFrame model="ipad-pencil">
        <div className="demo-session">
          <img src="/assets/alpine.webp" loading="lazy" alt=""/>
          <span>Studio</span>
          <img src="/assets/pixel-cursor.svg" alt=""/>
        </div>
      </DeviceFrame>
      <span className="constellation-tag"><i aria-hidden="true"/>{items[1].label}</span>
    </button>

    <button
      type="button"
      data-parallax="-24"
      className={'constellation-device constellation-phone' + (focused === 'phone' ? ' is-focused' : '')}
      onClick={() => setFocused('phone')}
      aria-label={items[2].caption}
    >
      <DeviceFrame model="mate-x8-folded">
        <MobileIllustration zh={zh}/>
      </DeviceFrame>
      <span className="constellation-tag"><i aria-hidden="true"/>{items[2].label}</span>
    </button>

    <figcaption>
      <span>{active.caption}</span>
      <span className="constellation-pills" role="group" aria-label={zh ? '切换焦点设备' : 'Focus device'}>
        {items.map(item => (
          <button
            key={item.id}
            type="button"
            className="constellation-pill"
            aria-pressed={focused === item.id}
            onClick={() => setFocused(item.id)}
          >
            {item.label}
          </button>
        ))}
      </span>
    </figcaption>
  </figure>
}

export function DetailDisplay({ zh, theme = 'light' }) {
  const surface = useRef(null)
  const range = useRef(null)
  const [sourceMode, setSourceMode] = useState('lobby')
  const imageSrc = sourceMode === 'lobby' ? lobby(theme, zh) : '/assets/alpine.webp'
  const imageAlt = sourceMode === 'lobby'
    ? (zh ? 'Remote Control 设备大厅小字细节示意' : 'Remote Control device lobby text sharpness demo')
    : (zh ? '雪峰与山谷的画面细节示意' : 'Mountain landscape detail demo')
  function position(x,y) {
    const style = surface.current.style
    const horizontal = Math.min(84, Math.max(16, x))
    range.current.value = horizontal
    style.setProperty('--mx', horizontal + '%')
    style.setProperty('--my', Math.min(72,Math.max(28,y)) + '%')
  }
  const pointer = event => {
    const bounds=surface.current.getBoundingClientRect()
    position((event.clientX-bounds.x)/bounds.width*100,(event.clientY-bounds.y)/bounds.height*100)
  }
  return <figure className="detail-display">
    <DeviceFrame model="studio-display">
      <div className="lens-panel" ref={surface} onPointerMove={pointer} onPointerDown={pointer}>
        <img src={imageSrc} loading="lazy" alt={imageAlt}/>
        <div className="lens"><img src={imageSrc} loading="lazy" alt=""/></div>
        <img className="lens-cursor" src="/assets/pixel-cursor.svg" alt=""/>
        <input type="range" aria-label={zh ? '横向移动放大镜' : 'Move the lens horizontally'} ref={range} min="16" max="84" defaultValue="33"
          onInput={event => position(Number(event.target.value),40)} />
      </div>
    </DeviceFrame>
    <figcaption>
      <span>{zh ? '移动指针或轻触屏幕，查看 4:4:4 细节示意' : 'Move your pointer or tap to inspect 4:4:4 detail'}</span>
      <button type="button" className="lens-source-toggle" aria-pressed={sourceMode === 'alpine'}
        onClick={() => setSourceMode(mode => mode === 'lobby' ? 'alpine' : 'lobby')}>
        {sourceMode === 'lobby' ? (zh ? '切到风景画质' : 'Switch to photo') : (zh ? '切回客户端界面' : 'Switch to client UI')}
      </button>
    </figcaption>
  </figure>
}

export function MobileStory({ zh, features }) {
  const [mode, setMode] = useState(0)
  const choices = zh ? ['导播台', '触控板', '直接触控'] : ['Window hub', 'Trackpad', 'Direct touch']
  const descriptions = zh ? [
    '在手机上预览电脑的多个窗口，选中一个就能切到全屏。', '在屏幕上滑动手指移动鼠标，轻点一下完成单击。', '直接点按桌面上的目标，用双指缩放局部画面。'
  ] : [
    'Preview several windows at once and pick one to open it full screen.', 'Slide a finger to move the pointer and tap anywhere to click.', 'Tap the target on your desktop and pinch to zoom in on details.'
  ]
  return <section className="story-section mobile-story" aria-labelledby="mobile-story-title">
    <div className="story-copy">
      <span className="section-kicker">{features.mobileKicker}</span>
      <h2 id="mobile-story-title">{features.mobileTitle}</h2>
      <p aria-live="polite">{descriptions[mode]}</p>
      <div className="mobile-tabs">{choices.map((name,i) => <button type="button" key={name} aria-pressed={mode===i} onClick={() => setMode(i)}>{name}</button>)}</div>
    </div>
    <figure className="mobile-visual" data-parallax="-12">
      {mode === 0 ? (
        <div key="hub" className="mobile-stage-swap">
          <Galaxy>
            <img src={hub(zh)} alt={choices[0]} loading="lazy"/>
          </Galaxy>
        </div>
      ) : (
        <div key={`tablet-${mode}`} className="mobile-stage-swap mobile-tablet-frame">
          <DeviceFrame model={mode === 1 ? 'ipad-pro' : 'ipad-pencil'}>
            <div className={`gesture-demo gesture-${mode}`}>
              <img src="/assets/alpine.webp" loading="lazy" alt=""/>
              <span className="tap-target"/><span className="tap-point"/><img src="/assets/pixel-cursor.svg" className="demo-pointer" alt=""/>
            </div>
          </DeviceFrame>
        </div>
      )}
      <figcaption>
        {mode === 0
          ? (zh ? 'Android 多窗口导播台' : 'Android multi-window hub')
          : mode === 1
            ? (zh ? 'iPad Pro 触控板手势示意' : 'iPad Pro trackpad gesture illustration')
            : (zh ? 'iPad Pro + Pencil 直接触控示意' : 'iPad Pro + Pencil direct touch illustration')}
        {mode === 0 && <ZoomButton source={hub(zh)} text={choices[0]} zh={zh}/>}
      </figcaption>
    </figure>
  </section>
}
