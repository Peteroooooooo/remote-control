<!-- Remote Control page: install remote-control.exe on the Windows host of this WSL console, keep it online
     (window or background service), pair a phone with a connection code (QR), manage devices and settings.
     Layout: a status hero with a three-step readiness track, then pairing beside this PC's details, devices,
     settings, and the job list only when there are jobs. -->
<script setup lang="ts">
import { computed, onMounted, onUnmounted, reactive, ref } from 'vue'
import { ElButton, ElInput, ElMessage, ElMessageBox, ElSwitch } from 'element-plus'
import { RC } from './shared/sdk'
import { ACTIVE, makeKit, provideKit, type Job } from './shared/kit'
import { useJobs } from './shared/useJobs'
import JobList from './shared/JobList.vue'
import PairPanel from './PairPanel.vue'
import DevicesPanel from './DevicesPanel.vue'
import { copyText, shortId, statusRequest, type Latest, type Status, type StatusRequest } from './types'

const kit = makeKit('remote_control')
provideKit(kit)
const { t } = kit
const { GlassPanel, InfoTip } = RC().ui
const { jobs, refresh: refreshJobs, onFinished } = useJobs(kit)

const status = ref<Status | null>(null)
const statusAt = ref(0)          // ms when the backend took the shown snapshot
const loadError = ref('')
const loading = ref(false)
const acting = ref('')
const now = ref(Date.now())
const form = reactive({ name: '', lan: true, public: true, boot: true, lock: true, awake: true })
const formBase = ref('')
const savingSettings = ref(false)
type Draft = typeof form
let confirmedDraft: Draft | null = null
let shownOrder = 0

const exeReady = computed(() => !!status.value?.host.ok && !!status.value.exe.path)
const node = computed(() => status.value?.node ?? null)
const service = computed(() => status.value?.service ?? null)
const myId = computed(() => node.value?.id ?? status.value?.id ?? '')
const busyKinds = computed(() => new Set(jobs.value.filter((j) => ACTIVE.includes(j.state)).map((j) => j.kind)))
const formDirty = computed(() => JSON.stringify(form) !== formBase.value)
const paired = computed(() => (status.value?.devices ?? []).filter((d) => d.listed === true).length)
const requests = computed(() => (status.value?.devices ?? []).filter((d) => d.asking === 'in').length)

const serviceState = computed(() => {
  const s = service.value
  if (!s?.installed) return 'missing'
  return s.running ? 'running' : 'stopped'
})

/** The one-line verdict of the hero: what the user can do now */
const verdict = computed(() => {
  if (!node.value) return { tone: 'bad', key: 'offline' }
  if (requests.value) return { tone: 'warn', key: 'request' }
  if (!paired.value) return { tone: 'warn', key: 'unpaired' }
  return { tone: 'ok', key: 'ready' }
})

const steps = computed(() => [
  { key: 'installed', done: exeReady.value },
  { key: 'online', done: !!node.value },
  { key: 'paired', done: paired.value > 0 },
])

// The relay this PC uses to be found when no direct path exists (first one in use)
const relay = computed(() => {
  const r = node.value?.relays.find((x) => x.state === 'home' || x.state === 'temp')
  if (!r) return null
  try {
    return new URL(r.url.split(/[\s,]/)[0]).host
  } catch {
    return r.url
  }
})

const updatedText = computed(() => {
  if (!statusAt.value) return ''
  const s = Math.max(0, Math.round((now.value - statusAt.value) / 1000))
  return s < 5 ? t('updatedNow') : t('updatedAgo', { s })
})

const shownJobs = computed(() => jobs.value.map((j) => ({ ...j, title: jobTitle(j) })))
const showJobs = computed(() => jobs.value.length > 0)

function jobTitle(j: Job) {
  if (j.kind === 'service') {
    const action = String(j.params?.action ?? '')
    if (action === 'install' || action === 'uninstall') return t(`jobs.serviceAction.${action}`)
  }
  return ['install', 'update', 'service'].includes(j.kind) ? t(`jobs.kind.${j.kind}`) : j.title || j.kind
}

