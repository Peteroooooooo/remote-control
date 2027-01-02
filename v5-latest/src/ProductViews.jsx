import React, { useLayoutEffect, useRef, useState } from 'react'
import { DeviceFrame } from './DeviceFrame'
import { createPortal } from 'react-dom'
import { AgentTerminal } from './AgentScenario'
import { useSegment, SegIndicator } from './useSegment'
import { HubDemo, TabletDemo } from './MobileDemo'
import './product-views.css'

const lobby = (theme, zh) => zh ? `/assets/lobby-devices-${theme}.png` : `/assets/lobby-devices-en-${theme}.webp`
const hub = zh => zh ? '/assets/hub-screen.webp' : '/assets/hub-screen-en.webp'
const foldShot = '/assets/fold-hub-illustration.svg'
const mobileHome = (theme, zh) => `/assets/mobile-home-${zh ? 'zh' : 'en'}-${theme}.webp`

// Illustrative controller view with demo device names.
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

function Zoom({ source, text, dismiss, trigger, zh }) {
  const el = useRef(null)
  const photo = useRef(null)
  const viewport = useRef(null)
  const origin = useRef(null)
  const focalPoint = useRef(null)
  const closing = useRef(false)
  const [magnified, setMagnified] = useState(false)

  // Keep the point under the pointer in view when zooming into the full-size file.
  function toggle(e) {
    const r = photo.current.getBoundingClientRect()
    focalPoint.current = e.detail
      ? [(e.clientX - r.left) / r.width, (e.clientY - r.top) / r.height]
      : [.5, .5]
    setMagnified(value => !value)
  }
  useLayoutEffect(() => {
    if (!magnified || !focalPoint.current) return
    const [x, y] = focalPoint.current
    const box = viewport.current
    box.scrollLeft = x * box.scrollWidth - box.clientWidth / 2
    box.scrollTop = y * box.scrollHeight - box.clientHeight / 2
  }, [magnified])

  function animatePhoto(reverse = false) {
    const img = photo.current
    if (!img?.animate || matchMedia('(prefers-reduced-motion: reduce)').matches) return
    const from = origin.current?.getBoundingClientRect()
    const to = img.getBoundingClientRect()
    if (!from?.width || !to.width || from.bottom <= 0 || from.top >= innerHeight) return
    const dx = from.left + from.width / 2 - to.left - to.width / 2
    const dy = from.top + from.height / 2 - to.top - to.height / 2
    const scale = Math.min(from.width / to.width, from.height / to.height, 1)
    return img.animate([
      { transform: `translate(${dx}px, ${dy}px) scale(${scale})`, opacity: .2 },
      { transform: 'none', opacity: 1 }
    ], { duration: reverse ? 175 : 300, direction: reverse ? 'reverse' : 'normal',
      easing: reverse ? 'cubic-bezier(.4,0,.8,.6)' : 'cubic-bezier(.16,1,.3,1)' })
  }

  useLayoutEffect(() => {
    const dialog = el.current
    const area = trigger.closest('.ops-window,figure')
    origin.current = Array.from(area?.querySelectorAll('img') ?? []).find(img => img.getAttribute('src') === source) ?? trigger
    dialog.showModal()
    const image = photo.current
    function expand() { if (!closing.current) animatePhoto() }
    if (image.complete) expand()
    else image.addEventListener('load', expand, { once: true })
    return () => {
      image.removeEventListener('load', expand)
      dialog.close()
      trigger.focus({ preventScroll: true })
    }
  }, [])

  function close() {
    if (closing.current) return
    closing.current = true
    const animation = !magnified && animatePhoto(true)
    if (!animation) return dismiss()
    el.current.dataset.closing = 'true'
    animation.finished.then(dismiss, dismiss)
  }
  return createPortal(<dialog className="screenshot-dialog" aria-label={text} ref={el}
    onCancel={e => { e.preventDefault(); close() }} onClick={e => { e.stopPropagation(); if(e.target === el.current) close() }}>
    <div className="zoom-canvas" ref={viewport} data-magnified={magnified} onClick={e => { if(e.currentTarget === e.target) close() }}>
      <button type="button" className="zoom-image" aria-pressed={magnified}
        aria-label={zh ? '切换截图缩放' : 'Toggle image zoom'} onClick={toggle}>
        <img ref={photo} src={source} draggable="false" alt={text}/>
      </button>
    </div>
    <div className="zoom-tools">
      <button type="button" aria-pressed={magnified} onClick={() => { focalPoint.current = [.5,.5]; setMagnified(!magnified) }}>
        <svg width="18" height="18" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" aria-hidden="true">
          <circle cx="8" cy="8" r="6"/><path d="M13 13l5 5M5.5 8H10.5"/>{!magnified && <path d="M8 5.5v5"/>}
        </svg>
        {magnified ? (zh ? '适应窗口' : 'Fit to screen') : (zh ? '放大查看' : 'Zoom in')}
      </button>
      <button className="zoom-close" type="button" aria-label={zh ? '关闭预览' : 'Close preview'} onClick={close}>×</button>
    </div>
  </dialog>, document.body)
}

export function ZoomButton({ source, text, zh }) {
  const [open, setOpen] = useState(false)
  const trigger = useRef(null)
  return <>
    <button className="zoom-button" type="button" ref={trigger} aria-haspopup="dialog" onClick={() => setOpen(true)} aria-label={zh ? '放大截图' : 'Enlarge screenshot'}>
      <svg width="16" height="16" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round"><circle cx="8" cy="8" r="6"/><path d="m13 13 5 5M5.5 8H10.5M8 5.5v5"/></svg>
    </button>
    {open && <Zoom trigger={trigger.current} source={source} text={text} zh={zh} dismiss={() => setOpen(false)}/>}
  </>
}

