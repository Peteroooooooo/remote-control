import React, { useEffect, useRef, useState } from 'react'
import { useSegment, SegIndicator } from './useSegment'
import { DeviceFrame } from './DeviceFrame'
import './agent-scenario.css'
import { SkillGuide } from './SkillGuide'
import { MiraMotionField } from './MiraMotionField'
import { StudioActivity } from './stations/StudioActivity'
import { BuildActivity } from './stations/BuildActivity'
import { VerifyActivity } from './stations/VerifyActivity'
import { LabTelemetryAnim } from './stations/LabActivity'
import { TestGuiScreen } from './stations/TestActivity'
import { ArchiveScreen } from './stations/ArchiveActivity'

// Positions are percentages of the same stage used for the SVG paths.
// Only desktops can be controlled. Mobile frames are reserved for the controller views.
const stations = [
  {
    host: 'Studio', model: 'macbook-air', os: 'mac', wallpaper: '/assets/wallpapers/studio.webp',
    job: 'screen', color: '#80c3ff', wide: [17, 17, 19], tall: [17, 16, 27],
    cmd: 'remote-control shot Studio --out ./studio.png',
    status: {
      zh: ['在线 · macOS 截屏就绪', '正在截取 Studio 画面', '已回传 studio.png'],
      en: ['Online · macOS ready', 'Capturing Studio screen', 'Returned studio.png'],
    },
  },
  {
    host: 'Build', model: 'rog-zephyrus-g16', os: 'win', wallpaper: '/assets/wallpapers/build.webp',
    job: 'shell', color: '#81e2cb', wide: [12, 49, 17.5], tall: [50, 14, 24],
    cmd: 'remote-control exec Build "cargo test --release"',
    status: {
      zh: ['在线 · ROG 编译机就绪', '正在执行 release 测试', '构建与测试已通过'],
      en: ['Online · ROG builder ready', 'Running release tests', 'Build & tests passed'],
    },
  },
  {
    host: 'Verify', model: 'thinkpad-x1', os: 'win', wallpaper: '/assets/wallpapers/verify.webp',
    job: 'logs', color: '#fbc081', wide: [18, 81, 16], tall: [83, 16, 23],
    cmd: 'remote-control cp Verify:build-report.log ./logs/',
    status: {
      zh: ['在线 · ThinkPad 日志节点就绪', '正在扫描并拉取构建日志', '已校验并回传 build-report.log'],
      en: ['Online · ThinkPad verify node ready', 'Scanning & pulling build log', 'Verified & pulled build-report.log'],
    },
  },
  {
    host: 'Lab', model: 'alienware-16', os: 'win', wallpaper: '/assets/wallpapers/lab.webp',
    job: 'bench', color: '#b6a3ff', wide: [82, 17, 15.5], tall: [17, 81, 22],
    cmd: 'remote-control exec Lab "rc-bench --codec hevc"',
    status: {
      zh: ['在线 · Alienware GPU 编码节点就绪', '正在运行 HEVC 120fps 帧时间压测', '120fps 帧时间稳定锁帧 · 通过'],
      en: ['Online · Alienware GPU lab host ready', 'Running HEVC 120fps frame-time bench', '120fps frame pacing locked · OK'],
    },
  },
  {
    host: 'Test', model: 'windows-desktop', os: 'win', wallpaper: '/assets/wallpapers/test.webp',
    job: 'gui', color: '#f4aabc', wide: [88, 49, 14.5], tall: [50, 83, 22],
    cmd: 'remote-control click Test --flow smoke',
    status: {
      zh: ['在线 · Surface 界面测试机就绪', '正在执行远程键鼠冒烟流', '3 项界面控件验证通过'],
      en: ['Online · Surface test host ready', 'Running remote GUI smoke flow', 'All 3 UI controls verified'],
    },
  },
  {
    host: 'Archive', model: 'windows-laptop', os: 'win', wallpaper: '/assets/wallpapers/archive.webp',
    job: 'archive', color: '#83ddea', wide: [82, 81, 16], tall: [83, 81, 23],
    cmd: 'remote-control cp Archive:sha256sums.txt ./dist/',
    status: {
      zh: ['在线 · 归档主机就绪', '正在打包产物并校验 SHA-256', 'SHA-256 归档包已验签封存'],
      en: ['Online · Archive vault ready', 'Bundling & sealing SHA-256', 'Verified SHA-256 archive sealed'],
    },
  },
]

