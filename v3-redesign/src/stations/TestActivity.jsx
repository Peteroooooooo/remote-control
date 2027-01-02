import React from 'react'
import './test.css'

export function TestGuiScreen() {
  return (
    <div className="anim-test" aria-hidden="true">
      <div className="anim-test-win">
        <div className="anim-test-header">
          <span className="anim-test-tabs">
            <i className="anim-test-tab anim-test-tab-1" />
            <i className="anim-test-tab anim-test-tab-2" />
          </span>
          <span className="anim-test-winbtns">
            <i />
            <i />
            <i className="anim-test-winclose" />
          </span>
        </div>

        <div className="anim-test-row-1">
          <span className="anim-test-label">
            <i className="anim-test-dot" />
            <b className="anim-test-bar" />
          </span>
          <span className="anim-test-toggle anim-test-toggle-main">
            <i />
          </span>
        </div>

        <div className="anim-test-row-2">
          <div className="anim-test-ctrl anim-test-ctrl-2">
            <span className="anim-test-check">
              <svg viewBox="0 0 12 12" fill="none">
                <path
                  d="M2.4 6.2 5 8.8 9.8 3.4"
                  stroke="currentColor"
                  strokeWidth="2.1"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                />
              </svg>
            </span>
            <b className="anim-test-bar anim-test-bar-sm" />
          </div>
          <div className="anim-test-ctrl anim-test-ctrl-passive">
            <span className="anim-test-toggle anim-test-toggle-mini anim-test-on">
              <i />
            </span>
            <b className="anim-test-bar anim-test-bar-xs" />
          </div>
        </div>

        <div className="anim-test-cta">
          <span className="anim-test-cta-ico anim-test-cta-play">
            <svg viewBox="0 0 12 12" fill="currentColor">
              <path d="M3 2.2 10 6 3 9.8Z" />
            </svg>
          </span>
          <span className="anim-test-cta-ico anim-test-cta-check">
            <svg viewBox="0 0 12 12" fill="none">
              <path
                d="M2.2 6.2 4.9 8.9 9.9 3.3"
                stroke="currentColor"
                strokeWidth="2.1"
                strokeLinecap="round"
                strokeLinejoin="round"
              />
            </svg>
          </span>
          <b className="anim-test-cta-bar" />
        </div>

        <i className="anim-test-ripple anim-test-ripple-1" />
        <i className="anim-test-ripple anim-test-ripple-2" />
        <i className="anim-test-ripple anim-test-ripple-3" />

        <span className="anim-test-cursor">
          <svg viewBox="0 0 20 24" fill="none">
            <path
              d="M2.5 2.2 16.8 11.4 10.2 12.7 13.4 19.6 10.4 21 7.2 14.1 2.5 18.2Z"
              fill="#0f172a"
              stroke="#ffffff"
              strokeWidth="2.1"
              strokeLinejoin="round"
            />
          </svg>
        </span>
      </div>
    </div>
  )
}