export function ProductShowcase({ platform, theme, language }) {
  const zh = language === 'zh'
  const isAndroid = platform === 'android'
  const isHarmony = platform === 'harmony'
  const isIos = platform === 'ios'
  const isMac = platform === 'macos'
  const desktop = lobby(theme, zh)
  const mobile = hub(zh)
  const homeShot = mobileHome(theme, zh)
  const mainImage = isIos ? null : isAndroid ? mobile : isHarmony ? foldShot : isMac ? '/assets/macos-devicehub-illustration.svg' : desktop
  const label = ({
    windows: zh ? 'Windows 设备大厅 · Android 导播台' : 'Windows devices · Android hub',
    macos: zh ? 'macOS 设备大厅示意' : 'macOS layout illustration',
    linux: zh ? '桌面端通用展示 · Windows 设备大厅' : 'Desktop example · Windows devices',
    ios: zh ? 'iPhone 与 iPad 控制电脑示意' : 'iPhone and iPad control illustration',
    android: zh ? 'Android 多窗口导播台 · 设备主页' : 'Android multi-window hub · Device list',
    harmony: zh ? '鸿蒙折叠屏导播台示意 · 设备主页' : 'HarmonyOS foldable hub illustration · Device list',
  })[platform]
  return <figure className="hero-stage" id="showcase" data-platform={platform}>
    <div className="hero-stage-3d">
    <div className="hero-set" key={platform}>
      {isIos ? <>
        <div className="display-tablet"><DeviceFrame model="ipad-pro" loading="eager">
          <div className="demo-session"><img src="/assets/alpine.webp" alt=""/><span>Studio</span><img src="/assets/pixel-cursor.svg" alt=""/></div>
        </DeviceFrame></div>
        <div className="display-mobile"><DeviceFrame model="iphone-17" loading="eager">
          <MobileIllustration zh={zh}/>
        </DeviceFrame></div>
      </> : isHarmony ? <>
        <div className="display-tablet"><DeviceFrame model="mate-x8" loading="eager">
          <img className="screen-fill" fetchPriority="high" src={foldShot} alt={zh ? '鸿蒙折叠屏多窗口导播台示意' : 'Illustration of the HarmonyOS foldable multi-window hub'}/>
        </DeviceFrame></div>
        <div className="display-mobile"><DeviceFrame model="mate-x8-folded" loading="eager">
          <img className="screen-fill" src={homeShot} alt={zh ? '鸿蒙端设备列表主页' : 'HarmonyOS device list'}/>
        </DeviceFrame></div>
      </> : isAndroid ? <>
        <div className="display-android"><Galaxy priority>
          <img fetchPriority="high" src={mobile} alt={zh ? 'Android 横屏多窗口导播台' : 'Android landscape multi-window hub'}/>
        </Galaxy></div>
        <div className="display-mobile"><DeviceFrame model="galaxy-s26-ultra" loading="eager">
          <img className="screen-fill" src={homeShot} alt={zh ? 'Android 端设备列表主页' : 'Android device list'}/>
        </DeviceFrame></div>
      </> : <>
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
    </div>
    <figcaption>{label}{mainImage && <ZoomButton source={mainImage} text={label} zh={zh}/>}</figcaption>
  </figure>
}


export function MobileStory({ zh, kicker, title }) {
  const [mode, setMode] = useState(0)
  const tabs = useSegment([mode, zh])
  const choices = zh ? ['导播台', '触控板', '直接触控'] : ['Window hub', 'Trackpad', 'Direct touch']
  const descriptions = zh ? [
    '在手机上同时查看多个窗口。点一下预览，切到单个窗口，再返回导播台。',
    '在平板上滑动，移动电脑的鼠标。光标停在文件夹上后，轻点任意位置选中它。',
    '直接点按要选中的文件夹。双指张开可放大画面，拖动查看细节。'
  ] : [
    'See your open windows on your phone. Tap a preview to focus on it, then return to the hub.',
    'Drag to move the pointer over a folder. Lift your finger, then tap anywhere to select it.',
    'Tap a folder to select it. Pinch to zoom in, then drag to see more of the desktop.'
  ]
  return <section className="story-section mobile-story" aria-labelledby="mobile-story-title">
    <div className="story-copy reveal">
      <span className="section-kicker">{kicker}</span>
      <h2 id="mobile-story-title">{title}</h2>
      <p aria-live="polite"><span key={mode}>{descriptions[mode]}</span></p>
      <div className="mobile-tabs" ref={tabs} role="group" aria-label={zh ? '体验控制方式' : 'Try a control mode'}>
        <SegIndicator/>
        {choices.map((name,i) => <button type="button" key={i} aria-pressed={mode===i} onClick={() => setMode(i)}>{name}</button>)}
      </div>
    </div>
    <figure className="mobile-visual reveal" aria-label={zh ? '本地模拟演示' : 'Interactive simulation'}>
      {mode === 0 ? <>
        <div className="mobile-stage-swap">
          <Galaxy>
            <HubDemo zh={zh} source={hub(zh)}/>
          </Galaxy>
        </div>
        <figcaption>
          {zh ? 'Android 多窗口导播台' : 'Android window hub'}
          <ZoomButton source={hub(zh)} text={choices[0]} zh={zh}/>
        </figcaption>
      </> : <TabletDemo key={mode} zh={zh} direct={mode===2}/>}
    </figure>
  </section>
}
