// Fixture for check-replay-strings: real v0.5.6 strings, including one whose Rust source escapes
// the quotes (`\"Allow Control\"`) and one quoted with its `eprintln!` call.
export const copy = {
  zh: { label: 'AI Agent 与命令行' },
  en: { label: 'AI agents and CLI' },
} as const;

export const appStrings = [
  { shown: 'Copied 1 file(s), 182.4 KB', source: 'Copied {files} file(s), {}', file: 'apps/remote-control/src/term.rs' },
  { shown: '已复制 1 个文件，共 182.4 KB', source: '已复制 {files} 个文件，共 {}', file: 'apps/remote-control/src/term.rs' },
  {
    shown: 'Waiting for the remote user to click "Allow Control" in the popup...',
    source: 'Waiting for the remote user to click "Allow Control" in the popup...',
    file: 'apps/remote-control/src/term.rs',
  },
  { shown: 'remote-control: ', source: 'eprintln!("remote-control: {e:#}")', file: 'apps/remote-control/src/main.rs', tag: 'v0.5.6' },
] as const;
