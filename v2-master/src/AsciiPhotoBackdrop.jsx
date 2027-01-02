import React, { useEffect, useRef } from 'react'
import './ascii-photo-backdrop.css'

const RAMP = ' .,:;i1tfLCG08@#'
const TIER_COLS = [96, 132, 176, 228, 288]
const SOURCE_IMAGE = '/assets/alpine.webp'

function clamp(value, min, max) {
  return value < min ? min : value > max ? max : value
}

function computeCover(vw, vh, artRatio) {
  const viewRatio = vw / Math.max(vh, 1)
  if (viewRatio > artRatio) {
    const drawW = vw
    const drawH = vw / artRatio
    return { drawW, drawH, offsetX: 0, offsetY: (vh - drawH) * 0.35 }
  }
  const drawH = vh
  const drawW = vh * artRatio
  return { drawW, drawH, offsetX: (vw - drawW) * 0.5, offsetY: 0 }
}

function renderTierToCanvas(img, cols, vw, vh, isDark) {
  const artRatio = (img.naturalWidth || 16) / Math.max(img.naturalHeight || 9, 1)
  const rows = Math.max(14, Math.round(cols / (artRatio * 1.92)))

  const sample = document.createElement('canvas')
  sample.width = cols
  sample.height = rows
  const sctx = sample.getContext('2d', { willReadFrequently: true })
  if (!sctx) return null
  sctx.drawImage(img, 0, 0, cols, rows)
  const rgba = sctx.getImageData(0, 0, cols, rows).data

  const scale = vw > 1440 ? 1440 / vw : 1
  const cw = Math.max(1, Math.round(vw * scale))
  const chPx = Math.max(1, Math.round(vh * scale))

  const layer = document.createElement('canvas')
  layer.width = cw
  layer.height = chPx
  const ctx = layer.getContext('2d')
  if (!ctx) return null

  ctx.clearRect(0, 0, cw, chPx)

  const { drawW, drawH, offsetX, offsetY } = computeCover(cw, chPx, artRatio)
  const cellW = drawW / cols
  const cellH = drawH / rows
  const fontSize = Math.max(4.2, cellH * 1.02)
  const fontWeight = isDark ? 400 : 600
  ctx.font = `${fontWeight} ${fontSize.toFixed(1)}px "JetBrains Mono", "SFMono-Regular", Consolas, ui-monospace, monospace`
  ctx.textBaseline = 'top'

  const rLen = RAMP.length - 1
  const alpha = isDark ? 0.42 : 0.48
  const minDensity = isDark ? 0.12 : 0.08
  let lastFill = ''

  for (let y = 0; y < rows; y++) {
    const py = offsetY + y * cellH
    if (py + cellH < 0 || py > chPx) continue
    const rowOff = y * cols * 4
    for (let x = 0; x < cols; x++) {
      const px = offsetX + x * cellW
      if (px + cellW < 0 || px > cw) continue
      const off = rowOff + x * 4
      const r = rgba[off]
      const g = rgba[off + 1]
      const b = rgba[off + 2]
      const lum = (0.299 * r + 0.587 * g + 0.114 * b) / 255

      const density = isDark ? Math.pow(lum, 1.32) : Math.pow(1 - lum, 0.88)
      if (density < minDensity) continue
      const ch = RAMP[Math.min(rLen, Math.max(0, Math.floor(density * rLen)))]
      if (ch === ' ') continue

      let fill
      if (isDark) {
        const rr = Math.min(200, Math.round((r * 0.54 + 22) / 16) * 16)
        const gg = Math.min(218, Math.round((g * 0.66 + 38) / 16) * 16)
        const bb = Math.min(240, Math.round((b * 0.86 + 62) / 16) * 16)
        fill = `rgba(${rr},${gg},${bb},${alpha})`
      } else {
        const rr = Math.round((r * 0.58 + 22) / 16) * 16
        const gg = Math.round((g * 0.62 + 34) / 16) * 16
        const bb = Math.round((b * 0.72 + 48) / 16) * 16
        fill = `rgba(${rr},${gg},${bb},${alpha})`
      }
      if (fill !== lastFill) {
        ctx.fillStyle = fill
        lastFill = fill
      }
      ctx.fillText(ch, px, py)
    }
  }

  return layer
}