const phaseText = (j: Job) => (j.phase ? t(`jobs.phase.${j.phase}`) : '')
// An update or a service change runs on in Windows once started: stopping the job would only hide it
const cancellable = (j: Job) => j.kind === 'install'

function syncForm(s: Status | null) {
  const n = s?.node
  if (!n) return
  form.name = n.custom_name
  form.lan = n.settings.lan
  form.public = n.settings.public
  form.boot = n.settings.boot
  form.lock = n.settings.lock
  form.awake = n.settings.awake
  formBase.value = JSON.stringify(form)
}

// Keep the raw name here. Trimming is a wire-format decision, not an edit made after clicking Save.
function editsSince(base: Partial<Draft>, draft: Draft): Partial<Draft> {
  return Object.fromEntries(Object.entries(draft).filter(([key, v]) => v !== base[key as keyof Draft]))
}

function reconcileSavedForm() {
  if (!confirmedDraft || !status.value?.node) return
  const laterEdits = editsSince(confirmedDraft, form)
  syncForm(status.value)
  Object.assign(form, laterEdits)
  confirmedDraft = null
}

function show(s: Status, request: StatusRequest, saved = false) {
  // Order by when the backend took the snapshot (fetched_at), not by when the answer arrived: a slow answer
  // (a device action, an older poll) must not replace a newer one or clear a code issued in between
  const taken = s.fetched_at ? s.fetched_at * 1000 : request.at
  // a little older: an answer overtaken by a newer one. Much older: the backend clock was set back or it
  // restarted, and the answer is taken (the page must not freeze)
  const overtaken = request.order < shownOrder
  if (status.value && taken < statusAt.value && (statusAt.value - taken < 30000 || overtaken)) return
  if (taken === statusAt.value && overtaken && !saved) return
  status.value = s
  statusAt.value = taken
  // For equal snapshot times a completed PUT outranks requests still in flight at its completion.
  shownOrder = saved ? statusRequest().order : Math.max(shownOrder, request.order)
  loadError.value = ''
  if (savingSettings.value) return // show live status, but leave the draft alone until the PUT settles
  if (confirmedDraft) reconcileSavedForm()
  else if (!formBase.value || !formDirty.value) syncForm(s)
}

async function load(refresh = false) {
  if (loading.value) return
  loading.value = true
  try {
    const started = statusRequest()
    show(await kit.request<Status>('GET', refresh ? '/status?refresh=1' : '/status', undefined, 60000), started)
  } catch (e) {
    loadError.value = kit.errorText(e)
  } finally {
    loading.value = false
  }
}

async function act<T>(key: string, fn: () => Promise<T>): Promise<T | undefined> {
  acting.value = key
  try {
    return await fn()
  } catch (e) {
    ElMessage.error(kit.errorText(e))
    return undefined
  } finally {
    acting.value = ''
  }
}

async function confirm(title: string, body: string, danger = false) {
  try {
    await ElMessageBox.confirm(body, title, {
      confirmButtonText: t('local.ok'),
      cancelButtonText: t('local.cancel'),
      type: danger ? 'warning' : 'info',
      appendTo: document.body,
    })
    return true
  } catch {
    return false
  }
}

async function startJob(key: string, path: string, body?: unknown) {
  const job = await act(key, () => kit.request<Job>('POST', path, body))
  if (job) await refreshJobs()
}

const install = () => startJob('install', '/install')

async function update() {
  if (!(await confirm(t('local.updateConfirmTitle'), t('local.updateConfirm')))) return
  await startJob('update', '/update')
}

async function serviceAction(action: 'install' | 'uninstall') {
  const ok = action === 'install'
    ? await confirm(t('local.serviceConfirmTitle'), t('local.serviceConfirm'))
    : await confirm(t('local.uninstallConfirmTitle'), t('local.uninstallConfirm'), true)
  if (ok) await startJob(`service-${action}`, '/service', { action })
}

async function checkUpdate() {
  const out = await act('check', () => kit.request<{ latest: Latest }>('POST', '/check_update', undefined, 60000))
  if (out && status.value) {
    status.value.latest = out.latest
    if (!out.latest.update_available) ElMessage.success(t('local.upToDate'))
  }
}