const copy = {
  zh: {
    title: '一个 Agent，调度整套工作台',
    lead: '装好 Remote Control Skill 后，Claude Code 或 Codex 能同时查看、操作多台已授权的电脑，再把结果汇总回来。',
    prompt: '帮我在 6 台电脑上做发布检查，截图、跑测试并回收日志。',
    shortPrompt: '在 6 台电脑上做发布检查',
    steps: ['查看', '分发', '汇总'],
    states: ['6 台电脑已就绪', '正在并行检查', '已收齐 6 份结果'],
    note: 'Skill 安装演示', pause: '暂停', play: '播放',
    jobs: { screen: '截屏', shell: '编译', logs: '日志', bench: '压测', gui: '键鼠', archive: '归档' },
    cc: {
      breadcrumb: '6 台主机发布检查',
      nav: { newChat: '新建任务', projects: '项目', badge: 'New', artifacts: '产物', customize: '自定义', more: '更多' },
      sections: { pinned: '已置顶', recents: '最近' },
      pinnedItem: '同步多平台发布脚本',
      recents: ['6 台主机发布检查', '回归验证 Windows 编码器', '整理 SHA-256 归档清单'],
      lead: [
        { before: '已通过 ', code: 'remote-control devices', after: ' 发现 6 台已授权桌面端，准备并行分发。' },
        { before: '正在调用 ', code: 'shot / exec / cp', after: ' 在 6 台主机上同步截取界面、跑测并回收产物。' },
        { before: '全部完成：', code: '6 / 6 hosts passed', after: '，截图与校验日志已归档到本地目录。' },
      ],
      trace: [
        '已发现 6 台主机 · Studio, Build, Verify, Lab, Test, Archive',
        '并行执行中 · 截屏 Studio · 编译 Build · 拉取 Verify',
        '已回收 6 份产物 · studio.png, build-report.log, sha256sums.txt',
      ],
      placeholder: '描述任务或提出问题',
    },
  },
  en: {
    title: 'One agent, six computers',
    lead: 'With the Remote Control skill installed, Claude Code or Codex can see and operate several trusted computers at once, then bring the results back.',
    prompt: 'Run a release check across all 6 computers — capture UI, run tests, and pull logs.',
    shortPrompt: 'Run release check on 6 computers',
    steps: ['Observe', 'Dispatch', 'Gather'],
    states: ['6 computers ready', 'Running checks', '6 reports collected'],
    note: 'Skill setup demo', pause: 'Pause', play: 'Play',
    jobs: { screen: 'Screen', shell: 'Build', logs: 'Logs', bench: 'Bench', gui: 'GUI', archive: 'Archive' },
    cc: {
      breadcrumb: 'Release check across 6 hosts',
      nav: { newChat: 'New', projects: 'Projects', badge: 'New', artifacts: 'Artifacts', customize: 'Customize', more: 'More' },
      sections: { pinned: 'Pinned', recents: 'Recents' },
      pinnedItem: 'Sync multi-OS release scripts',
      recents: ['Release check across 6 hosts', 'Verify Windows encoder pipeline', 'Audit SHA-256 release sums'],
      lead: [
        { before: 'Discovered 6 trusted desktops via ', code: 'remote-control devices', after: ', ready to dispatch.' },
        { before: 'Dispatching ', code: 'shot / exec / cp', after: ' across all 6 hosts in parallel.' },
        { before: 'All checks passed: ', code: '6 / 6 hosts green', after: ', captures and logs saved locally.' },
      ],
      trace: [
        'Listed 6 trusted hosts · Studio, Build, Verify, Lab, Test, Archive',
        'Ran agent · shot Studio · exec Build · cp Verify (+3 more)',
        'Collected 6 artifacts · studio.png, build-report.log, sha256sums.txt',
      ],
      placeholder: 'Describe a task or ask a question',
    },
  },
}

