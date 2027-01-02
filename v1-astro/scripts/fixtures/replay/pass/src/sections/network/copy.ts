// Fixture for check-replay-strings: doctor titles, tag taken from an extensionless import.
import { SOURCE_TAG } from '../../lib/sources';

export const copy = {
  zh: { label: '网络' },
  en: { label: 'Networking' },
} as const;

export const appStrings = [
  { shown: '[OK]   Cone NAT (eligible for P2P hole-punching)', source: 'Cone NAT (eligible for P2P hole-punching)', file: 'apps/remote-control/src/doctor.rs', tag: SOURCE_TAG },
  { shown: '[OK]   Windows Firewall allows this app', source: 'Windows Firewall allows this app', file: 'apps/remote-control/src/doctor.rs' },
  { shown: '[OK]   局域网环境正常', source: '局域网环境正常', file: 'apps/remote-control/src/doctor.rs' },
] as const;
