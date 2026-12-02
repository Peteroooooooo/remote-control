<!-- Pairing a phone: one-hour single-use connection code as a QR code and as text, with a countdown.
     Before a code exists the panel shows the steps beside an empty QR frame and one primary action. -->
<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { ElButton, ElMessage, ElProgress } from 'element-plus'
import { encode } from 'uqr'
import { RC } from './shared/sdk'
import { useKit } from './shared/kit'
import { copyText, type IssuedCode, type Status } from './types'

const props = defineProps<{ status: Status; statusAt: number }>()
const emit = defineEmits<{ changed: [] }>()
const kit = useKit()
const { t } = kit
const { GlassPanel } = RC().ui

const LIFETIME = 3600
const issued = ref<IssuedCode | null>(null)
const issuedAt = ref(0)          // ms; a status fetched before this cannot know the code yet
const busy = ref('')
const now = ref(Date.now() / 1000)

const node = computed(() => props.status.node)
const left = computed(() => (issued.value?.expires_at ? Math.max(0, issued.value.expires_at - now.value) : null))
const leftText = computed(() => {
  const s = left.value
  if (s == null) return ''
  if (s < 60) return t('pair.expiresSoon')
  return t('pair.expiresIn', { min: Math.floor(s / 60) })
})
const otherCodes = computed(() =>
  (node.value?.codes ?? [])
    .filter((c) => c.code !== issued.value?.code && !c.used && !(c.expires_at && c.expires_at <= now.value))
    .sort((a, b) => (b.expires_at ?? 0) - (a.expires_at ?? 0)),
)

const qr = computed(() => {
  if (!issued.value?.code) return null
  try {
    const q = encode(issued.value.code, { ecc: 'L', border: 2 })
    let d = ''
    q.data.forEach((row, y) => row.forEach((on, x) => { if (on) d += `M${x} ${y}h1v1h-1z` }))
    return { size: q.size, path: d }
  } catch {
    return null
  }
})

async function run<T>(key: string, fn: () => Promise<T>) {
  busy.value = key
  try {
    return await fn()
  } catch (e) {
    ElMessage.error(kit.errorText(e))
    return undefined
  } finally {
    busy.value = ''
  }
}

async function generate() {
  const out = await run('code', () => kit.request<IssuedCode>('POST', '/code', undefined, 40000))
  if (out) {
    issued.value = out
    issuedAt.value = Date.now()
    now.value = Date.now() / 1000
    emit('changed')
  }
}

async function revoke(token: string | null) {
  if (!token) return
  const out = await run(`revoke-${token}`, () => kit.request('POST', '/code/revoke', { token }))
  if (out) {
    if (issued.value?.token === token) issued.value = null
    ElMessage.success(t('pair.revoked'))
    emit('changed')
  }
}

async function copy(text: string) {
  await copyText(text)
  ElMessage.success(t('copied'))
}

// A code that expired, or that the program dropped (used, revoked, voided by closing its window), goes away
watch(now, () => {
  if (issued.value?.expires_at && issued.value.expires_at <= now.value) issued.value = null
})
watch(() => props.status, (s) => {
  const cur = issued.value
  if (!cur?.token || props.statusAt <= issuedAt.value) return
  if (!s.node || !s.node.codes.some((c) => c.token === cur.token && !c.used)) issued.value = null
})

let clock: ReturnType<typeof setInterval> | null = null
onMounted(() => { clock = setInterval(() => { now.value = Date.now() / 1000 }, 5000) })
onUnmounted(() => { if (clock) clearInterval(clock) })
</script>

