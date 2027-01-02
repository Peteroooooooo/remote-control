import React, { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createRoot } from 'react-dom/client'
import './styles.css'
import { CopyButton } from './CopyButton'
import { AgentScenario } from './AgentScenario'
import { ProductShowcase, MobileStory, ZoomButton } from './ProductViews'
import { repo, releases, mirror, ReleaseDownload, useRelease } from './ReleaseDownload'
import { ScenesPair, NetworkStory, DownloadHub, FaqSection } from './InteractiveStories'
import { ClarityStory } from './ClarityStory'
import { useSegment, SegIndicator } from './useSegment'
import '@fontsource-variable/inter/opsz.css'

const platforms = {
  windows: { label: 'Windows', icon: 'windows', system: 'Windows 10 / 11', zh: '绿色版 · 双击即用', en: 'Portable · No setup' },
  macos: { label: 'macOS', icon: 'apple', system: 'macOS 13+', zh: 'Apple Silicon / Intel', en: 'Apple Silicon / Intel' },
  linux: { label: 'Linux', icon: 'linux', system: 'X11 / Wayland', zh: '桌面版 / 无头版', en: 'Desktop / headless' },
  android: { label: 'Android', icon: 'android', system: 'Android 10+', zh: 'APK 安装包', en: 'APK installer' },
  ios: { label: 'iOS', icon: 'apple', system: 'iOS / iPadOS 16+', zh: 'IPA 自签安装', en: 'Self-signed IPA' },
  harmony: { label: 'HarmonyOS', icon: 'harmony', system: 'HarmonyOS NEXT 5.0+', zh: 'HAP 自签安装', en: 'Self-signed HAP' },
}

function detectPlatform() {
  const ua = navigator.userAgent + ' ' + (navigator.userAgentData?.platform || '')
  if (/HarmonyOS|OpenHarmony|\bOHOS\b/i.test(ua)) return 'harmony'
  if (/iPhone|iPad|iPod/i.test(ua) || (/Macintosh/i.test(ua) && /Mac|iPad/i.test(navigator.platform) && navigator.maxTouchPoints > 1)) return 'ios'
  if (/Android/i.test(ua)) return 'android'
  if (/Macintosh|Mac OS X|macOS/i.test(ua)) return 'macos'
  if (/Windows/i.test(ua)) return 'windows'
  if (/Linux/i.test(ua)) return 'linux'
  return ''
}

function preference(key, choices, fallback) {
  try {
    const value = localStorage.getItem('rc-' + key)
    if (choices.includes(value)) return value
  } catch { /* Browsers can restrict storage in private mode. */ }
  return fallback
}

function save(key, value) {
  try { localStorage.setItem('rc-' + key, value) } catch { /* Keep session state. */ }
}

const featureCopy = {
  zh: {
    nav: ['下载', '功能', 'AI Agent', '使用指南', '更新日志', '常见问题'],
    title: '你的电脑，随处可用',
    subtitle: '开源免费 · 无需注册 · 跨平台远程控制',
    eyebrowNew: '新版本已发布，查看更新内容',
    eyebrowIdle: '开源免费，代码全部公开',
    streamKicker: '远程桌面',
    streamTitle: ['每一次操作，', '都清晰流畅'],
    streamBody: '读小字、调画面、切换多显示器，远端系统声音也能一起传来。Windows 和 macOS 还支持虚拟显示器与一键隐私屏。',
    mobileKicker: '手机与平板',
    mobileTitle: ['把桌面装进口袋'],
    developerKicker: '命令行',
    developerTitle: ['从桌面到终端，', '再到 AI'],
    developerBody: '用命令行查看在线电脑、执行脚本、传文件，或直接读写远端窗口控件。安装 Remote Control Skill 后，Claude Code 与 Codex 即可协同操控多台设备。',
    downloadTitle: ['现在，', '连接你的电脑'],
  },
  en: {
    nav: ['Download', 'Features', 'AI Agent', 'Docs', 'Changelog', 'FAQ'],
    title: 'Your computer, anywhere',
    subtitle: 'Free and open source · No account · Cross-platform',
    eyebrowNew: 'New release is out. See what changed',
    eyebrowIdle: 'Free, open source and account-free',
    streamKicker: 'Remote desktop',
    streamTitle: ['Sharp detail,', 'smooth motion'],
    streamBody: 'Read crisp text, switch monitors and hear system audio. Windows and macOS also support virtual displays and a one-tap privacy screen.',
    mobileKicker: 'Phones and tablets',
    mobileTitle: ['Your desktop in your pocket'],
    developerKicker: 'CLI',
    developerTitle: ['From desktop to terminal', 'to AI'],
    developerBody: 'List online hosts, run commands, transfer files or drive remote desktop UI directly from CLI. Install the Remote Control skill for Claude Code and Codex.',
    downloadTitle: ['Connect to', 'your computer'],
  },
}

