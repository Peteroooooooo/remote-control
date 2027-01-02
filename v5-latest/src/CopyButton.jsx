import React, { useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import './copy-button.css'

function ManualCopy({ text, zh, label, close }) {
  const dialog = useRef(null)
  const field = useRef(null)
  const message = zh ? '未能自动复制，请手动复制下方内容。' : 'Couldn’t copy automatically. Copy the selected text below.'
  useLayoutEffect(() => {
    const el = dialog.current
    el.showModal()
    field.current.focus()
    field.current.select()
    return () => el.close()
  }, [])

  return createPortal(
    <dialog ref={dialog} className="manual-copy" aria-label={message} onCancel={close}
      onClick={e => { if (e.target === dialog.current) close() }}>
      <div>
        <p>{message}</p>
        <textarea ref={field} readOnly value={text} rows={text.includes('\n') ? 6 : 3}
          aria-label={label} spellCheck={false} onFocus={e => e.target.select()} />
        <button type="button" onClick={close}>{zh ? '关闭' : 'Close'}</button>
      </div>
    </dialog>, document.body
  )
}

export function CopyButton({ text, zh, className = '', label, copiedLabel, ...props }) {
  const [state, setState] = useState('idle')
  const request = useRef(0)
  const timer = useRef()
  const copied = state === 'copied'

  useLayoutEffect(() => {
    setState('idle')
    return () => {
      request.current++
      clearTimeout(timer.current)
    }
  }, [text])

  async function copy() {
    const id = ++request.current
    clearTimeout(timer.current)
    setState('pending')
    try {
      // Missing clipboard support and denied permissions need the same fallback.
      await navigator.clipboard.writeText(text)
      if (request.current !== id) return
      setState('copied')
      timer.current = setTimeout(() => {
        if (request.current === id) setState('idle')
      }, 1800)
    } catch {
      if (request.current === id) setState('manual')
    }
  }

  return <>
    <button type="button" {...props} className={`copy-action ${className}${copied ? ' is-copied' : ''}`}
      onClick={copy} aria-busy={state === 'pending'}>
      <svg width="15" height="15" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.65"
        strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        <g><rect x="7" y="7" width="10" height="10" rx="2.3" /><path d="M13 4.5A2.4 2.4 0 0 0 10.6 2H4.4A2.4 2.4 0 0 0 2 4.4v6.2a2.4 2.4 0 0 0 2.5 2.4" /></g>
        <path d="m3.5 10 4.2 4.2 8.8-9" strokeWidth="2.2"/>
      </svg>
      {copied ? copiedLabel : label}
    </button>
    <span className="copy-result" role="status">{copied ? copiedLabel : ''}</span>
    {state === 'manual' && <ManualCopy text={text} zh={zh} label={label} close={() => setState('idle')} />}
  </>
}