<template>
  <GlassPanel :title="t('pair.title')" :tip="t('pair.tip')">
    <div class="rmc-android">
      <a href="https://github.com/Peteroooooooo/remote-control/releases/download/v0.3.8/remote-control.apk"
         target="_blank" rel="noopener noreferrer">{{ t('pair.apk') }}</a>
      <p class="rmc-hint">{{ t('pair.androidHint') }}</p>
    </div>
    <div class="rmc-pair">
      <div class="rmc-qr-box" :class="{ empty: !qr }">
        <svg
          v-if="qr" class="rmc-qr" :viewBox="`0 0 ${qr.size} ${qr.size}`" shape-rendering="crispEdges"
          role="img" :aria-label="t('pair.qrLabel')"
        >
          <rect :width="qr.size" :height="qr.size" fill="#fff" />
          <path :d="qr.path" fill="#000" />
        </svg>
        <template v-else>
          <svg class="rmc-qr-ghost" viewBox="0 0 24 24" aria-hidden="true">
            <path d="M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM5 5v3h3V5zM16 5v3h3V5zM5 16v3h3v-3zM14 14h3v3h-3zM18 18h3v3h-3zM18 14h3v2h-3zM14 18h2v3h-2z" />
          </svg>
          <span class="rmc-qr-hint">{{ t('pair.qrEmpty') }}</span>
        </template>
      </div>

      <div class="rmc-pair-side">
        <template v-if="issued">
          <div class="rmc-label">{{ t('pair.codeLabel') }}</div>
          <div class="rmc-code-text mono">{{ issued.code }}</div>
          <div v-if="left != null" class="rmc-countdown">
            <ElProgress
              :percentage="Math.round((left / LIFETIME) * 100)" :stroke-width="4" :show-text="false"
              :status="left < 300 ? 'warning' : undefined"
            />
            <span class="rmc-dim">{{ leftText }}</span>
          </div>
          <div class="rmc-row">
            <ElButton size="small" type="primary" @click="copy(issued.code)">{{ t('pair.copyCode') }}</ElButton>
            <ElButton size="small" :loading="busy === 'code'" @click="generate">{{ t('pair.regenerate') }}</ElButton>
            <ElButton
              v-if="issued.token" size="small" text :loading="busy === `revoke-${issued.token}`"
              @click="revoke(issued.token)"
            >
              {{ t('pair.revoke') }}
            </ElButton>
          </div>
          <p class="rmc-hint">{{ t('pair.afterCode') }}</p>
        </template>
        <template v-else>
          <ol class="rmc-steps">
            <li>{{ t('pair.step1') }}</li>
            <li>{{ t('pair.step2') }}</li>
            <li>{{ t('pair.step3') }}</li>
          </ol>
          <div class="rmc-row">
            <ElButton type="primary" :disabled="!node" :loading="busy === 'code'" @click="generate">
              {{ t('pair.generate') }}
            </ElButton>
          </div>
          <p v-if="!node" class="rmc-hint warn">{{ t('pair.offline') }}</p>
        </template>
      </div>
    </div>

    <div v-if="otherCodes.length" class="rmc-codes">
      <div class="rmc-label">{{ t('pair.active') }}</div>
      <div v-for="c in otherCodes" :key="c.token" class="rmc-code-row">
        <span class="mono rmc-ellipsis" :title="c.code">{{ c.code }}</span>
        <ElButton size="small" text :loading="busy === `revoke-${c.token}`" @click="revoke(c.token)">
          {{ t('pair.revoke') }}
        </ElButton>
      </div>
    </div>
  </GlassPanel>
</template>

<style scoped>
.rmc-android { margin-bottom: 14px; }
.rmc-android a { display: inline-block; color: var(--ink); text-decoration: underline; text-underline-offset: 3px; margin-bottom: 4px; }
.rmc-pair {
  display: flex;
  flex-wrap: wrap;
  gap: 18px;
  align-items: flex-start;
}
.rmc-qr-box {
  flex: none;
  width: 176px;
  height: 176px;
  border-radius: 12px;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  overflow: hidden;
  border: 1px solid var(--hairline);
}
.rmc-qr-box.empty {
  border-style: dashed;
  border-color: color-mix(in srgb, var(--ink-3) 50%, transparent);
}
.rmc-qr {
  width: 100%;
  height: 100%;
  display: block;
}
.rmc-qr-ghost {
  width: 56px;
  height: 56px;
  fill: color-mix(in srgb, var(--ink-3) 45%, transparent);
}
.rmc-qr-hint {
  font-size: 12px;
  color: var(--ink-3);
  text-align: center;
  padding: 0 12px;
}
.rmc-pair-side {
  flex: 1 1 240px;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.rmc-steps {
  margin: 0;
  padding-left: 20px;
  font-size: 13px;
  line-height: 1.65;
  color: var(--ink-2);
}
.rmc-label {
  font-size: 12.5px;
  color: var(--ink-3);
}
.rmc-code-text {
  padding: 8px 10px;
  border: 1px solid var(--hairline);
  border-radius: 8px;
  font-size: 12px;
  line-height: 1.5;
  color: var(--ink);
  overflow-wrap: anywhere;
  max-height: 84px;
  overflow: auto;
  user-select: all;
}
.rmc-countdown {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto;
  align-items: center;
  gap: 10px;
}
.rmc-row {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}
.rmc-row .el-button + .el-button {
  margin-left: 0;
}
.rmc-hint {
  margin: 0;
  font-size: 12.5px;
  line-height: 1.5;
  color: var(--ink-3);
}
.rmc-hint.warn {
  color: color-mix(in srgb, var(--warn) 70%, var(--ink));
}
.rmc-dim {
  font-size: 12.5px;
  color: var(--ink-3);
  white-space: nowrap;
}
.rmc-codes {
  margin-top: 14px;
  padding-top: 10px;
  border-top: 1px solid var(--hairline);
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.rmc-code-row {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto;
  align-items: center;
  gap: 8px;
  font-size: 12.5px;
}
.rmc-ellipsis {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--ink-2);
}
</style>
