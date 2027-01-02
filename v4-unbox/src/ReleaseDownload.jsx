import React, { useEffect, useLayoutEffect, useRef, useState } from 'react'
import './release-download.css'

export const repo = 'https://github.com/Peteroooooooo/remote-control'
export const releases = repo + '/releases'
const endpoint = 'https://api.github.com/repos/Peteroooooooo/remote-control/releases/latest'
export const mirror = 'https://cnb.cool/peteroooooooo/remote-control/-/releases'
const cacheKey = 'rc-releases-v1'
const ttl = 15 * 60 * 1000

// Match only known client packages. In particular, exclude rc-relay and updater metadata.
function identify(name) {
  if (name === 'remote-control.exe') return ['windows', 'x64']
  if (name === 'remote-control.apk') return ['android', 'arm64']
  if (name === 'remote-control-ios-unsigned.ipa') return ['ios', 'iOS / iPadOS']
  if (/^remote-control-harmonyos-v[\d.]+-unsigned\.hap$/.test(name)) return ['harmony', 'arm64']
  const mac = name.match(/^remote-control-macos-(arm64|x86_64)\.zip$/)
  if (mac) return ['macos', mac[1] === 'arm64' ? 'Apple Silicon' : 'Intel']
  const linux = name.match(/^remote-control-(desktop|headless)_[\d.]+_(amd64|arm64)(-legacy)?\.(?:deb|tar\.gz)$/)
  if (linux) return ['linux', linux[2], linux[3] ? 'legacy' : linux[1]]
}

function readRelease(data) {
  if (!/^v?[\d.]+$/.test(data?.tag_name) || !Array.isArray(data.assets)) return null
  const packages = {}
  for (const item of data.assets) {
    const match = identify(item.name)
    if (!match) continue
    const [platform, arch, kind] = match
    const href = releases + '/download/' + data.tag_name + '/' + item.name
    if (href !== item.browser_download_url) continue
    packages[platform] ??= []
    packages[platform].push({ name: item.name, arch, kind, href, size: (item.size / 1048576).toFixed(1) })
  }
  const order = ['desktop', 'legacy', 'headless']
  packages.linux?.sort((a, b) => order.indexOf(a.kind) - order.indexOf(b.kind))
  return { tag: data.tag_name, packages }
}

function cached() {
  try {
    const { time, data } = JSON.parse(sessionStorage.getItem(cacheKey))
    if (Date.now() - time < ttl) return readRelease(data)
  } catch { /* Missing, restricted or obsolete cache. */ }
  return null
}

export function useRelease() {
  const [release, setRelease] = useState(cached)
  useEffect(() => {
    if (release) return
    const controller = new AbortController()
    const timeout = setTimeout(() => controller.abort(), 6000)
    async function request() {
      try {
        const response = await fetch(endpoint, { signal: controller.signal, credentials: 'omit', referrerPolicy: 'no-referrer' })
        if (!response.ok) return
        const data = await response.json()
        const parsed = readRelease(data)
        if (!parsed || controller.signal.aborted) return
        setRelease(parsed)
        const assets = data.assets.map(({name, size, browser_download_url}) => ({name, size, browser_download_url}))
        sessionStorage.setItem(cacheKey, JSON.stringify({ time: Date.now(), data: { tag_name: parsed.tag, assets } }))
      } catch { /* Keep the public releases link usable offline or when rate limited. */ }
      finally { clearTimeout(timeout) }
    }
    request()
    return () => { clearTimeout(timeout); controller.abort() }
  }, [release])
  return release
}

function InstallOptions({ current, platform, zh, packages, version, close }) {
  const dialog = useRef(null)
  useLayoutEffect(() => {
    const node = dialog.current
    node.showModal()
    return () => node.close()
  }, [])
  const choices = {
    legacy: 'Ubuntu 20.04+ / Debian 11–12 · X11',
    desktop: 'Ubuntu 24.04 · X11 / Wayland',
    headless: zh ? '无头版 · 终端与文件传输' : 'Headless · Terminal and files',
  }
  const note = {
    ios: zh ? '安装前需要自行签名。也可以在 AltStore 或 SideStore 添加官方源。' : 'Sign the IPA before installing, or add the official source in AltStore or SideStore.',
    harmony: zh ? '下载未签名的 HAP 文件，通过 DevEco Studio 签名后安装。' : 'Sign the HAP in DevEco Studio before installing it.',
    macos: zh ? '在苹果菜单的「关于本机」中查看芯片类型。' : 'Check the chip in Apple menu → About This Mac.',
    linux: zh ? '根据系统和处理器选择安装包。' : 'Choose a package for your system and processor.',
  }
  const guide = {
    ios: repo + '/blob/main/docs/guides/' + (zh ? 'ios.md' : 'ios.en.md'),
    macos: repo + '/blob/main/docs/guides/macos.md',
    linux: repo + '/blob/main/apps/remote-control/src/linux/PACKAGING.md',
    harmony: zh ? repo + '#2-手机--平板控制电脑android--ios--harmonyos-next' : repo + '/blob/main/README.en.md',
  }
  return <dialog ref={dialog} className="install-choices" aria-label={current.label}
    onCancel={close} onClick={e => { if(e.target === dialog.current) close() }}>
    <div>
      <button type="button" aria-label={zh ? '关闭' : 'Close'} onClick={close}>×</button>
      <h3>{current.label} <small>{version}</small></h3>
      <p>{note[platform]}</p>
      <div className="install-files">
        {packages.map(file => <a key={file.name} href={file.href}>
          <span><strong>{file.arch}</strong>
            <small>{choices[file.kind] || (platform === 'macos' ? file.name.includes('arm64') ? 'arm64 · ZIP' : 'x86_64 · ZIP' : current[zh ? 'zh' : 'en'])}</small>
          </span>
          <span>{file.size} MB ↓</span>
        </a>)}
      </div>
      <div className="install-docs">
        <a href={guide[platform]} target="_blank" rel="noreferrer">{zh ? '安装指南' : 'Setup guide'}</a>
        <a href={releases} target="_blank" rel="noreferrer">GitHub</a>
        <a href={mirror} target="_blank" rel="noreferrer">{zh ? 'CNB 镜像' : 'CNB mirror'}</a>
      </div>
    </div>
  </dialog>
}

export function ReleaseDownload({ current, platform, zh, release, children }) {
  const [open, setOpen] = useState(false)
  const packages = release?.packages[platform] || []
  const chooser = packages.length > 0 && ['macos', 'linux', 'ios', 'harmony'].includes(platform)
  if (chooser) return <>
    <button type="button" className="download-button" aria-haspopup="dialog" onClick={() => setOpen(true)}>
      {children}
      <svg width="19" height="19" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="m5 8 5 5 5-5"/></svg>
    </button>
    {open && <InstallOptions current={current} platform={platform} zh={zh} packages={packages} version={release.tag} close={() => setOpen(false)}/>}
  </>
  const href = !platform ? '#platforms' : packages[0]?.href ?? releases + '/latest'
  return <a className="download-button" href={href}
    target={platform && !packages.length ? '_blank' : undefined} rel="noreferrer"
    onClick={() => { if (!platform) document.querySelector('.platform-chip')?.focus({ preventScroll: true }) }}>
    {children}
    {platform && <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M12 3v11m0 0 4-4m-4 4-4-4M4 17v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-2"/></svg>}
  </a>
}
