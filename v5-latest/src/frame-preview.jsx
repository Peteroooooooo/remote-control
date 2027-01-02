import React, { useEffect, useRef, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { DeviceFrame, frameUrl } from './DeviceFrame'
import devices from './devices.json'
import './frame-preview.css'

const models = Object.keys(devices)
const byHash = () => models.includes(location.hash.slice(1)) ? location.hash.slice(1) : 'imac'

async function exportFrame(model, screenshot, fit) {
  const { size: [width, height], screen: [x, y, w, h, radius] } = devices[model]
  const frame = new Image()
  frame.src = frameUrl(model)
  await frame.decode()
  const canvas = document.createElement('canvas')
  canvas.width = width
  canvas.height = height
  const ctx = canvas.getContext('2d')
  if (screenshot) {
    ctx.save()
    ctx.roundRect(x, y, w, h, radius)
    ctx.clip()
    ctx.fillStyle = '#080d18'
    ctx.fillRect(x, y, w, h)
    const scale = (fit === 'cover' ? Math.max : Math.min)(w / screenshot.width, h / screenshot.height)
    const sw = screenshot.width * scale
    const sh = screenshot.height * scale
    ctx.drawImage(screenshot, x + (w - sw) / 2, y + (h - sh) / 2, sw, sh)
    ctx.restore()
  }
  ctx.drawImage(frame, 0, 0)
  const blob = await new Promise(resolve => canvas.toBlob(resolve))
  const link = document.createElement('a')
  link.download = model + (screenshot ? '-screen' : '') + '.png'
  link.href = URL.createObjectURL(blob)
  link.click()
  setTimeout(() => URL.revokeObjectURL(link.href), 3000)
}

function FramePreview() {
  const [model, choose] = useState(byHash)
  const [screen, setScreen] = useState(null)
  const [error, setError] = useState('')
  const [fit, setFit] = useState('contain')
  const [background, setBackground] = useState('light')
  const input = useRef()
  const seq = useRef(0)
  const { name, size: [width, height], screen: [, , w, h] } = devices[model]

  const select = key => {
    choose(key)
    history.replaceState(null, '', '#' + key)
  }
  const load = async file => {
    const id = ++seq.current
    setError('')
    if (!file) return setScreen(null)
    if (!/^image\/(png|jpeg|webp)$/.test(file.type)) return setError('请选用 PNG、JPEG 或 WebP 截图。')
    const image = new Image()
    image.src = URL.createObjectURL(file)
    try {
      await image.decode()
      if (id === seq.current) return setScreen(image)
    } catch {
      if (id === seq.current) setError('无法读取这张图片，请换一张截图。')
    }
    URL.revokeObjectURL(image.src)
  }
  useEffect(() => () => { if (screen) URL.revokeObjectURL(screen.src) }, [screen])
  useEffect(() => {
    const paste = e => { if (e.clipboardData.files.length) load(e.clipboardData.files[0]) }
    const change = () => choose(byHash())
    window.addEventListener('paste', paste)
    window.addEventListener('hashchange', change)
    return () => {
      window.removeEventListener('paste', paste)
      window.removeEventListener('hashchange', change)
    }
  }, [])
  const step = dir => select(models[(models.indexOf(model) + dir + models.length) % models.length])
  const download = () => exportFrame(model, screen, fit).catch(() => setError('导出失败，请重试。'))
  return <main data-bg={background} onDragOver={event => event.preventDefault()}
    onDrop={e => { e.preventDefault(); load(e.dataTransfer.files[0]) }}>
    <header>
      <a href="/"><img alt="" src="/assets/remote-control-icon.svg"/>Remote Control</a>
      <div className="modes">{['light','check','dark'].map((bg,i) =>
        <button key={bg} aria-pressed={background === bg} onClick={() => setBackground(bg)}>
          {['浅色','透明网格','深色'][i]}
        </button>)}</div>
    </header>
    <section>
      <div className="viewer">
        <button className="arrow" onClick={() => step(-1)} aria-label="上一台">‹</button>
        <div className="stage">
          <div className="sized" key={model} style={{'--ratio': width / height}}>
            <DeviceFrame model={model} loading="eager" alt={name}>
              {screen && <img src={screen.src} alt="截图预览" style={{objectFit:fit}}/>}
            </DeviceFrame>
          </div>
        </div>
        <button className="arrow" onClick={() => step(1)} aria-label="下一台">›</button>
      </div>
      <div aria-live="polite">
        <h1>{name}</h1>
        <p>机身 {width} × {height}　·　屏幕 {w} × {h} px</p>
      </div>
      <div className="actions">
        <input ref={input} type="file" accept="image/png,image/jpeg,image/webp" hidden
          onChange={e => { load(e.target.files[0]); e.target.value = '' }} />
        <button onClick={() => input.current.click()}>{screen ? '换一张' : '放入截图'}</button>
        {screen && <>
          <button onClick={() => setFit(fit === 'contain' ? 'cover' : 'contain')}>{fit === 'contain' ? '铺满屏幕' : '完整显示'}</button>
          <button onClick={() => load(null)}>清空</button>
        </>}
        <button className="primary" onClick={download}>导出 PNG</button>
      </div>
      <p role="status">{error || '可拖入或粘贴截图，仅在本机处理。'}</p>
    </section>
    <nav aria-label="选择机身">{models.map(key =>
      <button key={key} aria-label={devices[key].name} title={devices[key].name} aria-pressed={key === model}
        onClick={() => select(key)}><img src={frameUrl(key)} alt=""/></button>
    )}</nav>
  </main>
}

createRoot(document.getElementById('root')).render(<FramePreview />)