const lag = i => (i % 3 * 160 + (i > 2 ? 80 : 0)) + 'ms'
const miraDelay = i => ([80, 400, 720, 240, 560, 880][i] ?? 80) + 'ms'


// Individual station screen layers with bespoke per-host task animations.
function Activity({ host, step, wallpaper, os }) {
  return <div className={'agent-activity agent-os-' + os} data-host={host}>
    <img className="station-wallpaper" loading="lazy" src={wallpaper} alt=""/>
    <span className="station-topbar" aria-hidden="true">
      <i/><i/>
    </span>
    {host === 'Studio' && <StudioActivity />}
    {host === 'Build' && <BuildActivity />}
    {host === 'Verify' && <VerifyActivity />}
    {host === 'Lab' && <LabTelemetryAnim step={step} />}
    {host === 'Test' && <TestGuiScreen />}
    {host === 'Archive' && <ArchiveScreen />}
    <span className="station-dock" aria-hidden="true"><i/><i/><i/><i/></span>
    {step === 2 && <b className="agent-complete"><svg viewBox="0 0 16 16"><path d="m3 8 3 3 7-7" fill="none" stroke="currentColor" strokeWidth="2.2"/></svg></b>}
  </div>
}

function TaskStatus({ step }) {
  return <svg className="task-mark" data-phase={step} viewBox="0 0 24 24" fill="none"
    stroke="currentColor" strokeWidth="2.4" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <circle cx="12" cy="12" r="9" opacity=".23"/>
    <circle className="task-ring" cx="12" cy="12" r="9" pathLength="100"/>
    <path className="task-check" d="M7.7 12.2l2.9 3 5.9-6.3" pathLength="1"/>
  </svg>
}

