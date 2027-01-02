import React, { useEffect, useRef, useState } from 'react'
import { DeviceFrame } from './DeviceFrame'
import './clarity.css'

const SOURCE = '/assets/alpine.webp'
const RAMP = ' .:-=+*#%@'
const clamp = (v, lo = 0, hi = 1) => Math.min(hi, Math.max(lo, v))
const span = (p, a, b) => clamp((p - a) / (b - a))

// The picture resolves from ASCII to blocks to the sharp image as the display scrolls into place.
function paint(canvas, img, p) {
  const box = canvas.parentElement.getBoundingClientRect()
  const dpr = Math.min(2, window.devicePixelRatio || 1)
  const W = Math.max(1, Math.round(box.width * dpr))
  const H = Math.max(1, Math.round(box.height * dpr))
  if (canvas.width !== W || canvas.height !== H) { canvas.width = W; canvas.height = H }
  const ctx = canvas.getContext('2d')
  const ascii = 1 - span(p, .3, .44)
  const blocks = 1 - span(p, .8, .94)
  canvas.style.opacity = blocks.toFixed(3)
  if (!blocks) return
  ctx.globalAlpha = 1
  ctx.fillStyle = '#05070b'
  ctx.fillRect(0, 0, W, H)
  if (ascii) {
    // ASCII: sample one colour per cell and draw a glyph by brightness.
    // Glyph cells stay readable on narrow screens: about 21 px wide at first, 8 px at the end.
    const from = Math.max(28, box.width / 21), to = Math.max(56, box.width / 7.8)
    const cols = Math.round((from + (to - from) * span(p, 0, .4)) / 4) * 4
    const cw = W / cols, ch = cw * 1.9
    const rows = Math.ceil(H / ch)
    const grid = paint.grid || (paint.grid = document.createElement('canvas'))
    grid.width = cols; grid.height = rows
    const gctx = grid.getContext('2d', { willReadFrequently: true })
    gctx.drawImage(img, 0, 0, cols, rows)
    const data = gctx.getImageData(0, 0, cols, rows).data
    ctx.font = `600 ${Math.round(ch * .92)}px ui-monospace, Consolas, monospace`
    ctx.textAlign = 'center'
    ctx.textBaseline = 'middle'
    for (let y = 0; y < rows; y++) {
      for (let x = 0; x < cols; x++) {
        const i = (y * cols + x) * 4
        const r = data[i], g = data[i + 1], b = data[i + 2]
        const lum = (r * .299 + g * .587 + b * .114) / 255
        const glyph = RAMP[Math.min(RAMP.length - 1, Math.floor(lum * RAMP.length))]
        if (glyph === ' ') continue
        ctx.fillStyle = `rgb(${r},${g},${b})`
        ctx.fillText(glyph, x * cw + cw / 2, y * ch + ch / 2)
      }
    }
  }
  if (ascii === 1) return
  // Mosaic: downscale, then scale back up without smoothing; it fades in over the ASCII layer.
  const block = Math.max(1, Math.round((30 - 28 * span(p, .3, .9)) * dpr))
  const sw = Math.max(2, Math.round(W / block)), sh = Math.max(2, Math.round(H / block))
  const small = paint.small || (paint.small = document.createElement('canvas'))
  small.width = sw; small.height = sh
  small.getContext('2d').drawImage(img, 0, 0, sw, sh)
  ctx.imageSmoothingEnabled = false
  ctx.globalAlpha = 1 - ascii
  ctx.drawImage(small, 0, 0, W, H)
  ctx.globalAlpha = 1
}

function readout(p, zh) {
  const res = p < .34 ? '540p' : p < .6 ? '1080p' : p < .86 ? '1440p' : '4K'
  const fps = Math.round(24 + 120 * (1 - Math.pow(1 - clamp(p / .92), 2.2)))
  const chroma = p < .86 ? '4:2:0' : '4:4:4'
  const link = p < .2 ? (zh ? '正在连接' : 'Connecting') : (zh ? '直连 · 6 ms' : 'Direct · 6 ms')
  return { res, fps, chroma, link }
}

export function ClarityStory({ zh, kicker, title, body }) {
  const track = useRef(null)
  const canvas = useRef(null)
  const [p, setP] = useState(() => matchMedia('(prefers-reduced-motion: reduce)').matches ? 1 : 0)

  useEffect(() => {
    if (matchMedia('(prefers-reduced-motion: reduce)').matches) return
    const img = new Image()
    img.decoding = 'async'
    img.src = SOURCE
    let raf = 0, near = false, last = -1
    const update = () => {
      raf = 0
      // The display stays pinned while the track scrolls past; progress spans the pinned stretch.
      const rect = track.current.getBoundingClientRect()
      const next = clamp(-rect.top / Math.max(1, rect.height - innerHeight))
      const q = Math.round(next * 200) / 200
      if (q === last) return
      last = q
      setP(q)
      if (img.complete && img.naturalWidth) paint(canvas.current, img, q)
    }
    const schedule = () => { if (near && !raf) raf = requestAnimationFrame(update) }
    const watch = new IntersectionObserver(([entry]) => {
      near = entry.isIntersecting
      if (near) { last = -1; schedule() }
    }, { rootMargin: '200px 0px' })
    img.onload = () => { last = -1; schedule() }
    watch.observe(track.current)
    addEventListener('scroll', schedule, { passive: true })
    addEventListener('resize', () => { last = -1; schedule() }, { passive: true })
    return () => {
      watch.disconnect()
      removeEventListener('scroll', schedule)
      if (raf) cancelAnimationFrame(raf)
    }
  }, [])

  const now = readout(p, zh)
  const specs = [
    ['4K', zh ? '最高分辨率' : 'Max resolution'],
    ['144', zh ? '最高帧率' : 'Max frame rate', 'fps'],
    ['4:4:4', zh ? '色度采样' : 'Chroma sampling'],
  ]
  return <section className="clarity-story" id="features" aria-labelledby="stream-story-title">
    <div className="section-head is-center reveal">
      <span className="section-kicker">{kicker}</span>
      <h2 id="stream-story-title">{title}</h2>
      <p>{body}</p>
    </div>
    <div className="clarity-track" ref={track}>
    <div className="clarity-pin">
    <figure className="clarity-display" data-sharp={p >= .94}>
      <DeviceFrame model="studio-display">
        <div className="clarity-screen">
          <img src={SOURCE} alt={zh ? '远程桌面画面从低码率恢复到 4K 清晰画质的示意' : 'Remote picture resolving from low bitrate to sharp 4K'} loading="lazy"/>
          <canvas ref={canvas} aria-hidden="true"/>
          <div className="clarity-hud" aria-hidden="true">
            <span className="clarity-chip"><i data-live={p >= .2}/>{now.link}</span>
            <span className="clarity-chip is-mono"><b>{now.res}</b><em>{now.fps} fps</em><em>{now.chroma}</em></span>
          </div>
        </div>
      </DeviceFrame>
      <figcaption>{zh ? '画面示意：随滚动从低码率恢复到 4K 4:4:4' : 'Illustration: the picture sharpens to 4K 4:4:4 as you scroll'}</figcaption>
    </figure>
    </div>
    </div>
    <div className="spec-row reveal">
      {specs.map(([value, label, unit]) => <div key={label}>
        <strong>{value}{unit && <em>{unit}</em>}</strong>
        <small>{label}</small>
      </div>)}
    </div>
    <p className="fine-print">{zh ? '实际表现取决于平台、设备、网络及编码设置。' : 'Performance depends on OS, hardware, network and codec.'}</p>
  </section>
}
