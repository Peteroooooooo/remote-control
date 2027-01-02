// Fixture for lint-claims (must fail on every string under `copy.en.bad` and `copy.zh.bad`).
export const copy = {
  zh: {
    bad: [
      '支持 Mac 版和虚拟显示器。',
      '始终优先走延迟最低的路径，切换无缝。',
      '已有 1.2 万用户。',
      '零知识加密，TLS 1.3。',
      '首次弹窗确认后即可游戏串流。',
      // v0.5.7: stale README sizes and GPU-less claims.
      '单个 exe 约 20 MB，Android 版约 5.2 MB，无需显卡。',
    ],
  },
  en: {
    bad: [
      'Coming to macOS soon.',
      'Released under the MIT license.',
      'Works with Cursor, Copilot and Gemini.',
      'Trusted by 10,000+ users.',
      'Direct always wins and the frame counter never stops.',
      'Multi-Touch gestures with automatic updates? No: auto-update is on.',
      // Near-miss of an allow-listed string: one extra character is no longer exact.
      'Does it run on macOS or Linux? ',
      // A no-break space between the words still matches "App Store".
      'Get it on the App Store.',
      // v0.5.7: hard-coded versions and the old audio line.
      'In v0.5.6 audio plays on the Windows viewer only; v0.5.7 runs without a GPU.',
    ],
    ok: 'Five devices, each with its own device ID.',
  },
} as const;