export function AsciiPhotoBackdrop({ theme = 'light' }) {
  const rootRef = useRef(null)
  const canvasRef = useRef(null)
  const photoRef = useRef(null)

  useEffect(() => {
    const root = rootRef.current
    const canvas = canvasRef.current
    const photo = photoRef.current
    if (!root || !canvas || !photo) return

    const isDark = theme === 'dark'
    const reducedMotion = matchMedia('(prefers-reduced-motion: reduce)').matches

    let disposed = false
    let img = null
    let tierCache = new Array(TIER_COLS.length).fill(null)
    let vw = window.innerWidth
    let vh = window.innerHeight
    let rafId = 0
    let lastDrawKey = ''

    const syncCanvasSize = () => {
      vw = window.innerWidth
      vh = window.innerHeight
      const scale = vw > 1440 ? 1440 / vw : 1
      canvas.width = Math.max(1, Math.round(vw * scale))
      canvas.height = Math.max(1, Math.round(vh * scale))
      tierCache = new Array(TIER_COLS.length).fill(null)
      lastDrawKey = ''
    }

    const ensureTier = index => {
      if (!img) return null
      if (!tierCache[index]) {
        tierCache[index] = renderTierToCanvas(img, TIER_COLS[index], vw, vh, isDark)
      }
      return tierCache[index]
    }

    const getScrollState = () => {
      if (reducedMotion) {
        return { progress: 0.35, exitOpacity: 1 }
      }
      const scrollY = window.scrollY || window.pageYOffset || 0
      const streamSection = document.querySelector('.stream-story')
      let endY = vh * 2.1
      let fadeStart = vh * 2.85
      if (streamSection) {
        const rect = streamSection.getBoundingClientRect()
        const sectionTop = rect.top + scrollY
        const sectionBottom = sectionTop + rect.height
        endY = Math.max(vh * 1.15, sectionTop - vh * 0.16)
        fadeStart = sectionBottom - vh * 0.32
      }
      const progress = clamp(scrollY / Math.max(endY, 1), 0, 1)
      const fadeSpan = Math.max(vh * 0.85, 420)
      const exitOpacity = scrollY <= fadeStart ? 1 : clamp(1 - (scrollY - fadeStart) / fadeSpan, 0, 1)
      return { progress, exitOpacity }
    }

    const paintFrame = () => {
      rafId = 0
      if (disposed || !img) return

      const { progress, exitOpacity } = getScrollState()
      root.style.opacity = exitOpacity.toFixed(3)

      if (exitOpacity <= 0.004) {
        return
      }

      if (reducedMotion) {
        const tier = ensureTier(2)
        if (tier && lastDrawKey !== 'reduced') {
          const ctx = canvas.getContext('2d')
          if (ctx) {
            ctx.clearRect(0, 0, canvas.width, canvas.height)
            ctx.drawImage(tier, 0, 0)
          }
          lastDrawKey = 'reduced'
        }
        root.style.setProperty('--ascii-hero-lift', '0.15')
        canvas.style.opacity = isDark ? '0.68' : '1'
        photo.style.opacity = '0'
        return
      }

      const heroLift = clamp(progress / 0.42, 0, 1)
      root.style.setProperty('--ascii-hero-lift', heroLift.toFixed(3))

      const asciiStage = clamp(progress / 0.82, 0, 1)
      const photoBlend = clamp((progress - 0.72) / 0.26, 0, 1)
      const asciiFade = clamp(1 - (progress - 0.78) / 0.20, 0, 1)
      const heroGain = isDark ? 0.64 + 0.36 * heroLift : 1

      photo.style.opacity = photoBlend.toFixed(3)
      canvas.style.opacity = (asciiFade * heroGain).toFixed(3)

      if (asciiFade <= 0.004) {
        return
      }

      const pos = asciiStage * (TIER_COLS.length - 1)
      const lowIdx = Math.floor(pos)
      const highIdx = Math.min(TIER_COLS.length - 1, lowIdx + 1)
      const frac = pos - lowIdx

      const quantFrac = Math.round(frac * 16) / 16
      const drawKey = `${lowIdx}:${highIdx}:${quantFrac}`
      if (drawKey === lastDrawKey) return
      lastDrawKey = drawKey

      const lowLayer = ensureTier(lowIdx)
      const highLayer = highIdx !== lowIdx && quantFrac > 0.04 ? ensureTier(highIdx) : null
      const ctx = canvas.getContext('2d')
      if (!ctx || !lowLayer) return

      ctx.clearRect(0, 0, canvas.width, canvas.height)
      ctx.globalAlpha = highLayer ? 1 - quantFrac : 1
      ctx.drawImage(lowLayer, 0, 0)
      if (highLayer) {
        ctx.globalAlpha = quantFrac
        ctx.drawImage(highLayer, 0, 0)
      }
      ctx.globalAlpha = 1
    }

    const schedulePaint = () => {
      if (rafId || disposed) return
      rafId = requestAnimationFrame(paintFrame)
    }

    syncCanvasSize()

    const loader = new Image()
    loader.decoding = 'async'
    loader.onload = () => {
      if (disposed) return
      img = loader
      schedulePaint()
    }
    loader.src = SOURCE_IMAGE

    let resizeTimer = 0
    const onResize = () => {
      clearTimeout(resizeTimer)
      resizeTimer = setTimeout(() => {
        if (disposed) return
        syncCanvasSize()
        schedulePaint()
      }, 150)
    }

    window.addEventListener('scroll', schedulePaint, { passive: true })
    window.addEventListener('resize', onResize, { passive: true })

    if (document.fonts && document.fonts.ready) {
      document.fonts.ready.then(() => {
        if (disposed || !img) return
        tierCache = new Array(TIER_COLS.length).fill(null)
        lastDrawKey = ''
        schedulePaint()
      })
    }

    return () => {
      disposed = true
      cancelAnimationFrame(rafId)
      clearTimeout(resizeTimer)
      window.removeEventListener('scroll', schedulePaint)
      window.removeEventListener('resize', onResize)
    }
  }, [theme])

  return (
    <div className="ascii-backdrop" ref={rootRef} aria-hidden="true">
      <img
        ref={photoRef}
        className="ascii-backdrop-photo"
        src={SOURCE_IMAGE}
        alt=""
        decoding="async"
      />
      <canvas ref={canvasRef} className="ascii-backdrop-canvas" />
      <div className="ascii-backdrop-scrim" />
      <div className="ascii-backdrop-hero-veil" />
    </div>
  )
}
