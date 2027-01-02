import React, { useLayoutEffect, useRef, useState } from 'react'
import { DeviceFrame } from './DeviceFrame'
import { AgentTerminal } from './AgentScenario'
import { useSegment, SegIndicator } from './useSegment'
import './product-views.css'

const lobby = (theme, zh) => zh ? `/assets/lobby-devices-${theme}.png` : `/assets/lobby-devices-en-${theme}.webp`
const hub = zh => '/assets/hub-screen' + (zh ? '' : '-en') + '.webp'
const androidHub = '/assets/android-hub-landscape.jpg'
const foldHub = theme => `/assets/fold-hub-${theme}.jpg`
const mobileHome = (theme, zh) => `/assets/mobile-home-${zh ? 'zh' : 'en'}-${theme}.webp`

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
  const isAndroid = platform === 'android'
  const isHarmony = platform === 'harmony'
  const isIos = platform === 'ios'
  const isMac = platform === 'macos'
  const desktop = lobby(theme, zh)
  const mobile = hub(zh)
  const homeShot = mobileHome(theme, zh)
  const foldShot = foldHub(theme)
  const mainImage = isIos ? null : isAndroid ? androidHub : isHarmony ? foldShot : isMac ? '/assets/macos-devicehub-illustration.svg' : desktop
  const label = ({
    windows: zh ? 'Windows 设备大厅 · Android 导播台' : 'Windows devices · Android hub',
    macos: zh ? 'macOS 设备大厅示意' : 'macOS layout illustration',
    linux: zh ? '桌面端通用展示 · Windows 设备大厅' : 'Desktop example · Windows devices',
    ios: zh ? 'iPhone 与 iPad 控制电脑示意' : 'iPhone and iPad control illustration',
    android: zh ? 'Android 多窗口导播台 · 设备主页' : 'Android multi-window hub · Device list',
    harmony: zh ? '鸿蒙折叠屏导播台 · 设备主页' : 'HarmonyOS foldable hub · Device list',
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
          <img className="screen-fill" fetchPriority="high" src={foldShot} alt={zh ? '鸿蒙折叠屏多窗口导播台' : 'HarmonyOS foldable multi-window hub'}/>
        </DeviceFrame></div>
        <div className="display-mobile"><DeviceFrame model="mate-x8-folded" loading="eager">
          <img className="screen-fill" src={homeShot} alt={zh ? '鸿蒙端设备列表主页' : 'HarmonyOS device list'}/>
        </DeviceFrame></div>
      </> : isAndroid ? <>
        <div className="display-android"><Galaxy priority>
          <img fetchPriority="high" src={androidHub} alt={zh ? 'Android 横屏多窗口导播台' : 'Android landscape multi-window hub'}/>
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
    '在手机上预览电脑的多个窗口，选中一个就能切到全屏。', '在屏幕上滑动手指移动鼠标，轻点一下完成单击。', '直接点按桌面上的目标，用双指缩放局部画面。'
  ] : [
    'Preview several windows at once and pick one to open it full screen.', 'Slide a finger to move the pointer and tap anywhere to click.', 'Tap the target on your desktop and pinch to zoom in on details.'
  ]
  const captions = zh
    ? ['Android 多窗口导播台', 'iPad Pro 触控板手势示意', 'iPad Pro + Pencil 直接触控示意']
    : ['Android multi-window hub', 'iPad Pro trackpad gesture illustration', 'iPad Pro + Pencil direct touch illustration']
  return <section className="story-section mobile-story" aria-labelledby="mobile-story-title">
    <div className="story-copy reveal">
      <span className="section-kicker">{kicker}</span>
      <h2 id="mobile-story-title">{title}</h2>
      <p aria-live="polite">{descriptions[mode]}</p>
      <div className="mobile-tabs" ref={tabs}>
        <SegIndicator/>
        {choices.map((name,i) => <button type="button" key={name} aria-pressed={mode===i} onClick={() => setMode(i)}>{name}</button>)}
      </div>
    </div>
    <figure className="mobile-visual reveal">
      {mode === 0 ? (
        <div key="hub" className="mobile-stage-swap">
          <Galaxy>
            <img src={androidHub} alt={choices[0]} loading="lazy"/>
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
        {captions[mode]}
        {mode === 0 && <ZoomButton source={androidHub} text={choices[0]} zh={zh}/>}
      </figcaption>
    </figure>
  </section>
}
