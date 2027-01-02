import React, { useCallback, useEffect, useRef } from 'react'
import './screenshot-lens.css'

// A second view of the same pixels. Only the edge of the loupe gets a highlight.
export function ScreenshotLens({ source, alt, width, height, enabled = true, fit = 'fill' }) {
  const image = useRef(null)
  const lens = useRef(null)

  const pointer = useRef(null)
  const position = useCallback(() => {
    if (!enabled || !pointer.current || !lens.current) return
    const glass = lens.current
    const photo = image.current
    const box = photo.getBoundingClientRect()
    if (!box.width || !box.height || !photo.naturalWidth) return
    // The clarity screen uses object-fit: cover. Map back through the crop
    // before sampling, otherwise features jump as they cross the rim.
    const scale = Math.max(box.width / photo.naturalWidth, box.height / photo.naturalHeight)
    const w = fit === 'cover' ? photo.naturalWidth * scale : box.width
    const h = fit === 'cover' ? photo.naturalHeight * scale : box.height
    const x = pointer.current.x - box.left
    const y = pointer.current.y - box.top
    if (x < 0 || y < 0 || x > box.width || y > box.height) {
      glass.hidden = true
      pointer.current = null
      return
    }
    const zoom = 1.85
    glass.hidden = false
    const r = glass.offsetWidth / 2
    glass.style.backgroundSize = `${w * zoom}px ${h * zoom}px`
    glass.style.backgroundPosition = `${r - (x + (w - box.width) / 2) * zoom}px ${r - (y + (h - box.height) / 2) * zoom}px`
    glass.style.transform = `translate3d(${x - r}px, ${y - r}px, 0)`
  }, [enabled, fit])

  useEffect(() => {
    if (!enabled) return
    // A pointer can arrive before lazy decoding ends or during the last scroll frame.
    window.addEventListener('scroll', position, { passive: true })
    window.addEventListener('resize', position)
    return () => {
      pointer.current = null
      window.removeEventListener('scroll', position)
      window.removeEventListener('resize', position)
    }
  }, [enabled, position])

  function move(event) {
    if (!enabled || event.pointerType !== 'mouse' || !matchMedia('(min-width: 741px) and (hover: hover) and (pointer: fine)').matches) return
    pointer.current = { x: event.clientX, y: event.clientY }
    position()
  }
  function hide() {
    pointer.current = null
    if (lens.current) lens.current.hidden = true
  }

  return <span className="screenshot-lens" data-enabled={enabled} onPointerEnter={move} onPointerMove={move}
    onPointerLeave={hide} onPointerCancel={hide}>
    <img ref={image} src={source} onLoad={position} alt={alt} width={width} height={height}
      loading="lazy" decoding="async" draggable="false" style={{ objectFit: fit }}/>
    {enabled && <span key={source} ref={lens} hidden aria-hidden="true"
      className="lens-glass" style={{backgroundImage: `url("${source}")`}}/>}
  </span>
}
