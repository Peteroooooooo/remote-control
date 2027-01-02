import React from 'react'
import './build.css'

const BUILD_ROWS = [
  { id: 1, label: 'compile', tag: 'c', w: '62%', delay: '0.42s', okDelay: '0.96s' },
  { id: 2, label: 'link', tag: 'l', w: '74%', delay: '0.84s', okDelay: '1.38s' },
  { id: 3, label: 'test', tag: 't', w: '56%', delay: '1.26s', okDelay: '1.80s' },
  { id: 4, label: 'result', tag: 'b', w: '68%', delay: '1.68s', okDelay: '2.22s' },
]

export function BuildActivity() {
  return (
    <div className="anim-build" aria-hidden="true">
      <div className="anim-build-win">
        <div className="anim-build-bar">
          <i className="anim-build-led" />
          <span className="anim-build-title">cargo · release</span>
          <span className="anim-build-ctrls"><i /><i /><i /></span>
        </div>

        <div className="anim-build-cmd">
          <span className="anim-build-prompt">❯</span>
          <span className="anim-build-cmdtext">cargo test --release</span>
          <i className="anim-build-caret" />
        </div>

        <div className="anim-build-logs">
          {BUILD_ROWS.map((row) => (
            <div
              key={row.id}
              className={'anim-build-row anim-build-row-' + row.tag}
              style={{ '--r-delay': row.delay, '--ok-delay': row.okDelay }}
            >
              <span className="anim-build-tag">{row.label}</span>
              <span className="anim-build-line" style={{ width: row.w }} />
              <span className="anim-build-ok">
                <svg viewBox="0 0 12 12" fill="none">
                  <path d="M2.4 6.2 4.9 8.7 9.6 3.5" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" />
                </svg>
              </span>
            </div>
          ))}
        </div>

        <div className="anim-build-foot">
          <div className="anim-build-prog">
            <i className="anim-build-prog-fill" />
          </div>
          <span className="anim-build-pass">
            <svg viewBox="0 0 12 12" fill="none">
              <path d="M2.2 6.2 4.8 8.8 9.8 3.4" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" />
            </svg>
            <b>PASS</b>
          </span>
        </div>
      </div>
    </div>
  )
}
