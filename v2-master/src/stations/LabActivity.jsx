import React from 'react'
import './lab.css'

const LAB_EQ_BARS = [
  { h: 0.44, lo: 0.28, hi: 0.72, dur: '0.78s', del: '0ms' },
  { h: 0.68, lo: 0.34, hi: 0.88, dur: '0.94s', del: '-180ms' },
  { h: 0.52, lo: 0.26, hi: 0.76, dur: '0.71s', del: '-320ms' },
  { h: 0.82, lo: 0.42, hi: 0.94, dur: '1.06s', del: '-90ms' },
  { h: 0.60, lo: 0.30, hi: 0.84, dur: '0.83s', del: '-410ms' },
  { h: 0.74, lo: 0.38, hi: 0.90, dur: '0.89s', del: '-240ms' },
  { h: 0.48, lo: 0.26, hi: 0.74, dur: '0.68s', del: '-510ms' },
  { h: 0.86, lo: 0.44, hi: 0.96, dur: '1.12s', del: '-140ms' },
  { h: 0.58, lo: 0.32, hi: 0.80, dur: '0.76s', del: '-360ms' },
  { h: 0.70, lo: 0.36, hi: 0.86, dur: '0.98s', del: '-260ms' },
]

// Seamless two-period polyline (period = 120 units inside 240x48 viewBox) for glitch-free horizontal scroll.
const LAB_FRAME_PERIOD = 'l12 0 4 -2 8 2 8 0 4 -6 4 9 6 -3 18 0 6 -2 6 2 14 0 4 -4 5 6 5 -2 16 0'
const LAB_LIVE_LINE = `M0 18 ${LAB_FRAME_PERIOD} ${LAB_FRAME_PERIOD}`

const LAB_LIVE_AREA = LAB_LIVE_LINE + ' L240 48 L0 48 Z'

export function LabTelemetryAnim({ step }) {
  return (
    <div className="anim-lab" aria-hidden="true">
      <div className="anim-lab-hud">
        <span className="anim-lab-fx-rail" />

        <div className="anim-lab-head">
          <div className="anim-lab-brand">
            <svg className="anim-lab-emblem" viewBox="0 0 16 16" fill="none">
              <path
                d="M8 1.4 13.8 4.8v6.4L8 14.6 2.2 11.2V4.8L8 1.4Z"
                stroke="currentColor"
                strokeWidth="1.5"
                strokeLinejoin="round"
              />
              <path d="M5.4 6.6 8 8.3l2.6-1.7M8 8.3v3.2" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" />
            </svg>
            <span className="anim-lab-codec">HEVC</span>
          </div>

          <div className="anim-lab-badge">
            {step === 0 && (
              <>
                <i className="anim-lab-dot" />
                <b>IDLE</b>
              </>
            )}
            {step === 1 && (
              <>
                <i className="anim-lab-dot" />
                <b>120</b>
                <em>FPS</em>
              </>
            )}
            {step === 2 && (
              <>
                <svg className="anim-lab-lock-ico" viewBox="0 0 14 14" fill="none">
                  <path d="M2.6 7.4 5.5 10.3 11.4 4.1" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round" />
                </svg>
                <b>OK</b>
              </>
            )}
          </div>
        </div>

        <div className="anim-lab-plot">
          <div className="anim-lab-grid">
            <i className="anim-lab-target-rule" />
            <i className="anim-lab-mid-rule" />
          </div>

          <div className="anim-lab-bars">
            {LAB_EQ_BARS.map((bar, idx) => (
              <span
                key={idx}
                className="anim-lab-bar"
                style={{
                  '--lab-h': bar.h,
                  '--lab-lo': bar.lo,
                  '--lab-hi': bar.hi,
                  '--lab-dur': bar.dur,
                  '--lab-del': bar.del,
                }}
              />
            ))}
          </div>

          <div className="anim-lab-curves">
            <svg className="anim-lab-svg anim-lab-svg-idle" viewBox="0 0 120 48" preserveAspectRatio="none">
              <path className="anim-lab-area-idle" d="M0 39 L120 39 L120 48 L0 48 Z" />
              <path className="anim-lab-stroke-idle" d="M0 39 L120 39" fill="none" />
            </svg>

            <div className="anim-lab-live-track">
              <svg className="anim-lab-svg anim-lab-svg-live" viewBox="0 0 240 48" preserveAspectRatio="none">
                <path className="anim-lab-area-live" d={LAB_LIVE_AREA} />
                <path className="anim-lab-glow-live" d={LAB_LIVE_LINE} fill="none" />
                <path className="anim-lab-stroke-live" d={LAB_LIVE_LINE} fill="none" />
              </svg>
            </div>

            <svg className="anim-lab-svg anim-lab-svg-lock" viewBox="0 0 120 48" preserveAspectRatio="none">
              <path className="anim-lab-area-lock" d="M0 15 L120 15 L120 48 L0 48 Z" />
              <path className="anim-lab-glow-lock" d="M0 15 L120 15" fill="none" />
              <path className="anim-lab-stroke-lock" d="M0 15 L120 15" fill="none" />
            </svg>
          </div>

          <span className="anim-lab-scan" />
          <span className="anim-lab-lock-sweep" />
          <span className="anim-lab-lock-tag">8.33 ms</span>
        </div>

        <div className="anim-lab-gpu">
          <span className="anim-lab-gpu-label">GPU</span>
          <span className="anim-lab-gpu-track">
            <i className="anim-lab-gpu-fill" />
          </span>
        </div>
      </div>
    </div>
  )
}

// Bespoke screen layer for host === 'Test' inside Activity() in D:\AI\projects\remote-control-website\src\AgentScenario.jsx
// Render <TestGuiScreen /> inside <div className={'agent-activity agent-os-' + os} data-host={host}>
// (kept mounted across step 0, 1, 2 so CSS [data-step] and [data-running] drive seamless transitions).