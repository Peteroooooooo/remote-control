import React from 'react'
import './verify.css'

const VERIFY_ROWS = [
  { id: 1, stub: '20%', bar: '58%', delay: '0.31s' },
  { id: 2, stub: '16%', bar: '72%', delay: '0.63s' },
  { id: 3, stub: '22%', bar: '46%', delay: '0.95s' },
  { id: 4, stub: '18%', bar: '64%', delay: '1.27s' },
]

export function VerifyActivity() {
  return (
    <div className="anim-verify" aria-hidden="true">
      <div className="verify-win">
        <div className="verify-titlebar">
          <i className="verify-led" />
          <span className="verify-title-bar">build-report.log</span>
          <span className="verify-win-ctrls">
            <i />
            <i />
            <i />
          </span>
        </div>
        <div className="verify-body">
          <span className="verify-beam" />
          {VERIFY_ROWS.map(({ id, stub, bar, delay }) => (
            <div
              key={id}
              className="verify-row"
              data-row={id}
              style={{ '--stub-w': stub, '--bar-w': bar, '--row-delay': delay }}
            >
              <i className="verify-pip" />
              <span className="verify-lines">
                <i className="verify-stub" />
                <i className="verify-bar" />
              </span>
              <span className="verify-tick">
                <svg viewBox="0 0 16 16" fill="none">
                  <path
                    d="M3.2 8.4 6.5 11.7 13 4.8"
                    stroke="currentColor"
                    strokeWidth="2.8"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                  />
                </svg>
              </span>
            </div>
          ))}
        </div>
      </div>

      <div className="verify-doc">
        <span className="verify-doc-lift">
          <svg viewBox="0 0 20 18" fill="none">
            <path
              d="M10 15.5V3.5M4.5 8.5 10 3l5.5 5.5"
              stroke="currentColor"
              strokeWidth="2.8"
              strokeLinecap="round"
              strokeLinejoin="round"
            />
          </svg>
        </span>
        <div className="verify-doc-sheet">
          <span className="verify-doc-fold" />
          <span className="verify-doc-tag" />
          <div className="verify-doc-lines">
            <span />
            <span />
            <span />
          </div>
        </div>
        <span className="verify-doc-sync">
          <svg viewBox="0 0 16 16" fill="none">
            <path
              d="M1.3 8.6 4.1 11.4 10.1 5.1 M7.4 10.3 8.6 11.5 14.6 5.1"
              stroke="currentColor"
              strokeWidth="2.8"
              strokeLinecap="round"
              strokeLinejoin="round"
            />
          </svg>
        </span>
      </div>
    </div>
  )
}
