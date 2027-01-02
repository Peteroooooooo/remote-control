// Fixture for check-replay-strings: real copy but no appStrings, so the doctor-title coverage
// rule fails (a stub would only warn).
export const copy = {
  zh: { label: '网络', title: '直连优先' },
  en: { label: 'Networking', title: 'Direct first' },
} as const;