async function openWindow() {
  const out = await act('launch', () => kit.request('POST', '/launch', undefined, 20000))
  if (out) {
    ElMessage.success(t('local.windowOpened'))
    setTimeout(() => load(true), 2500)
  }
}

async function saveSettings() {
  if (savingSettings.value || !status.value?.node || !formBase.value) return
  const submitted = { ...form }
  const body = editsSince(JSON.parse(formBase.value), submitted)
  if (!Object.keys(body).length) return
  if (body.name !== undefined) body.name = body.name.trim()
  savingSettings.value = true
  try {
    const started = statusRequest()
    show(await kit.request<Status>('PUT', '/config', body, 60000), started, true)
    confirmedDraft = submitted
    // Rebase on the latest accepted snapshot, never on a stale reply. If offline, wait for a node.
    reconcileSavedForm()
    ElMessage.success(t('settings.saved'))
  } catch (e) {
    ElMessage.error(kit.errorText(e))
  } finally {
    savingSettings.value = false
  }
}

function resetSettings() {
  syncForm(status.value)
}

async function copy(text: string) {
  await copyText(text)
  ElMessage.success(t('copied'))
}

onFinished(() => load(true))

// Codes expire and devices come and go: poll while the page is open and visible
let timer: ReturnType<typeof setInterval> | null = null
let clock: ReturnType<typeof setInterval> | null = null
onMounted(() => {
  load()
  timer = setInterval(() => { if (document.visibilityState === 'visible') load() }, 5000)
  clock = setInterval(() => { now.value = Date.now() }, 5000)
})
onUnmounted(() => {
  if (timer) clearInterval(timer)
  if (clock) clearInterval(clock)
})
</script>

