import React, { useRef, useState } from 'react'
import { DeviceFrame } from './DeviceFrame'
import './mobile-demo.css'

// Hotspots share the coordinate system of both 838 × 380 hub screenshots.
// Selecting a preview never launches the corresponding app.
const windows = [
  [34, 43, 471, 266, '主屏幕', 'Desktop'],
  [517, 42, 150, 102, 'VS Code', 'VS Code'],
  [679, 42, 151, 102, 'Chrome', 'Chrome'],
  [517, 156, 150, 102, '文件资源管理器', 'File Explorer'],
  [679, 156, 151, 102, 'Google', 'Google'],
  [517, 270, 150, 102, '微信', 'WeChat'],
  [679, 270, 151, 102, '文档', 'Docs'],
]
const xPercent = value => value / 838 * 100 + '%'
const yPercent = value => value / 380 * 100 + '%'

// The small previews contain just 150 × 102 pixels. Use clearly labelled local
// examples in focus mode instead of magnifying the unreadable thumbnail text.
function FocusExample({ index, zh }) {
  const content = [
    null,
    <div className="hub-code">
      <span>session.rs</span>
      <code><b>fn</b> main() {'{'}<br/>
        {'    '}<b>let</b> host = <i>"Studio"</i>;<br/>
        {'    '}println!(<i>"Connected to {'{host}'}"</i>);<br/>
        {'}'}</code>
    </div>,
    <div className="hub-repo">
      <strong>remote-control</strong>
      <span>{zh ? '开源远程桌面' : 'Open source remote desktop'}</span>
      <code>apps/</code><code>docs/</code><code>README.md</code>
    </div>,
    <div className="hub-files">
      {(zh ? ['项目', '照片', '下载'] : ['Projects', 'Photos', 'Downloads']).map(label =>
        <span key={label}><i/>{label}</span>)}
    </div>,
    <div className="hub-search">
      <strong>Google</strong>
      <span>Remote Control</span>
    </div>,
    <div className="hub-transfer">
      <span>{zh ? '文件传输助手' : 'File Transfer'}</span>
      <strong>Project.zip <small>2.6 MB</small></strong>
    </div>,
    <div className="hub-document">
      <strong>{zh ? '远程协作方案' : 'Remote collaboration'}</strong>
      <span>{zh ? '01　连接工作室电脑' : '01　Connect to the studio desktop'}</span>
      <span>{zh ? '02　检查项目进度' : '02　Check the project status'}</span>
      <span>{zh ? '03　汇总测试报告' : '03　Collect test reports'}</span>
    </div>,
  ]
  return <div className="hub-example">
    <div className="hub-window-title">{windows[index][zh ? 4 : 5]}<span>{zh ? '模拟演示' : 'Demo'}</span></div>
    {content[index]}
  </div>
}

export function HubDemo({ zh, source }) {
  const [open, setOpen] = useState(null)
  const targets = useRef([])
  const back = useRef(null)
  const selected = windows[open]
  const name = zh ? 4 : 5

  function switchWindow(index) {
    setOpen(index)
    // Move focus with the view and return it to the original preview on close.
    const button = index === null ? targets.current[open] : back.current
    requestAnimationFrame(() => button?.focus({ preventScroll: true }))
  }

  return <div className="hub-demo" role="group" aria-label={zh ? '导播台窗口' : 'Window previews'}
    onKeyDown={event => {
      if (event.key === 'Escape' && selected) switchWindow(null)
    }}>
    <img src={source} draggable="false" loading="lazy" alt=""/>
    {windows.map(([x, y, w, h], i) =>
      <button type="button" className="hub-target" key={i}
        ref={el => { targets.current[i] = el }} hidden={!!selected}
        aria-label={(zh ? '查看' : 'View ') + windows[i][name]}
        style={{ left: xPercent(x), top: yPercent(y), width: xPercent(w), height: yPercent(h) }}
        onClick={() => switchWindow(i)}>
        <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.9" aria-hidden="true">
          <path d="M4 11v5h5m2-12h5v5M4 16l5-5m2-2 5-5"/>
        </svg>
      </button>
    )}
    {selected && <div className="hub-expanded" style={{ '--origin': xPercent(selected[0]+selected[2]/2) + ' ' + yPercent(selected[1]+selected[3]/2) }}>
      {open === 0 ? <div className="hub-detail" style={{ aspectRatio: selected[2] + '/' + selected[3] }}>
        <img src={source} draggable="false" alt={selected[name]}
          style={{ width: 838 / selected[2] * 100 + '%', translate: xPercent(-selected[0]) + ' ' + yPercent(-selected[1]) }}/>
      </div> : <FocusExample index={open} zh={zh}/>}
    </div>}
    <button type="button" className="hub-back" ref={back} hidden={!selected} onClick={() => switchWindow(null)}>
      <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true"><path d="M10 3 5 8l5 5"/></svg>
      {zh ? '返回' : 'Back'}
    </button>
  </div>
}

