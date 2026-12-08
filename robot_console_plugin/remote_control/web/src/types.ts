// Shapes of the plugin's REST answers (backend/__init__.py) shared by the page and its panels.
export interface Latest { version: string; checked_at: number; update_available: boolean }
export interface Code { token: string; code: string; expires_at: number | null; used: boolean }
export interface Device {
  id: string
  name: string
  status: string
  rtt_ms: number | null
  my_computer: boolean | null
  /** false: a temporary device (met with a code or on the LAN, not in the device list) */
  listed: boolean | null
  /** in: the other side asks to remember each other; out: this PC asked */
  asking: 'in' | 'out' | null
}
export interface NodeSettings {
  public: boolean; lan: boolean; boot: boolean; lock: boolean; awake: boolean; host_only: boolean; language: string
}
export interface Status {
  host: { ok: boolean; reason: 'not_wsl' | 'interop_off' | null }
  exe: { path: string | null; source: string | null; version: string | null; setting_invalid: boolean }
  install_dir: string | null
  service: { installed: boolean; running: boolean; state: string | null } | null
  node: {
    id: string
    service: boolean
    name: string
    custom_name: string
    settings: NodeSettings
    relays: { url: string; state: string }[]
    codes: Code[]
  } | null
  id: string | null
  devices: Device[]
  latest: Latest | null
  jobs_active: string[]
  /** unix seconds of the live part (node snapshot); newer backends only */
  fetched_at?: number
}
// Wall time dates legacy snapshots; the sequence orders requests even when two start in the same millisecond.
let statusOrder = 0
export const statusRequest = () => ({ at: Date.now(), order: ++statusOrder })
export type StatusRequest = ReturnType<typeof statusRequest>

export interface IssuedCode { token: string | null; code: string; expires_at: number | null }

export const shortId = (id: string) => (id.length > 16 ? `${id.slice(0, 8)}…${id.slice(-6)}` : id)

export async function copyText(text: string) {
  try {
    await navigator.clipboard.writeText(text)
  } catch {
    const area = document.createElement('textarea')
    area.value = text
    area.style.position = 'fixed'
    area.style.opacity = '0'
    document.body.appendChild(area)
    area.select()
    document.execCommand('copy')
    area.remove()
  }
}