<template>
  <div class="rmc">
    <div v-if="!status && !loadError" class="rmc-loading glass">
      <span class="rmc-spinner" />
      <span>{{ t('loading') }}</span>
    </div>

    <div v-if="loadError && !status" class="rmc-note bad">
      <span>{{ loadError }}</span>
      <ElButton size="small" @click="load(true)">{{ t('retry') }}</ElButton>
    </div>

    <GlassPanel v-if="status && !status.host.ok" :title="t('install.title')">
      <div class="rmc-note">{{ t(`host.${status.host.reason ?? 'not_wsl'}`) }}</div>
    </GlassPanel>

    <template v-else-if="status && !exeReady">
      <GlassPanel :title="t('install.title')">
        <div class="rmc-install">
          <div class="rmc-install-text">
            <p class="rmc-lead">{{ t('install.lead') }}</p>
            <div v-if="status.exe.setting_invalid" class="rmc-note">{{ t('install.settingInvalid') }}</div>
            <dl class="rmc-facts">
              <dt>{{ t('install.folder') }}</dt>
              <dd class="mono rmc-path">{{ status.install_dir ?? '–' }}</dd>
            </dl>
            <p class="rmc-hint">{{ t('install.hint') }}</p>
            <p class="rmc-hint">{{ t('install.elsewhere') }}</p>
          </div>
          <div class="rmc-install-action">
            <ElButton
              type="primary" :loading="acting === 'install'" :disabled="busyKinds.has('install')"
              @click="install"
            >
              {{ t('install.start') }}
            </ElButton>
          </div>
        </div>
      </GlassPanel>
      <GlassPanel v-if="showJobs" :title="t('jobs.title')">
        <JobList :jobs="shownJobs" :phase-text="phaseText" :cancellable="cancellable" @changed="refreshJobs" />
      </GlassPanel>
    </template>

    <template v-else-if="status">
      <!-- hero: verdict, readiness track, the main action -->
      <section class="rmc-hero glass" :class="verdict.tone">
        <div class="rmc-hero-main">
          <span class="rmc-hero-led" />
          <div class="rmc-hero-text">
            <h2 class="rmc-hero-title">{{ t(`hero.${verdict.key}.title`) }}</h2>
            <p class="rmc-hero-sub">{{ t(`hero.${verdict.key}.sub`, { name: node?.name ?? '' }) }}</p>
          </div>
          <div class="rmc-hero-actions">
            <span class="rmc-updated">{{ updatedText }}</span>
            <ElButton size="small" :loading="loading" @click="load(true)">{{ t('refresh') }}</ElButton>
            <ElButton
              v-if="!node" type="primary" size="small" :loading="acting === 'launch'" @click="openWindow"
            >
              {{ t('local.openWindow') }}
            </ElButton>
          </div>
        </div>
        <ol class="rmc-track">
          <li v-for="(s, i) in steps" :key="s.key" :class="{ done: s.done }">
            <span class="rmc-track-mark">
              <svg v-if="s.done" viewBox="0 0 16 16" aria-hidden="true"><path d="M3.5 8.5l3 3 6-7" /></svg>
              <template v-else>{{ i + 1 }}</template>
            </span>
            <span class="rmc-track-text">
              <span class="rmc-track-title">{{ t(`track.${s.key}.title`) }}</span>
              <span class="rmc-track-sub">{{ t(`track.${s.key}.${s.done ? 'done' : 'todo'}`, { n: paired }) }}</span>
            </span>
          </li>
        </ol>
      </section>

      <div class="rmc-grid">
        <PairPanel :status="status" :status-at="statusAt" @changed="load(true)" />

        <GlassPanel :title="t('local.title')" :tip="t('local.serviceTip')">
          <dl class="rmc-facts">
            <dt>{{ t('local.name') }}</dt>
            <dd class="rmc-wrap">{{ node?.name ?? '–' }}</dd>
            <dt>{{ t('local.deviceId') }}</dt>
            <dd>
              <template v-if="myId">
                <span class="mono" :title="myId">{{ shortId(myId) }}</span>
                <ElButton size="small" text @click="copy(myId)">{{ t('copy') }}</ElButton>
              </template>
              <template v-else>–</template>
            </dd>
            <dt>{{ t('local.version') }}</dt>
            <dd>
              <span class="mono">{{ status.exe.version ?? '–' }}</span>
              <span v-if="status.latest?.update_available" class="chip warning">
                {{ t('local.latest', { version: status.latest.version }) }}
              </span>
              <span v-else-if="status.latest" class="chip info">{{ t('local.upToDate') }}</span>
              <ElButton
                v-if="status.latest?.update_available" size="small" text type="primary" :loading="acting === 'update'"
                :disabled="busyKinds.has('update') || busyKinds.has('install') || busyKinds.has('service')"
                @click="update"
              >
                {{ t('local.update', { version: status.latest.version }) }}
              </ElButton>
              <ElButton v-else size="small" text :loading="acting === 'check'" @click="checkUpdate">
                {{ t('local.checkUpdate') }}
              </ElButton>
            </dd>
            <dt>{{ t('local.service') }}</dt>
            <dd>
              <span
                class="chip"
                :class="{ success: serviceState === 'running', warning: serviceState === 'stopped', info: serviceState === 'missing' }"
              >{{ t(`local.serviceState.${serviceState}`) }}</span>
              <ElButton
                v-if="!service?.installed" size="small" text type="primary" :loading="acting === 'service-install'"
                :disabled="busyKinds.has('service') || busyKinds.has('update')" @click="serviceAction('install')"
              >
                {{ t('local.installService') }}
              </ElButton>
              <ElButton
                v-else size="small" text :loading="acting === 'service-uninstall'"
                :disabled="busyKinds.has('service') || busyKinds.has('update')" @click="serviceAction('uninstall')"
              >
                {{ t('local.uninstallService') }}
              </ElButton>
            </dd>
            <dt>{{ t('local.route') }}</dt>
            <dd>
              <span v-if="relay" class="mono rmc-path">{{ relay }}</span>
              <span v-else class="rmc-dim">{{ t('local.routeNone') }}</span>
            </dd>
            <dt>{{ t('local.path') }}</dt>
            <dd class="mono rmc-path">{{ status.exe.path }}</dd>
          </dl>
          <div v-if="!node" class="rmc-note">{{ t('local.offlineNote') }}</div>
          <div class="rmc-actions">
            <ElButton size="small" :loading="acting === 'launch'" @click="openWindow">
              {{ t('local.openWindow') }}
            </ElButton>
          </div>
        </GlassPanel>
      </div>

      <DevicesPanel :status="status" @updated="show" />

      <GlassPanel v-if="node" :title="t('settings.title')" :tip="t('settings.tip')">
        <div class="rmc-settings">
          <label class="rmc-field">
            <span class="rmc-label">{{ t('settings.name') }}</span>
            <ElInput v-model="form.name" size="small" :maxlength="40" :placeholder="t('settings.namePlaceholder')" />
          </label>
          <div class="rmc-group">
            <div class="rmc-group-title">{{ t('settings.groupNetwork') }}</div>
            <div class="rmc-switch">
              <ElSwitch v-model="form.lan" size="small" />
              <span>{{ t('settings.lan') }}</span>
              <InfoTip :content="t('settings.lanHelp')" />
            </div>
            <div class="rmc-switch">
              <ElSwitch v-model="form.public" size="small" />
              <span>{{ t('settings.public') }}</span>
              <InfoTip :content="t('settings.publicHelp')" />
            </div>
          </div>
          <div class="rmc-group">
            <div class="rmc-group-title">
              {{ t('settings.groupService') }}
              <span v-if="!service?.installed" class="chip info">{{ t('settings.needsService') }}</span>
            </div>
            <div v-for="key in (['boot', 'lock', 'awake'] as const)" :key="key" class="rmc-switch">
              <ElSwitch v-model="form[key]" size="small" />
              <span :class="{ 'rmc-dim': !service?.installed }">{{ t(`settings.${key}`) }}</span>
            </div>
          </div>
        </div>
        <div class="rmc-actions">
          <ElButton type="primary" size="small" :disabled="!formDirty || savingSettings" :loading="savingSettings" @click="saveSettings">
            {{ t('settings.save') }}
          </ElButton>
          <ElButton v-if="formDirty" size="small" text @click="resetSettings">{{ t('settings.reset') }}</ElButton>
          <span v-if="formDirty" class="rmc-dim">{{ t('settings.unsaved') }}</span>
        </div>
      </GlassPanel>

      <GlassPanel v-if="showJobs" :title="t('jobs.title')">
        <JobList :jobs="shownJobs" :phase-text="phaseText" :cancellable="cancellable" @changed="refreshJobs">
          <template #result="{ job }">
            <span v-if="job.kind === 'install' && job.result" class="rmc-dim">
              {{ t('jobs.installed', { version: String(job.result.version ?? ''), path: String(job.result.path_win ?? '') }) }}
            </span>
            <span v-else-if="job.kind === 'update' && job.result" class="mono rmc-dim">
              {{ t('jobs.updated', { before: String(job.result.before ?? '–'), after: String(job.result.after ?? '–') }) }}
            </span>
            <span v-else-if="job.kind === 'service'" class="rmc-dim">{{ t('jobs.serviceDone') }}</span>
          </template>
        </JobList>
      </GlassPanel>
    </template>
  </div>