const initialView = { scale: 1, x: 0, y: 0 }
const clamp = (value, max = 1) => Math.max(0, Math.min(max, value))
const bound = (value, scale) => Math.min(0, Math.max(1 - scale, value))
const center = { x: .5, y: .5 }
const positions = [.22, .5, .78]

// Keep normalized screen coordinates so the pointer and zoom survive resizes.
function zoomFrom(view, scale, anchor = center, destination = anchor) {
  scale = Math.min(2.5, Math.max(1, scale))
  const shift = axis => bound(destination[axis] - (anchor[axis] - view[axis]) * scale / view.scale, scale)
  return { scale, x: shift('x'), y: shift('y') }
}

function pinch([a,b], box) {
  return {
    x: (a.x + b.x) / 2, y: (a.y + b.y) / 2,
    distance: Math.max(1, Math.hypot((a.x - b.x) * box.width, (a.y - b.y) * box.height))
  }
}

function Folder({ index, picked, label }) {
  return <div className="touch-folder" data-picked={picked} style={{ left: positions[index] * 100 + '%' }}>
    <svg viewBox="0 0 80 64" fill="none" aria-hidden="true">
      <path d="M3 12Q3 5 10 5H30Q34 5 37 9L41 13H70Q77 13 77 20V51Q77 59 70 59H10Q3 59 3 52Z" fill="#3284db"/>
      <rect x="7" y="17" width="66" height="31" rx="4" fill="white" fillOpacity=".94"/>
      <path d="M2 26Q2 21 8 21H72Q78 21 78 26L77 54Q77 60 70 60H10Q3 60 3 54Z" fill="url(#rc-mobile-folder)"/>
      {index === 0 && <path d="m35 34-7 7 7 7m10-14 7 7-7 7" stroke="#2466ad" strokeLinecap="round" strokeWidth="3"/>}
      {index === 1 && <g fill="#2466ad"><path d="M26 49 36 36l5 7 5-5 8 11Z"/><circle cx="45" cy="34" r="3"/></g>}
      {index === 2 && <path d="M40 31v15m-7-6 7 7 7-7m-17 11h20" stroke="#2466ad" strokeLinecap="round" strokeLinejoin="round" strokeWidth="3"/>}
    </svg>
    <span>{label}</span>
    {picked && <i aria-hidden="true">✓</i>}
  </div>
}