export function AgentTerminal({ language, step = 0, layout = 'wide' }) {
  const text = copy[language]
  const cc = text.cc
  const lead = cc.lead[step]
  return <div className="agent-desktop" data-layout={layout}>
    <div className="cc-menubar" aria-hidden="true">
      <span className="cc-menubar-left"><b>Claude Code</b><span>File</span><span>Edit</span><span>View</span></span>
      <span className="cc-menubar-right"><i/><span>14:32</span></span>
    </div>
    <div className="cc-window">
      <aside className="cc-sidebar" aria-hidden="true">
        <div className="cc-side-top">
          <span className="cc-dots"><i/><i/><i/></span>
          <span className="cc-side-nav-icons">
            <svg viewBox="0 0 14 14"><rect x="1.5" y="2.2" width="11" height="9.6" rx="2" fill="none" stroke="currentColor" strokeWidth="1.2"/><path d="M5.2 2.2V11.8" stroke="currentColor" strokeWidth="1.2"/></svg>
            <svg viewBox="0 0 14 14"><path d="M8.8 3.6 5.2 7l3.6 3.4" fill="none" stroke="currentColor" strokeWidth="1.25" strokeLinecap="round" strokeLinejoin="round"/></svg>
            <svg viewBox="0 0 14 14"><path d="M5.2 3.6 8.8 7l-3.6 3.4" fill="none" stroke="currentColor" strokeWidth="1.25" strokeLinecap="round" strokeLinejoin="round"/></svg>
          </span>
          <span className="cc-mode-toggle">
            <span className="cc-mode-btn">
              <svg viewBox="0 0 14 14"><path d="M3 4.2h8M3 7h5.5M2.5 2.5h9a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1H6l-2.5 2v-2h-1a1 1 0 0 1-1-1v-6a1 1 0 0 1 1-1Z" fill="none" stroke="currentColor" strokeWidth="1.15" strokeLinecap="round" strokeLinejoin="round"/></svg>
            </span>
            <span className="cc-mode-btn is-active">&lt;/&gt;</span>
          </span>
        </div>
        <div className="cc-side-list">
          <div className="cc-side-item"><span className="cc-plus">+</span><span className="cc-ellipsis">{cc.nav.newChat}</span></div>
          <div className="cc-side-item">
            <svg className="cc-side-ico" viewBox="0 0 14 14"><path d="M2.2 4.6h9.6v6.4a1 1 0 0 1-1 1H3.2a1 1 0 0 1-1-1V4.6Zm1.4-2.2h6.8l1.2 2.2H2.4l1.2-2.2Z" fill="none" stroke="currentColor" strokeWidth="1.15" strokeLinejoin="round"/></svg>
            <span className="cc-ellipsis">{cc.nav.projects}</span><em className="cc-badge">{cc.nav.badge}</em>
          </div>
          <div className="cc-side-item">
            <svg className="cc-side-ico" viewBox="0 0 14 14"><circle cx="4.8" cy="8.8" r="2.6" fill="none" stroke="currentColor" strokeWidth="1.15"/><path d="M6.8 6.4 9.2 2.5l2.5 4.2H7.6" fill="none" stroke="currentColor" strokeWidth="1.15" strokeLinejoin="round"/></svg>
            <span className="cc-ellipsis">{cc.nav.artifacts}</span>
          </div>
          <div className="cc-side-item">
            <svg className="cc-side-ico" viewBox="0 0 14 14"><path d="M2.5 4.2h9M2.5 9.8h9" stroke="currentColor" strokeWidth="1.15" strokeLinecap="round"/><circle cx="5.2" cy="4.2" r="1.4" fill="#f8f7f4" stroke="currentColor" strokeWidth="1.15"/><circle cx="9.2" cy="9.8" r="1.4" fill="#f8f7f4" stroke="currentColor" strokeWidth="1.15"/></svg>
            <span className="cc-ellipsis">{cc.nav.customize}</span>
          </div>
          <div className="cc-side-item cc-side-more">
            <svg className="cc-side-ico" viewBox="0 0 14 14"><path d="m4.2 5.6 2.8 2.8 2.8-2.8" fill="none" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" strokeLinejoin="round"/></svg>
            <span className="cc-ellipsis">{cc.nav.more}</span>
          </div>
        </div>
        <div className="cc-side-group">
          <div className="cc-side-label">{cc.sections.pinned}</div>
          <div className="cc-side-row">
            <svg className="cc-branch-ico" viewBox="0 0 14 14"><circle cx="4.2" cy="3.5" r="1.3" fill="none" stroke="currentColor" strokeWidth="1.2"/><circle cx="4.2" cy="10.5" r="1.3" fill="none" stroke="currentColor" strokeWidth="1.2"/><circle cx="9.8" cy="5.2" r="1.3" fill="none" stroke="currentColor" strokeWidth="1.2"/><path d="M4.2 4.8v4.4M9.8 6.5c0 2-1.8 2.7-5.6 2.7" fill="none" stroke="currentColor" strokeWidth="1.2"/></svg>
            <span className="cc-ellipsis">{cc.pinnedItem}</span>
          </div>
        </div>
        <div className="cc-side-group">
          <div className="cc-side-label">{cc.sections.recents}</div>
          <div className="cc-side-row is-active"><i className="cc-dot-active"/><span className="cc-ellipsis">{cc.recents[0]}</span></div>
          <div className="cc-side-row"><i className="cc-dot-muted"/><span className="cc-ellipsis">{cc.recents[1]}</span></div>
          <div className="cc-side-row"><i className="cc-dot-ring"/><span className="cc-ellipsis">{cc.recents[2]}</span></div>
        </div>
        <div className="cc-side-foot">
          <span className="cc-avatar">R</span>
          <span className="cc-user">Remote Control</span>
          <span className="cc-user-caret">⌄</span>
          <svg className="cc-gear" viewBox="0 0 14 14"><circle cx="7" cy="7" r="2.2" fill="none" stroke="currentColor" strokeWidth="1.2"/><path d="M7 1.6v1.4M7 11v1.4M1.6 7H3M11 7h1.4M3.2 3.2l1 1M9.8 9.8l1 1M10.8 3.2l-1 1M4.2 9.8l-1 1" stroke="currentColor" strokeWidth="1.15" strokeLinecap="round"/></svg>
        </div>
      </aside>
      <div className="cc-main">
        <div className="cc-header">
          <strong>remote-control</strong>
          <span className="cc-slash">/</span>
          <span className="cc-title">{cc.breadcrumb}</span>
          <span className="cc-caret">⌄</span>
        </div>
        <div className="cc-thread">
          <div className="cc-user-bubble">
            <span className="agent-prompt">{layout === 'tall' ? text.shortPrompt : text.prompt}</span>
          </div>
          <div className="cc-assistant-text" key={'lead-' + step}>
            {lead.before}<code>{lead.code}</code>{lead.after}
          </div>
          <div className="cc-trace">
            <span className="cc-ellipsis">{cc.trace[step]}</span><em>›</em>
          </div>
          <div className="agent-hosts cc-host-strip">
            {stations.map(({host, color}, i) => (
              <span key={host} className="cc-host-chip" style={{'--station': color, '--lag': lag(i)}}>
                <i/><b>{host}</b>
              </span>
            ))}
          </div>
          <div className="agent-status cc-status">
            <TaskStatus step={step}/>
            <span>{text.states[step]}</span>
          </div>
        </div>
        <div className="cc-composer">
          <div className="cc-composer-top">
            <span className="cc-placeholder">{cc.placeholder}</span>
            <span className="cc-return">↵</span>
          </div>
          <div className="cc-composer-bar">
            <span className="cc-bar-left">
              <span>+</span>
              <span className="cc-mic-btn">
                <svg viewBox="0 0 12 12"><rect x="4.3" y="1.5" width="3.4" height="5.8" rx="1.7" fill="none" stroke="currentColor" strokeWidth="1.1"/><path d="M2.6 5.8a3.4 3.4 0 0 0 6.8 0M6 9.3V11" fill="none" stroke="currentColor" strokeWidth="1.1" strokeLinecap="round"/></svg>
                <em>⌄</em>
              </span>
              <b>Auto</b>
            </span>
            <span className="cc-bar-right">
              <b>Opus</b>
              <span>Extra high</span>
              <i className="cc-ring"/>
            </span>
          </div>
        </div>
      </div>
    </div>
  </div>
}