</template>

<style scoped>
.rmc {
  display: flex;
  flex-direction: column;
  gap: 14px;
  min-width: 0;
}
.rmc-loading {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 18px 20px;
  border-radius: var(--radius);
  color: var(--ink-2);
  font-size: 13px;
}
.rmc-spinner {
  width: 14px;
  height: 14px;
  border-radius: 50%;
  border: 2px solid var(--hairline);
  border-top-color: var(--accent);
  animation: rmc-spin 0.9s linear infinite;
}
@keyframes rmc-spin {
  to { transform: rotate(360deg); }
}
@media (prefers-reduced-motion: reduce) {
  .rmc-spinner { animation: none; }
}

/* hero */
.rmc-hero {
  --tone: var(--ok);
  position: relative;
  border-radius: var(--radius);
  padding: 16px 20px 14px;
  overflow: hidden;
}
.rmc-hero.warn { --tone: var(--warn); }
.rmc-hero.bad { --tone: var(--bad); }
.rmc-hero::before {
  content: '';
  position: absolute;
  inset: 0 auto 0 0;
  width: 3px;
  background: var(--tone);
}
.rmc-hero-main {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 12px 16px;
}
.rmc-hero-led {
  width: 12px;
  height: 12px;
  border-radius: 50%;
  flex: none;
  background: var(--tone);
  box-shadow: 0 0 0 5px color-mix(in srgb, var(--tone) 20%, transparent);
}
.rmc-hero-text {
  flex: 1 1 320px;
  min-width: 0;
}
.rmc-hero-title {
  margin: 0;
  font-size: 17px;
  font-weight: 650;
  color: var(--ink);
}
.rmc-hero-sub {
  margin: 3px 0 0;
  font-size: 13px;
  color: var(--ink-2);
  overflow-wrap: anywhere;
}
.rmc-hero-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.rmc-hero-actions .el-button + .el-button {
  margin-left: 0;
}
.rmc-updated {
  font-size: 12px;
  color: var(--ink-3);
  white-space: nowrap;
}
.rmc-track {
  list-style: none;
  margin: 14px 0 0;
  padding: 12px 0 0;
  border-top: 1px solid var(--hairline);
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
  gap: 10px 18px;
}
.rmc-track li {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
}
.rmc-track-mark {
  width: 24px;
  height: 24px;
  flex: none;
  border-radius: 50%;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  font-size: 12px;
  font-family: var(--font-mono);
  color: var(--ink-3);
  border: 1.5px solid color-mix(in srgb, var(--ink-3) 55%, transparent);
}
.rmc-track li.done .rmc-track-mark {
  border-color: var(--ok);
  background: color-mix(in srgb, var(--ok) 16%, transparent);
}
.rmc-track-mark svg {
  width: 14px;
  height: 14px;
  fill: none;
  stroke: color-mix(in srgb, var(--ok) 80%, var(--ink));
  stroke-width: 2;
  stroke-linecap: round;
  stroke-linejoin: round;
}
.rmc-track-text {
  display: flex;
  flex-direction: column;
  min-width: 0;
}
.rmc-track-title {
  font-size: 13px;
  font-weight: 600;
  color: var(--ink);
}
.rmc-track-sub {
  font-size: 12px;
  color: var(--ink-3);
  overflow-wrap: anywhere;
}

