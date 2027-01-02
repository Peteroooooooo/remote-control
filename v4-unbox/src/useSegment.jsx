import React, { useLayoutEffect, useRef } from 'react'

// Slides one indicator behind the pressed or selected item of a segmented control.
// The container must be positioned and render <SegIndicator/> as a direct child.
export function useSegment(deps) {
  const ref = useRef(null)
  useLayoutEffect(() => {
    const box = ref.current
    const indicator = box?.querySelector(':scope > .seg-indicator')
    if (!indicator) return
    const place = () => {
      const active = box.querySelector(':scope > [aria-pressed="true"], :scope > [aria-selected="true"]')
      indicator.style.opacity = active ? '1' : '0'
      if (!active) return
      box.style.setProperty('--ix', active.offsetLeft + 'px')
      box.style.setProperty('--iy', active.offsetTop + 'px')
      box.style.setProperty('--iw', active.offsetWidth + 'px')
      box.style.setProperty('--ih', active.offsetHeight + 'px')
    }
    place()
    const frame = requestAnimationFrame(() => { indicator.dataset.ready = 'true' })
    const resize = new ResizeObserver(place)
    resize.observe(box)
    for (const item of box.children) if (item !== indicator) resize.observe(item)
    return () => {
      cancelAnimationFrame(frame)
      resize.disconnect()
    }
  }, deps)
  return ref
}

export function SegIndicator() {
  return <span className="seg-indicator" data-ready="false" aria-hidden="true"/>
}