export function TabletDemo({ zh, direct }) {
  const surface = useRef(null)
  const fingers = useRef(new Map())
  const [selected, setSelected] = useState(-1)
  const [cursor, setCursor] = useState(center)
  const [view, setView] = useState(initialView)
  const [finger, setFinger] = useState(null)
  const labels = zh ? ['项目', '照片', '下载'] : ['Projects', 'Photos', 'Downloads']
  const hint = direct ? (zh ? '点一下文件夹' : 'Tap a folder')
    : (zh ? '滑动移光标，轻点选中' : 'Drag to move, tap to select')
  const status = selected >= 0 ? (zh ? '已选中' : 'Selected ') + labels[selected] : hint

  function reset() {
    setSelected(-1)
    setCursor(center)
    setView(initialView)
    setFinger(null)
    fingers.current.clear()
  }

  function select(at) {
    const box = surface.current.getBoundingClientRect()
    const x = box.left + box.width * at.x, y = box.top + box.height * at.y
    const targets = [...surface.current.querySelectorAll('.touch-folder')]
    setSelected(targets.findIndex(el => {
      const rect = el.getBoundingClientRect()
      return x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom
    }))
  }

  function gesture(event) {
    const { pointerId: id, currentTarget: el, type } = event
    const points = fingers.current
    const prev = points.get(id)
    if (type !== 'pointerdown' && !prev) return
    const box = el.getBoundingClientRect()
    const x = (event.clientX - box.left) / box.width
    const y = (event.clientY - box.top) / box.height
    if (type === 'pointerdown') {
      if (event.button !== 0 || points.size >= (direct ? 2 : 1)) return
      el.setPointerCapture(id)
      for (const point of points.values()) point.moved = true
      points.set(id, { x, y, startX:x, startY:y, moved:points.size > 0 })
      setFinger({ x, y })
    } else if (type === 'pointermove') {
      const moved = prev.moved || Math.hypot((x - prev.startX) * box.width, (y - prev.startY) * box.height) > 4
      if (!moved) return
      const before = [...points.values()]
      points.set(id, { ...prev, x, y, moved })
      if (points.size > 1) {
        const from = pinch(before, box)
        const to = pinch([...points.values()], box)
        setView(v => zoomFrom(v, v.scale * to.distance / from.distance, from, to))
        setFinger(null)
      } else {
        const dx = x - prev.x, dy = y - prev.y
        if (direct) setView(v => ({ ...v, x: bound(v.x + dx, v.scale), y: bound(v.y + dy, v.scale) }))
        else setCursor(p => ({ x: clamp(p.x + dx, .99), y: clamp(p.y + dy, .99) }))
        setFinger({ x, y })
      }
    } else {
      points.delete(id)
      setFinger(null)
      if (type === 'pointerup' && !prev.moved) select(direct ? { x, y } : cursor)
    }
  }

  function keyboard(event) {
    if (event.key === 'Escape') return reset()
    if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault()
      return select(cursor)
    }
    const dir = { ArrowLeft:-1, ArrowUp:-1, ArrowRight:1, ArrowDown:1 }[event.key]
    if (!dir) return
    event.preventDefault()
    const current = positions.findIndex(p => Math.abs(p - cursor.x) < .13)
    const index = (current + dir + positions.length) % positions.length
    setView(initialView)
    setCursor({ x: positions[index], y:.5 })
  }

  return <>
    <div className="mobile-stage-swap mobile-tablet-frame">
      <DeviceFrame model={direct ? 'ipad-pencil' : 'ipad-pro'}>
        <div className="touch-surface" ref={surface} tabIndex={0} role="group"
          aria-label={zh ? '模拟桌面。用方向键移动光标，回车选择，Esc 重置。' : 'Demo desktop. Arrow keys move, Enter selects, Escape resets.'}
          onKeyDown={keyboard} onPointerDown={gesture} onPointerMove={gesture}
          onPointerUp={gesture} onPointerCancel={gesture} onLostPointerCapture={gesture}>
          <svg width="0" height="0" aria-hidden="true"><defs>
            <linearGradient id="rc-mobile-folder" x2="0" y2="1"><stop stopColor="#a7e6ff"/><stop offset="1" stopColor="#50aff4"/></linearGradient>
          </defs></svg>
          <div className="touch-desktop" style={{ transform: 'translate(' + view.x*100 + '%, ' + view.y*100 + '%) scale(' + view.scale + ')' }}>
            {labels.map((label, i) => <Folder key={i} index={i} label={label} picked={selected===i}/>)}
          </div>
          <img src="/assets/pixel-cursor.svg" draggable="false" className="touch-cursor" data-direct={direct} alt=""
            style={{ left: cursor.x*100 + '%', top:cursor.y*100 + '%' }}/>
          {finger && <i className="touch-contact" style={{ left:finger.x*100 + '%', top:finger.y*100 + '%' }}/>}
        </div>
      </DeviceFrame>
    </div>
    <figcaption className="touch-tools">
      <span role="status">{status}</span>
      {direct && <button type="button" className="touch-zoom" aria-label={view.scale > 1 ? (zh ? '还原比例' : 'Actual size') : (zh ? '放大两倍' : 'Zoom to 200%')}
        onClick={() => setView(view.scale > 1 ? initialView : zoomFrom(view, 2))}>{Math.round(view.scale*100)}%</button>}
      <button type="button" className="touch-reset" onClick={reset}>
        <svg width="15" height="15" viewBox="0 0 18 18" stroke="currentColor" fill="none" strokeWidth="1.65" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
          <path d="M3 7a6.3 6.3 0 1 1 .8 5M3 2.8V7h4.2"/>
        </svg>
        {zh ? '重置' : 'Reset'}
      </button>
    </figcaption>
  </>
}
