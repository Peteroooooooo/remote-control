import React from 'react'
import devices from './devices.json'
import './device-frame.css'

export const frameUrl = model => `/assets/devices/${model}.webp`
const percent = (value, total) => (100 * value / total) + '%'

// The chassis is a transparent foreground. Only the content underneath gets clipped.
export function DeviceFrame({ model, children, className = '', loading = 'lazy', alt = '' }) {
  const { size: [width, height], screen: [x, y, w, h, radius] } = devices[model]
  const radii = [radius].flat()
  const curve = total => radii.map(r => percent(r, total)).join(' ')
  return (
    <div className={`device-frame ${className}`} data-model={model}
      style={{ aspectRatio: `${width} / ${height}` }}>
      {children && <div className="device-frame-screen" style={{
        left: percent(x, width), top: percent(y, height),
        width: percent(w, width), height: percent(h, height),
        borderRadius: curve(w) + ' / ' + curve(h),
      }}>{children}</div>}
      <img className="device-frame-body" width={width} height={height} src={frameUrl(model)}
        draggable="false" loading={loading} decoding="async" alt={alt} />
    </div>
  )
}
