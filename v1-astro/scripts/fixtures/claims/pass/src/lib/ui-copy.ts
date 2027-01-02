// Fixture for lint-claims (must pass): the demo caveat (no denied pattern since v0.5.7) plus
// near-misses that the denied patterns must not catch.
export const shared = {
  zh: {
    demo: '在线试一试',
    demoCaveat: '网页交互预览：大厅界面的网页模拟，不连接任何电脑。',
    cursorNote: '图标里的光标（cursor）会双击「笔记本」。',
    // v0.5.7: virtual displays and the software H.264 fallback are real now; 120 MB is not 20 MB.
    vdisplay: '新建虚拟屏（virtual display），回退到软件编码（software encoding）；缓存 120 MB，码率 20 Mbps。',
  },
  en: {
    demo: 'Try the online demo',
    demoCaveat: 'Interactive web preview: a web mock-up of the lobby that connects to no computer.',
    // Whole-word rules: SUBMIT and MITM contain MIT, the lowercase cursor is not the editor.
    submit: 'SUBMIT the form; MITM is not possible; the icon cursor moves.',
    // The user-count regex needs a number before "users".
    members: 'Members and guests are separate users of the relay.',
  },
} as const;
