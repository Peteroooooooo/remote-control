import React from 'react'
import './archive.css'

export function ArchiveScreen() {
  return (
    <div className="anim-archive" aria-hidden="true">
      <div className="anim-archive-vault">
        <div className="anim-archive-bar">
          <span className="anim-archive-brand">
            <i className="anim-archive-dot" />
            <span className="anim-archive-manifest">sha256sums.txt</span>
          </span>
          <span className="anim-archive-win-ctrls">
            <i /><i /><i />
          </span>
        </div>

        <div className="anim-archive-body">
          <div className="anim-archive-tray">
            <span className="anim-archive-corners" />

            <svg className="anim-archive-idle-ico" viewBox="0 0 28 24" fill="none">
              <path
                d="M4 9.5h20l-2 10.5a2 2 0 0 1-2 1.6H8a2 2 0 0 1-2-1.6L4 9.5Z"
                stroke="currentColor"
                strokeWidth="2.1"
                strokeLinejoin="round"
              />
              <path
                d="M14 3v9m0 0-3.2-3.2M14 12l3.2-3.2"
                stroke="currentColor"
                strokeWidth="2.1"
                strokeLinecap="round"
                strokeLinejoin="round"
              />
            </svg>

            <div className="anim-archive-cards">
              <span className="anim-archive-card anim-archive-card-1">
                <i className="anim-archive-card-head" />
                <b /><b />
              </span>
              <span className="anim-archive-card anim-archive-card-2">
                <i className="anim-archive-card-head" />
                <b /><b />
              </span>
              <span className="anim-archive-card anim-archive-card-3">
                <i className="anim-archive-card-head" />
                <b /><b />
              </span>
            </div>

            <div className="anim-archive-band">
              <span className="anim-archive-band-stripe" />
              <span className="anim-archive-zip-head" />
            </div>

            <span className="anim-archive-pulse anim-archive-pulse-1" />
            <span className="anim-archive-pulse anim-archive-pulse-2" />

            <div className="anim-archive-shield">
              <svg className="anim-archive-shield-lock" viewBox="0 0 24 24" fill="none">
                <path
                  d="M12 2.5 19.5 5.6v5.7c0 4.8-3.2 8.9-7.5 10.2-4.3-1.3-7.5-5.4-7.5-10.2V5.6L12 2.5Z"
                  fill="currentColor"
                  opacity=".18"
                  stroke="currentColor"
                  strokeWidth="2"
                  strokeLinejoin="round"
                />
                <rect x="8.8" y="11" width="6.4" height="5.2" rx="1.2" fill="currentColor" />
                <path
                  d="M10.1 11V9.2a1.9 1.9 0 0 1 3.8 0V11"
                  stroke="currentColor"
                  strokeWidth="1.9"
                  strokeLinecap="round"
                />
              </svg>

              <svg className="anim-archive-shield-ok" viewBox="0 0 24 24" fill="none">
                <path
                  d="M12 2.5 19.5 5.6v5.7c0 4.8-3.2 8.9-7.5 10.2-4.3-1.3-7.5-5.4-7.5-10.2V5.6L12 2.5Z"
                  fill="currentColor"
                  opacity=".2"
                  stroke="currentColor"
                  strokeWidth="2"
                  strokeLinejoin="round"
                />
                <path
                  className="anim-archive-check-path"
                  d="M8 12.2 10.8 15l5.4-5.6"
                  pathLength="1"
                  stroke="currentColor"
                  strokeWidth="2.5"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                />
              </svg>
            </div>
          </div>
        </div>

        <div className="anim-archive-hash">
          <span className="anim-archive-hash-glyph">SHA-256</span>
          <span className="anim-archive-hash-track">
            <i className="anim-archive-hash-fill" />
            <i className="anim-archive-hash-sheen" />
          </span>
        </div>
      </div>
    </div>
  )
}
