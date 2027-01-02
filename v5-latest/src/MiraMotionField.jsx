import React, { useEffect, useRef } from 'react'

const clamp = (value, min = 0, max = 1) => Math.max(min, Math.min(max, value))
const hash = seed => {
  const value = Math.sin(seed * 127.1 + 311.7) * 43758.5453
  return value - Math.floor(value)
}
const pointOnCurve = (t, start, c1, c2, end) => {
  const u = 1 - t
  return {
    x: u * u * u * start.x + 3 * u * u * t * c1.x + 3 * u * t * t * c2.x + t * t * t * end.x,
    y: u * u * u * start.y + 3 * u * u * t * c1.y + 3 * u * t * t * c2.y + t * t * t * end.y,
  }
}

// On pale backgrounds, use deeper inks for the routes and their moving packets.
const lightRoutes = ['#2767ca', '#008b78', '#b47513', '#7851c0', '#c34c78', '#087e9b']

function roundRect(context, x, y, width, height, radius) {
  const r = Math.min(radius, width / 2, height / 2)
  context.beginPath()
  context.moveTo(x + r, y)
  context.arcTo(x + width, y, x + width, y + height, r)
  context.arcTo(x + width, y + height, x, y + height, r)
  context.arcTo(x, y + height, x, y, r)
  context.arcTo(x, y, x + width, y, r)
  context.closePath()
}


