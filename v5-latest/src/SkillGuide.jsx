import React, { useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import './skill-guide.css'

const strings = {
  zh: {
    title: '安装 Remote Control Skill', label: '桌面端操作示意',
    nav: ['设备', '插件', '设置'], ai: 'AI 集成', install: '安装', done: '已安装',
    start: '查看六台电脑协作', close: '关闭演示',
    hints: ['在主控电脑上打开 Remote Control，选择「插件」。', '找到「AI 集成」，点击「安装」。', '在 Claude Code 或 Codex 中给已授权的电脑分配任务。'],
    devices: '我的设备', display: '虚拟显示器', replay: '再看一次',
  },
  en: {
    title: 'Install the Remote Control skill', label: 'Desktop walkthrough',
    nav: ['Devices', 'Plugins', 'Settings'], ai: 'AI Integration', install: 'Install', done: 'Installed',
    start: 'Watch all six computers', close: 'Close demo',
    hints: ['On the controlling computer, open Remote Control and select Plugins.', 'Find AI Integration and choose Install.', 'Ask Claude Code or Codex to run a task on your trusted computers.'],
    devices: 'My devices', display: 'Virtual display', replay: 'Replay',
  },
}

// Interactive facsimile of the desktop plugin card. It never accesses local files or devices.
export function SkillGuide({ language, close, dispatch }) {
  const text = strings[language]
  const [step, setStep] = useState(0)
  const dialog = useRef(null)
  const action = useRef(null)
  const pointer = <img className="guide-pointer" alt="" src="/assets/pixel-cursor.svg"/>
  useLayoutEffect(() => {
    const node = dialog.current
    node.showModal()
    return () => node.close()
  }, [])
  useLayoutEffect(() => { action.current?.focus({preventScroll: true}) }, [step])

  return createPortal(<dialog ref={dialog} className="skill-guide" aria-labelledby="skill-guide-title"
    onCancel={close} onClick={event => { if(event.target === dialog.current) close() }}>
    <div className="guide-sheet" data-guide-step={step}>
      <button className="guide-close" type="button" aria-label={text.close} onClick={close}>×</button>
      <small>{text.label}</small>
      <h3 id="skill-guide-title">{text.title}</h3>
      <div className="guide-window">
        <div className="guide-title"><img src="/assets/remote-control-icon.svg" alt=""/>Remote Control</div>
        <div className="guide-sidebar">
          <span>{text.nav[0]}</span>
          <button type="button" className="guide-plugins" ref={step===0 ? action : null}
            onClick={() => setStep(1)}>{text.nav[1]}{step === 0 && pointer}</button>
          <span>{text.nav[2]}</span>
        </div>
        <div className="guide-main">
          <strong>{step ? text.nav[1] : text.devices}</strong>
          {step===0 ? ['Studio','Build','Lab'].map(host => <div key={host}><i/>{host}</div>) : <>
            <div>EasyTier</div>
            <div>{text.display}</div>
            <div className="guide-plugin">
              <span>{text.ai}<small>Claude Code · Codex</small></span>
              {step===1 ? <button type="button" className="guide-install" ref={action} onClick={() => setStep(2)}>{text.install}{pointer}</button>
                : <strong className="guide-ready">✓ {text.done}</strong>}
            </div>
          </>}
        </div>
      </div>
      <div className="guide-progress" aria-hidden="true">
        {text.hints.map((hint,i) => <i key={i} data-ready={i <= step}/>)}
      </div>
      <p aria-live="polite"><span>{step+1} / 3</span>{text.hints[step]}</p>
      {step===2 && <div className="guide-actions">
        <button type="button" onClick={() => setStep(0)}>{text.replay}</button>
        <button className="guide-start" type="button" ref={action} onClick={dispatch}>{text.start} →</button>
      </div>}
    </div>
  </dialog>, document.body)
}
