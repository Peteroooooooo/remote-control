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

export function installGuide(platform, zh) {
  const readme = zh ? repo : repo + '/blob/main/README.en.md'
  const guides = repo + '/blob/main/docs/guides/'
  switch (platform) {
    case 'windows': return readme + (zh ? '#1-远程桌面windows--macos--linux' : '#1-remote-desktop-windows--macos--linux')
    case 'macos': return guides + 'macos.md'
    case 'linux': return repo + '/blob/main/apps/remote-control/src/linux/PACKAGING.md'
    case 'android': return guides + (zh ? 'android.md' : 'android.en.md')
    case 'ios': return guides + (zh ? 'ios.md' : 'ios.en.md')
    case 'harmony': return readme + (zh ? '#2-手机--平板控制电脑android--ios--harmonyos-next' : '#2-control-a-computer-from-your-phone--tablet-android--ios--harmonyos-next')
  }
}

function installInfo(platform, zh) {
  switch (platform) {
    case 'macos':
      return {
        note: zh ? '选择与 Mac 芯片匹配的 ZIP 安装包。' : 'Choose the ZIP for your Mac’s processor.',
        question: zh ? '怎么查看芯片？' : 'Which processor do I have?',
        steps: zh ? ['打开苹果菜单，选择「关于本机」。', '芯片为 Apple M 系列时选 Apple Silicon，处理器为 Intel 时选 Intel。'] :
          ['Open the Apple menu and choose About This Mac.', 'For an Apple M-series chip, choose Apple Silicon. For an Intel processor, choose Intel.'],
      }
    case 'linux':
      return {
        note: zh ? '先选系统环境，再选处理器架构。' : 'Choose your environment, then your processor architecture.',
        question: zh ? '怎么确认系统和架构？' : 'How do I check my system?',
        steps: zh ? ['在终端输入 cat /etc/os-release 查看发行版和版本。', '运行 uname -m。x86_64 选 amd64，aarch64 选 arm64。'] :
          ['Run cat /etc/os-release to check your Linux distribution and version.', 'Run uname -m. For x86_64 choose amd64, and for aarch64 choose arm64.'],
      }
    case 'ios':
      return {
        note: zh ? 'IPA 未签名，需要通过侧载工具签名安装。' : 'The IPA is unsigned. Sign and install it with a sideloading tool.',
        question: zh ? '如何安装到 iPhone 或 iPad？' : 'How do I install the IPA?',
        steps: zh ? ['下载 IPA 后，在 AltStore 或 SideStore 中选择该文件，按提示完成签名和安装。', '在设备上按系统提示开启开发者模式并信任对应证书。后续可在工具中添加官方源以获取更新。'] :
          ['Download the IPA, open it in AltStore or SideStore and follow the prompts to sign and install.', 'If prompted, enable Developer Mode and trust the signing certificate. Add the official source in your tool for updates.'],
      }
    case 'harmony':
      return {
        note: zh ? 'HAP 未签名，需要通过 DevEco Studio 签名后安装。' : 'The HAP is unsigned. Sign it in DevEco Studio before installing.',
        question: zh ? '如何安装到鸿蒙设备？' : 'How do I install the HAP?',
        steps: zh ? ['在电脑上下载 HAP，连接已开启开发者模式的鸿蒙设备。', '在 DevEco Studio 中配置适用于该设备的签名，签名后将 HAP 安装到设备上。'] :
          ['Download the HAP on your computer. Connect a HarmonyOS device with Developer Mode enabled.', 'Configure signing for the device in DevEco Studio. Sign the HAP and install the signed package.'],
      }
  }
}

