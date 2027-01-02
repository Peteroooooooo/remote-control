// Fixture for check-replay-strings: must fail.
// - appStrings[0]: source reworded ("files" instead of "file(s)"), not in term.rs
// - appStrings[1]: no `file`
// - appStrings[2]: real string, passes
export const copy = {
  zh: { label: 'AI Agent 与命令行' },
  en: { label: 'AI agents and CLI' },
} as const;

export const appStrings = [
  { shown: 'Copied 1 files, 182.4 KB', source: 'Copied {files} files, {}', file: 'apps/remote-control/src/term.rs' },
  { shown: 'remote-control: ', source: 'remote-control: ' },
  { shown: 'Copied 1 file(s), 182.4 KB', source: 'Copied {files} file(s), {}', file: 'apps/remote-control/src/term.rs' },
] as const;