.rmc-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(400px, 1fr));
  gap: 14px;
  min-width: 0;
}
.rmc-install {
  display: flex;
  flex-wrap: wrap;
  gap: 16px;
  align-items: flex-start;
}
.rmc-install-text {
  flex: 1 1 420px;
  min-width: 0;
}
.rmc-install-action {
  flex: none;
}
.rmc-lead {
  margin: 0 0 12px;
  color: var(--ink);
  line-height: 1.6;
}
.rmc-hint {
  margin: 8px 0 0;
  font-size: 12.5px;
  color: var(--ink-3);
  line-height: 1.5;
}
.rmc-facts {
  display: grid;
  grid-template-columns: max-content minmax(0, 1fr);
  gap: 8px 14px;
  margin: 0;
  font-size: 13px;
  align-items: center;
}
.rmc-facts dt {
  color: var(--ink-3);
}
.rmc-facts dd {
  margin: 0;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 8px;
  min-width: 0;
  color: var(--ink);
}
.rmc-path,
.rmc-wrap {
  overflow-wrap: anywhere;
  min-width: 0;
}
.rmc-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  margin-top: 14px;
}
.rmc-actions .el-button + .el-button {
  margin-left: 0;
}
.rmc-note {
  margin-top: 12px;
  padding: 10px 12px;
  border-radius: 10px;
  border: 1px solid var(--note-edge);
  background: var(--note-bg);
  color: var(--note-ink);
  font-size: 13px;
  line-height: 1.55;
}
.rmc-note.bad {
  margin-top: 0;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  color: color-mix(in srgb, var(--bad) 80%, var(--ink));
}
.rmc-label {
  font-size: 12.5px;
  color: var(--ink-3);
}
.rmc-dim {
  font-size: 12.5px;
  color: var(--ink-3);
}
.rmc-settings {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(260px, 1fr));
  gap: 16px 24px;
  align-items: start;
}
.rmc-field {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
}
.rmc-group {
  display: flex;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
}
.rmc-group-title {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 12.5px;
  color: var(--ink-3);
}
.rmc-switch {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 13px;
  color: var(--ink);
  min-width: 0;
}
</style>