const cliTabs = {
  zh: [
    {
      id: 'exec',
      label: '命令与文件',
      lines: [
        ['cmd', 'remote-control devices'],
        ['muted', 'Studio · Build · Verify · Lab · Test · Archive'],
        ['cmd', 'remote-control exec Build "git status"'],
        ['muted', 'On branch main, working tree clean'],
        ['cmd', 'remote-control cp Verify:log ./reports'],
        ['ok', '✓ reports/log (SHA-256 verified)'],
      ],
    },
    {
      id: 'gui',
      label: 'AI 操控界面',
      lines: [
        ['cmd', 'remote-control windows Studio --filter Chrome'],
        ['muted', 'hwnd=0x1A04F2  "Release Dashboard"  1440x900'],
        ['cmd', 'remote-control ui tree Studio --hwnd 0x1A04F2'],
        ['muted', 'Button "Deploy" [x=1240, y=82] · Edit "Tag"'],
        ['cmd', 'remote-control shot Studio preview.jpg --vdisplay'],
        ['ok', '✓ preview.jpg saved (virtual display)'],
      ],
    },
    {
      id: 'relay',
      label: '配对与组网',
      lines: [
        ['cmd', 'remote-control code'],
        ['muted', 'rc1_8f9a... (one-time pairing code, expires in 5m)'],
        ['cmd', 'remote-control shell Lab'],
        ['muted', 'Connected via direct QUIC · BBRv3 · encrypted'],
        ['cmd', 'remote-control set boot on'],
        ['ok', '✓ background service enabled'],
      ],
    },
  ],
  en: [
    {
      id: 'exec',
      label: 'Shell & files',
      lines: [
        ['cmd', 'remote-control devices'],
        ['muted', 'Studio · Build · Verify · Lab · Test · Archive'],
        ['cmd', 'remote-control exec Build "git status"'],
        ['muted', 'On branch main, working tree clean'],
        ['cmd', 'remote-control cp Verify:log ./reports'],
        ['ok', '✓ reports/log (SHA-256 verified)'],
      ],
    },
    {
      id: 'gui',
      label: 'GUI automation',
      lines: [
        ['cmd', 'remote-control windows Studio --filter Chrome'],
        ['muted', 'hwnd=0x1A04F2  "Release Dashboard"  1440x900'],
        ['cmd', 'remote-control ui tree Studio --hwnd 0x1A04F2'],
        ['muted', 'Button "Deploy" [x=1240, y=82] · Edit "Tag"'],
        ['cmd', 'remote-control shot Studio preview.jpg --vdisplay'],
        ['ok', '✓ preview.jpg saved (virtual display)'],
      ],
    },
    {
      id: 'relay',
      label: 'Pair & service',
      lines: [
        ['cmd', 'remote-control code'],
        ['muted', 'rc1_8f9a... (one-time pairing code, expires in 5m)'],
        ['cmd', 'remote-control shell Lab'],
        ['muted', 'Connected via direct QUIC · BBRv3 · encrypted'],
        ['cmd', 'remote-control set boot on'],
        ['ok', '✓ background service enabled'],
      ],
    },
  ],
}

function useRepoInfo() {
  const [info, setInfo] = useState(() => {
    try {
      const saved = JSON.parse(sessionStorage.getItem('rc-repo-meta-v1'))
      if (saved && Date.now() - saved.time < 15 * 60 * 1000) return saved.data
    } catch {}
    return null
  })
  useEffect(() => {
    if (info) return
    const controller = new AbortController()
    const timer = setTimeout(() => controller.abort(), 5000)
    fetch('https://api.github.com/repos/Peteroooooooo/remote-control', {
      signal: controller.signal,
      credentials: 'omit',
      referrerPolicy: 'no-referrer',
    })
      .then(r => (r.ok ? r.json() : null))
      .then(data => {
        if (!data || typeof data.stargazers_count !== 'number') return
        const parsed = {
          stars: data.stargazers_count,
          license: data.license?.spdx_id || 'AGPL-3.0',
        }
        setInfo(parsed)
        try {
          sessionStorage.setItem('rc-repo-meta-v1', JSON.stringify({ time: Date.now(), data: parsed }))
        } catch {}
      })
      .catch(() => {})
      .finally(() => clearTimeout(timer))
    return () => {
      clearTimeout(timer)
      controller.abort()
    }
  }, [info])
  return info
}

