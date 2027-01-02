import React from 'react'
import './studio.css'

export function StudioActivity() {
  return (
    <div className="anim-studio" aria-hidden="true">
      <div className="anim-studio-win">
        <div className="anim-studio-bar">
          <span className="anim-studio-dots"><i /><i /><i /></span>
          <span className="anim-studio-titlebar">Canvas</span>
          <span className="anim-studio-pill" />
        </div>
        <div className="anim-studio-body">
          <span className="anim-studio-rail"><i /><i /><i /></span>
          <div className="anim-studio-canvas">
            <div className="anim-studio-artboard">
              <span className="anim-studio-hero">
                <i className="anim-studio-orb" />
                <i className="anim-studio-line" />
              </span>
              <span className="anim-studio-cards">
                <b /><b />
              </span>
            </div>
          </div>
        </div>
      </div>

      <div className="anim-studio-marquee">
        <i className="anim-studio-corner anim-studio-tl" />
        <i className="anim-studio-corner anim-studio-tr" />
        <i className="anim-studio-corner anim-studio-bl" />
        <i className="anim-studio-corner anim-studio-br" />
        <span className="anim-studio-dim">840×520</span>
      </div>

      <svg className="anim-studio-cursor" viewBox="0 0 24 24" fill="none">
        <path d="M12 2.5v6M12 15.5v6M2.5 12h6M15.5 12h6" stroke="#08111f" strokeWidth="3.4" strokeLinecap="round" />
        <path d="M12 2.5v6M12 15.5v6M2.5 12h6M15.5 12h6" stroke="#ffffff" strokeWidth="1.6" strokeLinecap="round" />
        <circle cx="12" cy="12" r="2.2" fill="#80c3ff" stroke="#08111f" strokeWidth="1.15" />
      </svg>

      <div className="anim-studio-flash" />

      <div className="anim-studio-thumb">
        <div className="anim-studio-thumb-shot">
          <span className="anim-studio-thumb-hero"><i /></span>
          <span className="anim-studio-thumb-cards"><b /><b /></span>
        </div>
        <div className="anim-studio-thumb-meta">
          <svg viewBox="0 0 12 12" fill="none">
            <rect x="1.2" y="2" width="9.6" height="8" rx="1.6" stroke="currentColor" strokeWidth="1.25" />
            <path d="M2.6 8.3 4.9 5.8l1.9 1.9 1.3-1.2 1.3 1.8" stroke="currentColor" strokeWidth="1.15" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
          <span>studio.png</span>
        </div>
      </div>
    </div>
  )
}

