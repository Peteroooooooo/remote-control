// Fixture for check-replay-strings: the cli.rs `set` error, with its Rust format placeholders.
export const copy = {
  zh: { label: '批量部署' },
  en: { label: 'Fleet' },
} as const;

export const appStrings = [
  { shown: 'Error: `public` is on or off, not `of`', source: '`{key}` is on or off, not `{value}`', file: 'apps/remote-control/src/cli.rs' },
] as const;
