// Fixture for lint-claims (must pass): allow-listed FAQ strings, and denied words under the
// skipped keys `id`, `file`, `href` and `source`.
export const copy = {
  zh: {
    items: [
      { id: 'macos', q: '支持 macOS 或 Linux 吗？', a: '不支持做被控端或主控端。电脑端只有 Windows 10/11 版本，Linux 只用来运行自建中转。手机和平板可以用 Android 或 iOS 应用做主控。' },
      { id: 'appstore', q: 'iOS 版在 App Store 上吗？', a: '不在，也不在 TestFlight。iOS 版是未签名的预发布 IPA，需要用 Apple ID 签名后侧载；免费账号的签名 7 天有效。' },
    ],
  },
  en: {
    items: [
      { id: 'macos', q: 'Does it run on macOS or Linux?', a: 'Not as a host or a controller. The desktop app runs on Windows 10/11 only, and Linux runs only the private relay. Phones and tablets can be controllers with the Android or iOS app.' },
      { id: 'appstore', q: 'Is the iOS app on the App Store?', a: 'No, and not on TestFlight either. The iOS app is an unsigned prerelease IPA that you sign with an Apple ID and sideload; a free account’s signature lasts 7 days.' },
    ],
    links: [{ label: 'Release page', href: 'https://example.invalid/apps.apple.com/App Store' }],
  },
} as const;

export const appStrings = [
  { shown: 'Copied 1 file(s)', source: 'seamless macOS MIT', file: 'apps/macOS/MIT.rs' },
] as const;