export function AgentScenario({ language, theme }) {
  const text = copy[language]
  const area = useRef(null)
  const [guide, setGuide] = useState(false)
  const [layout, setLayout] = useState(() => window.innerWidth < 728 ? 'tall' : 'wide')
  const [step, setStep] = useState(0)
  const [visible, setVisible] = useState(false)
  const [entered, setEntered] = useState(false)
  const [selected, setSelected] = useState(false)
  const [cycleKey, setCycleKey] = useState(0)
  const [hovered, setHovered] = useState(-1)
  const [pinned, setPinned] = useState(-1)
  const [playing, setPlaying] = useState(() => !matchMedia('(prefers-reduced-motion: reduce)').matches)
  const hoverTimer = useRef(0)
  const warmUntil = useRef(0)
  const tabs = useSegment([step, language, layout])
  const activeNode = pinned >= 0 ? pinned : hovered
  const [foreground, setForeground] = useState(() => !document.hidden)
  useEffect(() => {
    const change = () => setForeground(!document.hidden)
    document.addEventListener('visibilitychange', change)
    return () => {
      document.removeEventListener('visibilitychange', change)
      clearTimeout(hoverTimer.current)
    }
  }, [])
  const inspect = (index, immediate = false) => {
    clearTimeout(hoverTimer.current)
    if (immediate || performance.now() < warmUntil.current) setHovered(index)
    else hoverTimer.current = setTimeout(() => setHovered(index), 165)
  }
  const leave = () => {
    clearTimeout(hoverTimer.current)
    if (hovered >= 0) warmUntil.current = performance.now() + 400
    setHovered(-1)
  }
  const isRunning = playing && visible && foreground && !guide
  const togglePin = index => {
    leave()
    const next = pinned === index ? -1 : index
    setPinned(next)
    if (next >= 0) {
      setSelected(true)
      setPlaying(false)
    }
  }
  useEffect(() => {
    if (visible) setEntered(true)
  }, [visible])
  useEffect(() => {
    const motion = matchMedia('(prefers-reduced-motion: reduce)')
    const update = () => setPlaying(!motion.matches)
    const observer = new IntersectionObserver(([entry]) => {
      setVisible(entry.isIntersecting && entry.intersectionRatio >= .12)
    }, { threshold: [0, .12] })
    const resize = new ResizeObserver(([entry]) => setLayout(entry.contentRect.width < 690 ? 'tall' : 'wide'))
    motion.addEventListener('change', update)
    observer.observe(area.current)
    resize.observe(area.current)
    return () => {
      observer.disconnect()
      resize.disconnect()
      motion.removeEventListener('change', update)
    }
  }, [])
  useEffect(() => {
    if (!isRunning) return
    const timer = setTimeout(() => setStep((step + 1) % 3), [2700, 3800, 3100][step])
    return () => clearTimeout(timer)
  }, [isRunning, step, cycleKey])

  return <section className="agent-scenario" id="agent-scenario" aria-labelledby="agent-scenario-title">
    <div className="agent-scenario-head section-head is-center reveal">
      <span className="section-kicker">Remote Control Skill</span>
      <h2 id="agent-scenario-title">{language === 'zh'
        ? text.title.split(/(?<=，)/).map(part => <span key={part} className="nobr">{part}</span>)
        : text.title}</h2>
      <p>{text.lead}</p>
    </div>
    <div className="agent-scenario-board" data-step={step} data-layout={layout} data-cycle={cycleKey} ref={area}
      data-entered={entered} data-running={isRunning} data-manual={selected}>
      <div className="agent-stage" key={cycleKey} role="group" aria-label={`Claude Code · ${text.prompt} · ${text.states[step]}`}>
        <MiraMotionField theme={theme} stations={stations} layout={layout} step={step} cycleKey={cycleKey} hovered={activeNode}
          active={isRunning}/>
        <div className="agent-decoration agent-decoration-cursor" aria-hidden="true"><img src="/assets/pixel-cursor.svg" alt=""/></div>
        <div className="agent-decoration agent-decoration-packet" aria-hidden="true"><i/><i/><i/></div>
        <div className="agent-decoration agent-decoration-window" aria-hidden="true"><b>RC</b><span>agent relay</span></div>
        <DeviceFrame model="studio-display" className="agent-master">
          <AgentTerminal language={language} step={step} layout={layout}/>
        </DeviceFrame>
        {stations.map((station, index) => {
          const [x, y, w] = station[layout]
          const label = `${station.host} · ${text.jobs[station.job]}`
          const isPinned = pinned === index
          const tipPos = y < 30 ? 'below' : 'above'
          const tipAlign = x < 25 ? 'left' : x > 75 ? 'right' : 'center'
          return <div key={station.host} className="agent-station" role="button" tabIndex="0"
            data-host={station.host} aria-label={label} aria-pressed={isPinned} aria-describedby={activeNode === index ? `task-${index}` : undefined}
            data-pinned={isPinned} data-tip-pos={tipPos} data-tip-align={tipAlign}
            onPointerEnter={e => { if (e.pointerType === 'mouse') inspect(index) }}
            onPointerLeave={leave}
            onFocus={() => { if (pinned !== index) setPinned(-1); inspect(index, true) }} onBlur={leave}
            onClick={() => togglePin(index)}
            onKeyDown={event => {
              if (event.key === 'Escape') { leave(); setPinned(-1) }
              if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); togglePin(index) }
            }}
            style={{
            left: x+'%', top: y+'%', width: w+'%', '--station': station.color, '--lag': lag(index), '--mira-delay': miraDelay(index)
          }}>
            <DeviceFrame model={station.model}>
              <Activity host={station.host} step={step} wallpaper={station.wallpaper} os={station.os}/>
            </DeviceFrame>
            <span className="agent-caption"><i/>{station.host}<em>{text.jobs[station.job]}</em></span>
            {activeNode === index && <span id={`task-${index}`} className="agent-node-tooltip" role="tooltip">
              <strong>{station.status[language][step]}</strong>
              <code>{station.cmd}</code>
            </span>}
          </div>
        })}
      </div>
      <div className="agent-controls">
        <div className="agent-step-tabs" ref={tabs} role="group" aria-label={language === 'zh' ? '协作演示' : 'Agent demo'}>
          <SegIndicator/>
          <button type="button" className="agent-play" aria-label={playing ? text.pause : text.play}
            onClick={() => { setPinned(-1); setSelected(false); setPlaying(!playing) }}>
            <svg viewBox="0 0 16 16" width="14" height="14" fill="currentColor" aria-hidden="true">
              <path d={playing ? 'M3 2H6V14H3ZM10 2H13V14H10Z' : 'M3 2L14 8L3 14Z'}/>
            </svg>
          </button>
          {text.steps.map((label,i) => <button key={i} type="button" aria-pressed={i===step}
            onClick={() => { leave(); setPinned(-1); setStep(i); setPlaying(false); setSelected(true) }}>{label}</button>)}
          <button type="button" className="agent-replay" onClick={() => {
            setHovered(-1)
            setPinned(-1)
            setSelected(false)
            setEntered(true)
            setStep(0)
            setPlaying(!matchMedia('(prefers-reduced-motion: reduce)').matches)
            setCycleKey(value => value + 1)
          }} aria-label={language === 'zh' ? '重新播放演示' : 'Replay demo'}>
            <svg viewBox="0 0 20 20" width="15" height="15" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" aria-hidden="true"><path d="M16.5 8A6.5 6.5 0 1 0 17 12"/><path d="M16.5 3.5V8H12"/></svg>
          </button>
        </div>
        <span className="agent-readout" aria-live={playing ? 'off' : 'polite'}>
          <TaskStatus step={step}/>{text.states[step]}
        </span>
        <button type="button" className="skill-guide-trigger" aria-haspopup="dialog" onClick={() => setGuide(true)}>
          <svg viewBox="0 0 20 20" width="17" height="17" fill="none" stroke="currentColor" strokeWidth="1.5" aria-hidden="true">
            <circle cx="10" cy="10" r="8"/><path d="m8 6 6 4-6 4Z" fill="currentColor" stroke="none"/>
          </svg>
          {text.note}
        </button>
      </div>
    </div>
    {guide && <SkillGuide language={language} close={() => setGuide(false)}
      dispatch={() => {
        const animate = !matchMedia('(prefers-reduced-motion: reduce)').matches
        setGuide(false)
        setPinned(-1)
        leave()
        setSelected(!animate)
        setPlaying(animate)
        setStep(1)
      }}/>}
  </section>
}