function PackageList({ platform, packages, zh }) {
  const flavors = {
    desktop: [zh ? '桌面版' : 'Desktop', 'Ubuntu 24.04 · X11 / Wayland'],
    legacy: [zh ? '兼容版' : 'Legacy', 'Debian 11–12 / Ubuntu 20.04+ · X11'],
    headless: [zh ? '无头版' : 'Headless', zh ? '仅终端和文件传输' : 'Terminal and file transfer only'],
  }
  const fileLink = file => (
    <a key={file.name} href={file.href} title={file.name}>
      <strong>{file.arch}</strong>
      <span>{file.size} MB
        <svg width="16" height="16" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
          <path d="M10 2v10m-4-4 4 4 4-4M3 13v2a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2v-2"/>
        </svg>
      </span>
    </a>
  )
  if (platform !== 'linux') return <div className="install-files">{packages.map(fileLink)}</div>
  return <div className="install-files">
    {Object.entries(flavors).map(([kind, [label, hint]]) => {
      const files = packages.filter(file => file.kind === kind)
      if (!files.length) return null
      return <fieldset key={kind}>
        <legend>{label} <small>{kind === 'headless' ? '.tar.gz' : '.deb'}</small></legend>
        <p>{hint}</p>
        <div>{files.map(fileLink)}</div>
      </fieldset>
    })}
  </div>
}

function InstallOptions({ current, platform, zh, packages, version, close }) {
  const dialog = useRef(null)
  const [expanded, setExpanded] = useState(false)
  const { note, question, steps } = installInfo(platform, zh)
  const helpId = React.useId()
  useLayoutEffect(() => {
    const node = dialog.current
    node.showModal()
    return () => node.close()
  }, [])
  const title = zh && platform === 'harmony' ? '鸿蒙 NEXT' : current.label
  return <dialog ref={dialog} className="install-choices" aria-label={title} aria-describedby={helpId + '-note'}
    onCancel={close} onClick={e => { if (e.target === dialog.current) close() }}>
    <div className="install-sheet">
      <div className="install-head">
        <h3>{title} <small>{version}</small></h3>
        <button type="button" aria-label={zh ? '关闭' : 'Close'} onClick={close}>
          <svg width="18" height="18" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" aria-hidden="true"><path d="m5 5 10 10M5 15 15 5"/></svg>
        </button>
      </div>
      <p className="install-note" id={helpId + '-note'}>{note}</p>
      <button type="button" className="install-help-toggle" aria-expanded={expanded}
        aria-controls={helpId} onClick={() => setExpanded(value => !value)}>
        {question}
        <svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="m4 6 4 4 4-4"/></svg>
      </button>
      <div id={helpId} className="install-help" aria-hidden={!expanded}>
        <div><ol>{steps.map(step => <li key={step}>{step}</li>)}</ol></div>
      </div>
      <PackageList packages={packages} platform={platform} zh={zh} />
      <div className="install-docs">
        <a href={installGuide(platform, zh)} target="_blank" rel="noreferrer">{zh ? '安装指南' : 'Setup guide'}</a>
        <a href={releases} target="_blank" rel="noreferrer">GitHub</a>
        <a href={mirror} target="_blank" rel="noreferrer">{zh ? 'CNB 镜像' : 'CNB mirror'}</a>
      </div>
    </div>
  </dialog>
}

export function ReleaseDownload({ current, platform, zh, release, children, className = 'download-button' }) {
  const [open, setOpen] = useState(false)
  const packages = release?.packages[platform] || []
  const chooser = packages.length > 0 && ['macos', 'linux', 'ios', 'harmony'].includes(platform)
  if (chooser) return <>
    <button type="button" className={className} aria-haspopup="dialog" onClick={() => setOpen(true)}>
      {children}
      <svg width="19" height="19" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="m5 8 5 5 5-5"/></svg>
    </button>
    {open && <InstallOptions current={current} platform={platform} zh={zh} packages={packages} version={release.tag} close={() => setOpen(false)}/>}
  </>
  const href = !platform ? '#platforms' : packages[0]?.href ?? releases + '/latest'
  return <a className={className} href={href}
    target={platform && !packages.length ? '_blank' : undefined} rel="noreferrer"
    onClick={() => { if (!platform) document.querySelector('.platform-chip')?.focus({ preventScroll: true }) }}>
    {children}
    {platform && <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d={packages.length ? 'M12 3v11m0 0 4-4m-4 4-4-4M4 17v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-2' : 'M5 19 19 5M6 5h13v13'}/>
    </svg>}
  </a>
}