export function MiraMotionField({ theme, stations, layout, active = true, step = 0, cycleKey = 0, hovered = -1 }) {
  const canvasRef = useRef(null)
  const activeRef = useRef(active)
  const themeRef = useRef(theme)
  const stepRef = useRef(step)
  const hoveredRef = useRef(hovered)
  const renderRef = useRef(null)

  activeRef.current = active
  themeRef.current = theme
  stepRef.current = step
  hoveredRef.current = hovered

  useEffect(() => {
    const canvas = canvasRef.current
    const stage = canvas?.parentElement
    if (!canvas || !stage) return undefined

    let frame = 0
    const epoch = performance.now()
    let stepEpoch = epoch
    let lastStep = stepRef.current
    let width = 0
    let height = 0
    let dpr = 1
    let pointerX = 0
    let pointerY = 0
    const reduced = window.matchMedia('(prefers-reduced-motion: reduce)')
    const dots = Array.from({ length: 200 }, (_, index) => ({
      x: hash(index + 11),
      y: hash(index + 211),
      size: index % 11 === 0 ? 2 : index % 4 === 0 ? 1.5 : 1,
      phase: hash(index + 811) * Math.PI * 2,
    }))

    const resize = () => {
      const rect = stage.getBoundingClientRect()
      dpr = Math.min(2, window.devicePixelRatio || 1)
      width = Math.max(1, rect.width)
      height = Math.max(1, rect.height)
      canvas.width = Math.round(width * dpr)
      canvas.height = Math.round(height * dpr)
      canvas.style.width = String(width) + 'px'
      canvas.style.height = String(height) + 'px'
    }

    const draw = now => {
      frame = 0
      if (!width || !height) resize()
      const context = canvas.getContext('2d')
      if (!context) return

      const isStatic = reduced.matches || !activeRef.current
      const elapsed = isStatic ? 0 : Math.max(0, (now - epoch) / 1000)
      const drift = elapsed
      const currentStep = stepRef.current
      const light = themeRef.current !== 'dark'
      const success = light ? '#078b67' : '#64edb8'
      if (lastStep !== currentStep) {
        lastStep = currentStep
        stepEpoch = now
      }
      // A staggered dispatch fans out; replies reach the hub on a shared beat.
      const beat = isStatic ? 0.52 : ((now - stepEpoch) / (currentStep === 2 ? 1450 : 1750)) % 1
      const activeIdx = hoveredRef.current
      const isWide = layout === 'wide'

      context.setTransform(dpr, 0, 0, dpr, 0, 0)
      context.clearRect(0, 0, width, height)

      const cx = width * 0.5 + pointerX * 4
      const cy = height * (isWide ? 0.5 : 0.48) + pointerY * 3
      const nodeRadius = Math.max(24, Math.min(width, height) * (isWide ? 0.06 : 0.08))
      const hubRadius = nodeRadius * 1.45

      for (const dot of dots) {
        const twinkle = 0.11 + 0.1 * Math.sin(drift * 0.58 + dot.phase)
        context.fillStyle = 'rgba(118, 157, 211, ' + Math.max(0.035, twinkle) + ')'
        context.fillRect(dot.x * width, dot.y * height, dot.size, dot.size)
      }

      context.strokeStyle = 'rgba(122, 156, 201, .1)'
      context.lineWidth = 1
      for (let i = 0; i < 9; i += 1) {
        const y = height * (0.16 + i * 0.085)
        const startX = width * (0.06 + hash(i + 19) * 0.16)
        const endX = width * (0.54 + hash(i + 39) * 0.34)
        context.beginPath()
        context.moveTo(startX, y)
        context.lineTo(endX, y)
        context.stroke()
      }

      const routes = stations.map((station, index) => {
        const [x, y] = station[layout]
        const px = width * x / 100
        const py = height * y / 100
        const side = index < 3 ? -1 : 1
        const row = index % 3

        const start = isWide
          ? {
              x: cx + side * width * 0.15,
              y: cy + (row - 1) * height * 0.12,
            }
          : {
              x: cx + (row - 1) * width * 0.18,
              y: cy + side * height * 0.14,
            }

        const end = {
          x: px + pointerX * (index % 2 ? 6 : -6),
          y: py + (isStatic ? 0 : Math.sin(drift * 1.05 + index * 0.76) * 2.5) + pointerY * (index % 2 ? 4 : -4),
        }

        const midX = (start.x + end.x) / 2
        const midY = (start.y + end.y) / 2
        const c1 = isWide
          ? { x: midX, y: start.y }
          : { x: start.x, y: midY + side * height * 0.03 }
        const c2 = isWide
          ? { x: midX, y: end.y }
          : { x: end.x, y: midY - side * height * 0.03 }

        return { station, index, start, end, c1, c2 }
      })

      routes.forEach(({ station, index, start, end, c1, c2 }) => {
        const baseColor = light ? lightRoutes[index % lightRoutes.length] : station.color
        const routeColor = currentStep === 2 ? success : baseColor
        const isHighlighted = activeIdx === index
        const dimFactor = activeIdx >= 0 && !isHighlighted ? 0.45 : 1

        context.save()
        context.globalAlpha = (isHighlighted ? 0.72 : currentStep === 0 ? 0.28 : 0.42) * dimFactor
        context.strokeStyle = routeColor
        context.lineWidth = isHighlighted ? 1.8 : 1.2
        context.setLineDash(currentStep === 0 ? [1, 8] : [2, 6])
        context.lineDashOffset = isStatic || currentStep === 0 ? 0 : (currentStep === 2 ? 1 : -1) * drift * 14
        context.beginPath()
        context.moveTo(start.x, start.y)
        context.bezierCurveTo(c1.x, c1.y, c2.x, c2.y, end.x, end.y)
        context.stroke()
        context.restore()

        const delay = index * 0.035
        const progress = clamp((beat - delay) / (currentStep === 2 ? 0.8 - delay : 0.62))
        if (currentStep > 0 && progress > 0 && progress < 1) {
          const direction = currentStep === 2 ? -1 : 1
          const t = direction < 0 ? 1 - progress : progress
          context.save()
          context.fillStyle = routeColor
          for (let i = 2; i >= 0; i -= 1) {
            const tail = t - direction * i * 0.045
            if (tail < 0 || tail > 1) continue
            const point = pointOnCurve(tail, start, c1, c2, end)
            const size = 4 - i
            context.globalAlpha = (0.9 - i * 0.3) * dimFactor
            context.fillRect(Math.round(point.x - size / 2), Math.round(point.y - size / 2), size, size)
          }
          context.restore()
        }

        context.save()
        context.translate(end.x, end.y)
        context.globalAlpha = (isHighlighted ? 0.95 : 0.48) * dimFactor
        context.strokeStyle = routeColor
        context.lineWidth = isHighlighted ? 2.4 : 1.5
        context.setLineDash(isHighlighted ? [4, 4] : [])
        context.beginPath()
        context.arc(0, 0, nodeRadius * (isHighlighted ? 1.04 : 0.94), 0, Math.PI * 2)
        context.stroke()

        context.globalAlpha = (isHighlighted ? 0.16 : 0.1) * dimFactor
        context.fillStyle = routeColor
        context.beginPath()
        context.arc(0, 0, nodeRadius * 0.78, 0, Math.PI * 2)
        context.fill()

        const flare = 2.5 + Math.sin(drift * 3 + index) * 0.7
        context.globalAlpha = (isHighlighted ? 0.92 : 0.72) * dimFactor
        context.fillStyle = routeColor
        context.fillRect(-nodeRadius * 1.0, -flare / 2, flare, flare)
        context.fillRect(nodeRadius * 0.74, nodeRadius * 0.5, flare, flare)
        context.restore()

        if (currentStep === 1) {
          const arrival = isStatic ? 0.6 : Math.max(0, 1 - Math.abs(beat - delay - 0.62) / 0.15)
          context.save()
          context.globalAlpha = (0.18 + arrival * 0.52) * dimFactor
          context.fillStyle = baseColor
          context.fillRect(end.x - nodeRadius * 0.16, end.y + nodeRadius * 0.72, nodeRadius * 0.32, 3)
          context.restore()
        }
      })

      context.save()
      context.translate(cx, cy)
      const gathered = currentStep === 2 ? Math.max(0, 1 - Math.abs(beat - 0.8) / 0.16) : 0
      const pulse = isStatic ? 1 : 1 + Math.sin(drift * 1.5) * 0.015 + gathered * 0.05
      context.scale(pulse, pulse)
      const hubColor = currentStep === 2 ? success : '#6c9ce9'
      context.globalAlpha = currentStep === 0 ? 0.24 : 0.34 + gathered * 0.32
      context.strokeStyle = hubColor
      context.lineWidth = 1.4
      context.setLineDash([3, 6])
      context.beginPath()
      context.arc(0, 0, hubRadius, 0, Math.PI * 2)
      context.stroke()
      context.setLineDash([])
      context.globalAlpha = 0.75
      context.fillStyle = hubColor
      roundRect(context, -4, -4, 8, 8, 1)
      context.fill()
      context.globalAlpha = 0.56
      context.fillRect(-hubRadius * 1.52, -1, hubRadius * 0.4, 2)
      context.fillRect(hubRadius * 1.12, -1, hubRadius * 0.4, 2)
      context.restore()

      if (!isStatic) {
        frame = requestAnimationFrame(draw)
      }
    }

    const requestSingleFrame = () => {
      if (!frame) frame = requestAnimationFrame(draw)
    }
    renderRef.current = requestSingleFrame

    const onMove = event => {
      if (event.pointerType === 'touch' || reduced.matches) return
      const bounds = stage.getBoundingClientRect()
      pointerX = clamp((event.clientX - bounds.left) / bounds.width - 0.5, -0.5, 0.5)
      pointerY = clamp((event.clientY - bounds.top) / bounds.height - 0.5, -0.5, 0.5)
      if (!activeRef.current) requestSingleFrame()
    }
    const onLeave = () => {
      pointerX = 0
      pointerY = 0
      if (!activeRef.current || reduced.matches) requestSingleFrame()
    }
    const onMotionChange = () => {
      if (reduced.matches) {
        pointerX = 0
        pointerY = 0
      }
      requestSingleFrame()
    }
    const onResize = () => {
      resize()
      requestSingleFrame()
    }

    resize()
    reduced.addEventListener('change', onMotionChange)
    stage.addEventListener('pointermove', onMove, { passive: true })
    stage.addEventListener('pointerleave', onLeave, { passive: true })
    window.addEventListener('resize', onResize)
    requestSingleFrame()

    return () => {
      renderRef.current = null
      if (frame) cancelAnimationFrame(frame)
      reduced.removeEventListener('change', onMotionChange)
      stage.removeEventListener('pointermove', onMove)
      stage.removeEventListener('pointerleave', onLeave)
      window.removeEventListener('resize', onResize)
    }
  }, [stations, layout, cycleKey, active])

  useEffect(() => {
    renderRef.current?.()
  }, [step, hovered, theme])

  return <canvas className="mira-motion-field" ref={canvasRef} aria-hidden="true" />
}