function Icon({ name, size = 20, stroke = 'currentColor', fill = 'none' }) {
  const common = { width: size, height: size, viewBox: '0 0 24 24', fill, stroke, strokeWidth: 1.6, strokeLinecap: 'round', strokeLinejoin: 'round', 'aria-hidden': true }
  if (name === 'windows') return <svg {...common} stroke="none" fill="currentColor"><path d="M2 2h9.2v9.2H2zm10.8 0H22v9.2h-9.2zM2 12.8h9.2V22H2zm10.8 0H22V22h-9.2z"/></svg>
  if (name === 'apple') return <svg {...common}><path d="M15.6 12.6c0-2 1.65-3 1.73-3.05a3.8 3.8 0 0 0-3-1.63c-1.27-.13-2.48.76-3.13.76-.65 0-1.65-.74-2.71-.72a4.02 4.02 0 0 0-3.38 2.06c-1.45 2.51-.37 6.22 1.02 8.26.68.98 1.48 2.06 2.54 2.02 1.02-.04 1.4-.65 2.63-.65 1.23 0 1.57.65 2.65.63 1.1-.02 1.8-.99 2.47-1.97.78-1.13 1.1-2.22 1.12-2.28-.02-.01-2.14-.82-2.14-3.43Zm-2.06-6.02c.56-.68.94-1.63.84-2.58-.81.03-1.79.54-2.36 1.22-.52.6-.98 1.57-.86 2.5.9.07 1.82-.46 2.38-1.14Z" fill="currentColor" stroke="none" /></svg>
  if (name === 'linux') return <svg {...common} strokeWidth="1.55">
    <path d="M8.5 7.4a3.6 4 0 1 1 7 0c0 4.3 4.4 5 3.4 10.1M8.5 7.4c0 4.4-4.4 5-3.4 10.1M9.2 20.3a9.7 9.7 0 0 0 5.6 0"/>
    <path d="m10.2 9.6 1.8 1 1.8-1M10.7 7.3v.5m2.6-.5v.5M4.3 20.2c-1.5-.4.5-4.4 2.1-4.5 1.4-.1 4.3 5.7 1.3 5.3Zm15.4 0c1.5-.4-.5-4.4-2.1-4.5-1.4-.1-4.3 5.7-1.3 5.3Z"/>
  </svg>
  if (name === 'android') return <svg {...common}>
    <path d="m6.8 10-2.4-4M17.2 10l2.4-4" strokeWidth="1.4"/>
    <path d="M1 17.6a11.06 11.06 0 0 1 22 0H1ZM7.4 13a1.12 1.12 0 1 0 0 .01Zm11.4 0a1.12 1.12 0 1 0 0 .01Z" fill="currentColor" fillRule="evenodd" stroke="none"/>
  </svg>
  if (name === 'harmony') return <svg {...common} stroke="none" fill="currentColor"><path d="M3.67 6.14S1.82 7.91 1.72 9.78v.35c.08 1.51 1.22 2.4 1.22 2.4 1.83 1.79 6.26 4.04 7.3 4.55 0 0 .06.03.1-.01l.02-.04v-.04C7.52 10.8 3.67 6.14 3.67 6.14zM9.65 18.6c-.02-.08-.1-.08-.1-.08l-7.38.26c.8 1.43 2.15 2.53 3.56 2.2.96-.25 3.16-1.78 3.88-2.3.06-.05.04-.09.04-.09zm.08-.78C6.49 15.63.21 12.28.21 12.28c-.15.46-.2.9-.21 1.3v.07c0 1.07.4 1.82.4 1.82.8 1.69 2.34 2.2 2.34 2.2.7.3 1.4.31 1.4.31.12.02 4.4 0 5.54 0 .05 0 .08-.05.08-.05v-.06c0-.03-.03-.05-.03-.05zM9.06 3.19a3.42 3.42 0 00-2.57 3.15v.41c.03.6.16 1.05.16 1.05.66 2.9 3.86 7.65 4.55 8.65.05.05.1.03.1.03a.1.1 0 00.06-.1c1.06-10.6-1.11-13.42-1.11-13.42-.32.02-1.19.23-1.19.23zm8.299 2.27s-.49-1.8-2.44-2.28c0 0-.57-.14-1.17-.22 0 0-2.18 2.81-1.12 13.43.01.07.06.08.06.08.07.03.1-.03.1-.03.72-1.03 3.9-5.76 4.55-8.64 0 0 .36-1.4.02-2.34zm-2.92 13.07s-.07 0-.09.05c0 0-.01.07.03.1.7.51 2.85 2 3.88 2.3 0 0 .16.05.43.06h.14c.69-.02 1.9-.37 3-2.26l-7.4-.25zm7.83-8.41c.14-2.06-1.94-3.97-1.94-3.98 0 0-3.85 4.66-6.67 10.8 0 0-.03.08.02.13l.04.01h.06c1.06-.53 5.46-2.77 7.28-4.54 0 0 1.15-.93 1.21-2.42zm1.52 2.14s-6.28 3.37-9.52 5.55c0 0-.05.04-.03.11 0 0 .03.06.07.06 1.16 0 5.56 0 5.67-.02 0 0 .57-.02 1.27-.29 0 0 1.56-.5 2.37-2.27 0 0 .73-1.45.17-3.14z"/></svg>
  if (name === 'download') return <svg {...common}><path d="M12 3v11m0 0 4-4m-4 4-4-4M4 17v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-2" /></svg>
  if (name === 'github') return <svg {...common}><path d="M12 3.3a8.7 8.7 0 0 0-2.75 16.96c.44.08.6-.2.6-.43v-1.55c-2.45.53-2.97-1.04-2.97-1.04-.4-1.02-.98-1.29-.98-1.29-.8-.55.06-.54.06-.54.88.06 1.34.9 1.34.9.78 1.33 2.05.95 2.55.73.08-.57.3-.95.55-1.17-1.96-.22-4.02-.98-4.02-4.35 0-.96.34-1.74.9-2.35-.1-.22-.4-1.11.08-2.32 0 0 .74-.24 2.4.9a8.25 8.25 0 0 1 4.36 0c1.66-1.13 2.4-.9 2.4-.9.48 1.21.18 2.1.09 2.32.56.61.9 1.39.9 2.35 0 3.38-2.07 4.13-4.04 4.35.32.28.6.83.6 1.68v2.5c0 .24.16.51.61.43A8.7 8.7 0 0 0 12 3.3Z" fill="currentColor" stroke="none" /></svg>
  if (name === 'sun') return <svg {...common}><circle cx="12" cy="12" r="3.4"/><path d="M12 2.5v2m0 15v2M4.7 4.7l1.4 1.4m11.8 11.8 1.4 1.4M2.5 12h2m15 0h2M4.7 19.3l1.4-1.4m11.8-11.8 1.4-1.4"/></svg>
  if (name === 'moon') return <svg {...common}><path d="M20.4 15.2A7.6 7.6 0 0 1 8.8 3.6a7.6 7.6 0 1 0 11.6 11.6Z"/></svg>
  if (name === 'menu') return <svg {...common}><path d="M4 7h16M4 12h16M4 17h16" /></svg>
  if (name === 'close') return <svg {...common}><path d="M5 5l14 14m0-14L5 19"/></svg>
  if (name === 'monitor') return <svg {...common}><rect x="3.5" y="4" width="17" height="12" rx="2"/><path d="M8 20h8m-4-4v4"/></svg>
  if (name === 'mobile') return <svg {...common}><rect x="7" y="2.8" width="10" height="18.4" rx="2.1"/><path d="M10.5 5h3M11 18.3h2"/></svg>
  if (name === 'star') return <svg {...common}><path d="m12 3.6 2.5 5.1 5.6.8-4.1 4 1 5.6L12 16.5l-5 2.6 1-5.6-4.1-4 5.6-.8Z"/></svg>
  if (name === 'arrowRight') return <svg {...common} strokeWidth="1.8"><path d="M5 12h14m-5-5 5 5-5 5"/></svg>
  if (name === 'chat') return <svg {...common}><path d="M20 12.5a7.5 7.5 0 0 1-11.1 6.6L4 20l1-4.4A7.5 7.5 0 1 1 20 12.5Z"/><path d="M9 11h6M9 14h4"/></svg>
  if (name === 'arrowUpRight') return <svg {...common}><path d="M6 18 18 6m-8 0h8v8"/></svg>
  return <svg {...common}><circle cx="12" cy="12" r="8" /></svg>
}

function DownloadButton({ current, platform, zh, release, iconRef }) {
  const assisted = platform === 'ios' || platform === 'harmony'
  const name = zh && platform === 'harmony' ? '鸿蒙' : current?.label
  const action = !platform ? (zh ? '选择下载平台' : 'Choose a platform')
    : zh ? (assisted ? '获取 ' : '下载 ') + name + ' 版' : (assisted ? 'Get ' : 'Download for ') + name
  return <ReleaseDownload platform={platform} current={current} zh={zh} release={release}>
    <span key={platform} className="download-button-icon" ref={iconRef}><Icon name={current?.icon ?? 'download'} size={25}/></span>
    <strong key={action}>{action}</strong>
  </ReleaseDownload>
}

function Lines({ parts, zh }) {
  // Chinese headings break only between phrases; English wraps naturally.
  if (!zh) return parts.join(' ')
  return parts.map((part, i) => <span key={i} className="nobr">{part}</span>)
}

function App() {
  const [platform, setPlatform] = useState(() => preference('platform', Object.keys(platforms), detectPlatform()))
  const [mode, setMode] = useState(() => preference('theme', ['light','dark'], 'system'))
  const [dark, setDark] = useState(() => matchMedia('(prefers-color-scheme: dark)').matches)
  const [language, setLanguage] = useState(() => preference('language', ['zh','en'], navigator.language.toLowerCase().startsWith('zh') ? 'zh' : 'en'))
  const [scrolled, setScrolled] = useState(false)
  const [menuOpen, setMenuOpen] = useState(false)
  const [cliTab, setCliTab] = useState('exec')
  const [activeSection, setActiveSection] = useState('')
  const hero = useRef(null)
  const iconRef = useRef(null)
  const menuButton = useRef(null)
  const platformMounted = useRef(false)
  const zh = language === 'zh'
  const theme = mode === 'system' ? (dark ? 'dark' : 'light') : mode
  const current = platforms[platform]
  const features = featureCopy[language]
  const guide = zh ? repo + '#readme' : repo + '/blob/main/README.en.md'
  const targets = ['#download-center', '#features', '#agent-scenario', guide, releases, '#faq']
  const release = useRelease()
  const repoInfo = useRepoInfo()
  const version = release?.packages[platform]?.length ? release.tag : ''
  const downloadProps = { current, platform, zh, release }
  const currentCli = cliTabs[language].find(t => t.id === cliTab) || cliTabs[language][0]
  const strip = useSegment([platform, language])
  const cliStrip = useSegment([cliTab, language])

  useEffect(() => {
    const target = document.getElementById(location.hash.slice(1))
    if (!target) return
    const frame = requestAnimationFrame(() => target.scrollIntoView({ behavior: 'instant' }))
    return () => cancelAnimationFrame(frame)
  }, [])

  useEffect(() => {
    const media = matchMedia('(prefers-color-scheme: dark)')
    const onChange = () => setDark(media.matches)
    const desktop = matchMedia('(min-width: 916px)')
    const closeMenu = () => setMenuOpen(false)
    const sections = ['faq', 'download-center', 'network', 'agent-scenario', 'features']
      .map(id => document.getElementById(id))
    const nav = document.querySelector('.site-nav')
    let frame = 0
    function updateNav() {
      frame = 0
      const navRect = nav.getBoundingClientRect()
      const marker = Math.max(navRect.bottom + 32, innerHeight * .28)
      const section = sections.find(el => el.getBoundingClientRect().top <= marker)
      setActiveSection(section?.id === 'network' ? 'features' : (section?.id ?? ''))
      setScrolled(window.scrollY > 18)
    }
    function schedule() { if (!frame) frame = requestAnimationFrame(updateNav) }
    updateNav()
    const resize = new ResizeObserver(schedule)
    resize.observe(document.querySelector('main'))
    desktop.addEventListener('change', closeMenu)
    media.addEventListener('change', onChange)
    window.addEventListener('scroll', schedule, { passive: true })
    window.addEventListener('resize', schedule)
    return () => {
      cancelAnimationFrame(frame)
      resize.disconnect()
      desktop.removeEventListener('change', closeMenu)
      media.removeEventListener('change', onChange)
      window.removeEventListener('scroll', schedule)
      window.removeEventListener('resize', schedule)
    }
  }, [])

  useLayoutEffect(() => {
    document.documentElement.dataset.theme = theme
    document.documentElement.lang = zh ? 'zh-CN' : 'en'
    document.title = 'Remote Control — ' + features.title
    document.querySelector('meta[name="theme-color"]').content = theme === 'dark' ? '#07090d' : '#f6f7f9'
    document.querySelector('meta[name="description"]').content = 'Remote Control — ' + features.subtitle
  }, [theme, zh, features])

  useEffect(() => {
    if (!platformMounted.current) {
      platformMounted.current = true
      return
    }
    if (!platform || matchMedia('(prefers-reduced-motion: reduce)').matches) return
    const icon = iconRef.current
    const from = hero.current.querySelector('.platform-chip.active svg')?.getBoundingClientRect()
    if (!icon || !from) return
    const to = icon.getBoundingClientRect()
    const x = from.x + from.width / 2 - to.x - to.width / 2
    const y = from.y + from.height / 2 - to.y - to.height / 2
    const accent = getComputedStyle(document.documentElement).getPropertyValue('--accent').trim()
    const settled = getComputedStyle(icon).color
    const motion = icon.animate([
      { transform: 'translate(' + x + 'px,' + y + 'px) scale(.78)', color: accent, opacity: 0 },
      { opacity: 1, offset: .13 },
      { transform: 'translate(' + x * .6 + 'px,' + y * .28 + 'px) scale(1.08)', color: accent, offset: .48 },
      { transform: 'translateY(-3px) scale(1.04)', color: settled, offset: .8 },
      { transform: 'none', color: settled }
    ], { duration: 520, easing: 'cubic-bezier(.32,.16,.25,1)' })
    return () => motion.cancel()
  }, [platform])

  const selectPlatform = key => {
    setPlatform(key)
    save('platform', key)
  }
  const toggleLanguage = () => {
    const value = zh ? 'en' : 'zh'
    setLanguage(value)
    save('language', value)
  }
  const chooseTheme = value => {
    setMode(value)
    save('theme', value)
  }
  useEffect(() => {
    if (!menuOpen) return
    // Touch browsers may leave the menu button unfocused after a tap.
    function dismiss(event) {
      if (!event.target.closest('.site-nav')) setMenuOpen(false)
    }
    document.addEventListener('pointerdown', dismiss)
    return () => document.removeEventListener('pointerdown', dismiss)
  }, [menuOpen])

  const [lead, ...benefits] = features.subtitle.split(' · ')
  const brand = <a className="brand" href="#top" onClick={() => setMenuOpen(false)}>
    <img width="32" height="32" src="/assets/remote-control-icon.svg" alt=""/>Remote Control
  </a>
  const cliCommands = currentCli.lines.filter(([type]) => type === 'cmd').map(([, line]) => line).join('\n')
  function switchExample(event) {
    const choices = cliTabs[language]
    const index = choices.indexOf(currentCli)
    const next = { Home: 0, End: choices.length - 1, ArrowLeft: (index + choices.length - 1) % choices.length,
      ArrowRight: (index + 1) % choices.length }[event.key]
    if (next === undefined || event.altKey || event.ctrlKey || event.metaKey) return
    event.preventDefault()
    setCliTab(choices[next].id)
    cliStrip.current.querySelectorAll('[role="tab"]')[next].focus()
  }
  const links = features.nav.map((item,i) => {
    const external = targets[i].startsWith('http')
    return <a key={targets[i]} href={targets[i]} aria-current={targets[i] === '#' + activeSection ? 'location' : undefined}
      target={external ? '_blank' : undefined} rel={external ? 'noreferrer' : undefined} onClick={() => setMenuOpen(false)}>{item}{external && <span className="nav-ext" aria-hidden="true">↗</span>}</a>
  })
  const summary = current ? [version, current.system, current[language]].filter(Boolean).join(' · ') : ''

  return <div className="site-shell" id="top">
    <a className="skip-link" href="#platforms">{zh ? '跳到平台选择' : 'Skip to platform selection'}</a>
    <header className={'site-nav' + (scrolled || menuOpen ? ' is-scrolled' : '')}
      onKeyDown={e => { if(menuOpen && e.key === 'Escape') { setMenuOpen(false); menuButton.current.focus() } }}
      onBlur={e => { if (e.relatedTarget && !e.currentTarget.contains(e.relatedTarget)) setMenuOpen(false) }}>
      {brand}
      <nav className="desktop-nav" aria-label={zh ? '主导航' : 'Main navigation'}>{links}</nav>
      <div className="nav-actions">
        <a className="github-link" href={repo} target="_blank" rel="noreferrer"
          title={zh ? '在 GitHub 上点亮 Star' : 'Star on GitHub'}
          aria-label={repoInfo ? `Star Remote Control on GitHub (${repoInfo.stars.toLocaleString()} stars)` : 'Star Remote Control on GitHub'}>
          <span className="gh-star-main">
            <span className="gh-brand">
              <Icon name="github" size={18}/>
              <span className="gh-brand-label">GitHub</span>
            </span>
            <span className="gh-star-group">
              <svg className="gh-star-icon" width="15" height="15" viewBox="0 0 16 16" aria-hidden="true">
                <path className="gh-star-outline" fill="currentColor" d="M8 .25a.75.75 0 0 1 .673.418l1.882 3.815 4.21.612a.75.75 0 0 1 .416 1.279l-3.046 2.97.719 4.192a.751.751 0 0 1-1.088.791L8 12.347l-3.766 1.98a.75.75 0 0 1-1.088-.79l.72-4.194L.818 6.374a.75.75 0 0 1 .416-1.28l4.21-.611L7.327.668A.75.75 0 0 1 8 .25Zm0 2.445L6.615 5.5a.75.75 0 0 1-.564.41l-3.097.45 2.24 2.184a.75.75 0 0 1 .216.664l-.528 3.084 2.769-1.456a.75.75 0 0 1 .698 0l2.77 1.456-.53-3.084a.75.75 0 0 1 .216-.664l2.24-2.183-3.096-.45a.75.75 0 0 1-.564-.41L8 2.694Z"/>
                <path className="gh-star-fill" fill="currentColor" d="M8 .25a.75.75 0 0 1 .673.418l1.882 3.815 4.21.612a.75.75 0 0 1 .416 1.279l-3.046 2.97.719 4.192a.751.751 0 0 1-1.088.791L8 12.347l-3.766 1.98a.75.75 0 0 1-1.088-.79l.72-4.194L.818 6.374a.75.75 0 0 1 .416-1.28l4.21-.611L7.327.668A.75.75 0 0 1 8 .25Z"/>
              </svg>
              <span className="gh-star-label">Star</span>
            </span>
          </span>
          {repoInfo && <em className="star-pill">{repoInfo.stars.toLocaleString()}</em>}
        </a>
        <button className="icon-button" onClick={toggleLanguage}
          aria-label={zh ? 'EN · Switch to English' : '中 · 切换到简体中文'}
          title={zh ? 'English' : '简体中文'}>{zh ? 'EN' : '中'}</button>
        <button className="icon-button" onClick={() => chooseTheme(theme === 'light' ? 'dark' : 'light')} aria-label="Toggle theme"
          title={theme === 'light' ? (zh ? '切换至深色' : 'Switch to dark mode') : (zh ? '切换至浅色' : 'Switch to light mode')}>
          <span key={theme} className="theme-symbol">
          <Icon name={theme === 'light' ? 'moon' : 'sun'} size={18}/></span>
        </button>
        <button className="mobile-menu-button" ref={menuButton} aria-expanded={menuOpen} aria-controls={menuOpen ? 'mobile-nav' : undefined} onClick={() => setMenuOpen(!menuOpen)} aria-label={zh ? (menuOpen ? '关闭菜单' : '打开菜单') : (menuOpen ? 'Close menu' : 'Open menu')}>
          <Icon name={menuOpen ? 'close' : 'menu'} size={21}/>
        </button>
      </div>
      {menuOpen && <nav className="mobile-nav" id="mobile-nav" aria-label={zh ? '主导航' : 'Main navigation'}>{links}<a href={repo} target="_blank" rel="noreferrer">GitHub</a></nav>}
    </header>

    <main>
      <section className="hero" aria-labelledby="hero-title" ref={hero}>
        <div className="hero-glow" aria-hidden="true"><i/><i/><i/></div>
        <div className="hero-copy">
          <a className="hero-eyebrow" href={release ? releases + '/tag/' + release.tag : repo} target="_blank" rel="noreferrer">
            <b>{release?.tag ?? 'AGPL-3.0'}</b>
            <span>{release ? features.eyebrowNew : features.eyebrowIdle}</span>
            <Icon name="arrowRight" size={14}/>
          </a>
          <h1 id="hero-title"><Lines parts={features.title.split(/(?<=，)/)} zh={zh}/></h1>
          <p className="hero-description"><span>{lead}</span><span className="separator"> · </span>{benefits.join(' · ')}</p>
          <div className="hero-cta-row" id="platforms" tabIndex={-1}>
            <DownloadButton {...downloadProps} iconRef={iconRef}/>
            <p className="version-note" aria-live="polite">
              {summary || (zh ? '请在下方选择设备的操作系统' : 'Select your operating system below')}
            </p>
          </div>
          <div className="platform-strip" role="group" aria-label={zh ? '选择平台' : 'Choose platform'} ref={strip}>
            <SegIndicator/>
            {Object.entries(platforms).map(([key, value]) =>
              <button key={key} className={'platform-chip' + (platform === key ? ' active' : '')}
                onClick={() => selectPlatform(key)} aria-pressed={platform === key}>
                <Icon name={value.icon} size={18}/><span>{zh && key === 'harmony' ? '鸿蒙' : value.label}</span>
              </button>)}
          </div>
        </div>
        <ProductShowcase platform={platform || 'windows'} theme={theme} language={language}/>
      </section>

      <ClarityStory zh={zh} kicker={features.streamKicker} title={<Lines parts={features.streamTitle} zh={zh}/>} body={features.streamBody}/>

      <MobileStory zh={zh} kicker={features.mobileKicker} title={<Lines parts={features.mobileTitle} zh={zh}/>}/>

      <ScenesPair zh={zh} ZoomButton={ZoomButton}/>

      <div className="agent-chapter">
        <AgentScenario language={language} theme={theme}/>
        <section className="developer-story" aria-labelledby="developer-title">
          <div className="story-copy reveal">
            <span className="section-kicker">{features.developerKicker}</span>
            <h2 id="developer-title"><Lines parts={features.developerTitle} zh={zh}/></h2>
            <p>{features.developerBody}</p>
            <a className="text-link" href={zh ? repo + '#4-ai-agent-与-cli' : guide + '#4-ai-agent--cli'} target="_blank" rel="noreferrer">
              {zh ? '查看命令行与 Skill 指南' : 'Read the CLI & skill guide'} <Icon name="arrowUpRight" size={16}/>
            </a>
          </div>
          <div className="developer-window reveal">
            <div className="developer-window-top">
              <span className="window-lights" aria-hidden="true"><i/><i/><i/></span>
              <span className="cli-caption">remote-control</span>
              <CopyButton className="cli-copy-btn" text={cliCommands} zh={zh}
                label={zh ? '复制命令' : 'Copy'} copiedLabel={zh ? '已复制' : 'Copied'}
                aria-label={zh ? '复制当前命令行示例' : 'Copy CLI commands'}/>
            </div>
            <div className="cli-controls">
                <div className="cli-tabs" role="tablist" aria-label={zh ? '命令示例分类' : 'CLI examples'} ref={cliStrip} onKeyDown={switchExample}>
                  <SegIndicator/>
                  {cliTabs[language].map(tab => (
                    <button key={tab.id} type="button" role="tab" aria-selected={cliTab === tab.id}
                      id={'cli-' + tab.id} aria-controls="cli-example" tabIndex={cliTab === tab.id ? 0 : -1}
                      onClick={() => setCliTab(tab.id)}>
                      {tab.label}
                    </button>
                  ))}
                </div>
            </div>
            <div id="cli-example" className="terminal-lines" role="tabpanel" tabIndex={0}
              aria-labelledby={'cli-' + cliTab} key={cliTab + language}>
              {currentCli.lines.map(([type, line], idx) => (
                <p key={idx} className={type === 'muted' ? 'muted-line' : type === 'ok' ? 'success-line' : ''}>
                  {type === 'cmd' ? <><b aria-hidden="true">❯</b> <span>{line}</span></> : line}
                </p>
              ))}
            </div>
          </div>
        </section>
      </div>

      <NetworkStory zh={zh} theme={theme}/>

      <DownloadHub zh={zh} platform={platform} onSelectPlatform={selectPlatform} platforms={platforms} release={release} Icon={Icon}/>

      <FaqSection zh={zh}/>

      <section className="final-cta" id="download" aria-labelledby="download-title">
        <h2 id="download-title" className="reveal"><Lines parts={features.downloadTitle} zh={zh}/></h2>
        <p className="download-band-sub reveal">
          {summary || (zh ? '支持 Windows、macOS、Linux、Android、iOS 与 HarmonyOS NEXT' : 'Available for Windows, macOS, Linux, Android, iOS and HarmonyOS NEXT')}
        </p>
        <div className="reveal"><DownloadButton {...downloadProps}/></div>
        <a className="text-link" href="#download-center">{zh ? '查看全部 6 个平台版本' : 'View all 6 platforms'} <Icon name="arrowRight" size={16}/></a>
        <nav className="oss-links reveal" id="open-source" aria-label={zh ? '开源项目' : 'Open source'}>
          <a href={repo} target="_blank" rel="noreferrer">
            <Icon name="github" size={17}/>{zh ? 'GitHub 源码' : 'Source on GitHub'}
            {repoInfo && <small><Icon name="star" size={12}/>{repoInfo.stars.toLocaleString()}</small>}
          </a>
          <a href={releases} target="_blank" rel="noreferrer">
            <Icon name="download" size={17}/>{zh ? '更新日志' : 'Changelog'}
            {release?.tag && <small>{release.tag}</small>}
          </a>
          <a href={repo + '/issues'} target="_blank" rel="noreferrer">
            <Icon name="chat" size={17}/>{zh ? '反馈问题' : 'Report an issue'}
          </a>
          <a href={repo + '/blob/main/LICENSE'} target="_blank" rel="noreferrer">
            {repoInfo?.license || 'AGPL-3.0'}<small>{zh ? '开源许可' : 'License'}</small>
          </a>
        </nav>
      </section>
    </main>

    <footer className="site-footer">
      <div className="footer-grid">
        <div className="footer-brand-col">
          {brand}
          <p>{zh ? '开源、免费、免账号的跨平台远程桌面、终端与 AI Agent 控制工具。' : 'Free, open-source, account-free remote desktop, terminal and AI agent control tool.'}</p>
        </div>
        <div className="footer-col">
          <h3>{zh ? '产品' : 'Product'}</h3>
          <a href="#download-center">{zh ? '下载中心' : 'Downloads'}</a>
          <a href="#agent-scenario">AI Agent Skill</a>
          <a href="#features">{zh ? '核心功能' : 'Features'}</a>
          <a href="#faq">{zh ? '常见问题' : 'FAQ'}</a>
        </div>
        <div className="footer-col">
          <h3>{zh ? '资源' : 'Resources'}</h3>
          <a href={guide} target="_blank" rel="noreferrer">{zh ? '使用指南' : 'Documentation'}</a>
          <a href={releases} target="_blank" rel="noreferrer">{zh ? '更新日志' : 'Changelog'}</a>
          <a href={mirror} target="_blank" rel="noreferrer">{zh ? 'CNB 国内镜像' : 'CNB Mirror'}</a>
        </div>
        <div className="footer-col">
          <h3>{zh ? '开源社区' : 'Community'}</h3>
          <a href={repo} target="_blank" rel="noreferrer">GitHub</a>
          <a href={repo + '/issues'} target="_blank" rel="noreferrer">{zh ? '反馈问题' : 'Issues'}</a>
          <a href={repo + '/blob/main/LICENSE'} target="_blank" rel="noreferrer">{zh ? 'AGPL-3.0 许可证' : 'AGPL-3.0 License'}</a>
        </div>
      </div>
      <div className="footer-bottom">
        <small>{zh ? '开源软件 · 端到端加密 · 无需注册账号' : 'Open source · End-to-end encrypted · No account required'}</small>
        <div className="footer-preferences">
          <button className="icon-button" onClick={toggleLanguage}>{zh ? 'English' : '简体中文'}</button>
          <select id="appearance" name="appearance" aria-label={zh ? '外观' : 'Appearance'} value={mode} onChange={e => chooseTheme(e.target.value)}>
            <option value="system">{zh ? '跟随系统' : 'System'}</option>
            <option value="light">{zh ? '浅色' : 'Light'}</option>
            <option value="dark">{zh ? '深色' : 'Dark'}</option>
          </select>
        </div>
      </div>
    </footer>
  </div>
}

createRoot(document.getElementById('root')).render(<App />)
