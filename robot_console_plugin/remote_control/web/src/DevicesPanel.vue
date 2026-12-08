<!-- Device list: remember requests from the other side first (agree / decline), then the saved and temporary
     devices with online state, latency and "my computer" (connects without asking); rename, remember, remove. -->
<script setup lang="ts">
import { computed, ref } from 'vue'
import {
  ElButton, ElEmpty, ElMessage, ElMessageBox, ElPopconfirm, ElSwitch, ElTable, ElTableColumn, ElTooltip,
} from 'element-plus'
import { RC } from './shared/sdk'
import { useKit } from './shared/kit'
import { shortId, statusRequest, type Device, type Status, type StatusRequest } from './types'

const props = defineProps<{ status: Status }>()
const emit = defineEmits<{ updated: [status: Status, started: StatusRequest] }>()
const kit = useKit()
const { t } = kit
const { GlassPanel } = RC().ui

const busy = ref('')
const online = computed(() => !!props.status.node)
const devices = computed(() => props.status.devices)
const requests = computed(() => devices.value.filter((d) => d.asking === 'in'))
const onlineCount = computed(() => devices.value.filter((d) => d.status === 'online').length)
const enc = encodeURIComponent

async function call(key: string, method: string, path: string, body?: unknown, done?: string) {
  busy.value = key
  try {
    const started = statusRequest()
    const s = await kit.request<Status>(method, `/devices/${path}`, body, 60000)
    emit('updated', s, started)
    if (done) ElMessage.success(done)
  } catch (e) {
    ElMessage.error(kit.errorText(e))
  } finally {
    busy.value = ''
  }
}

const agree = (d: Device) => call(`agree-${d.id}`, 'POST', `${enc(d.id)}/agree`, undefined, t('devices.agreed', { name: d.name }))
const refuse = (d: Device) => call(`refuse-${d.id}`, 'POST', `${enc(d.id)}/refuse`)
const remember = (d: Device) => call(`remember-${d.id}`, 'POST', `${enc(d.id)}/remember`, undefined, t('devices.asked'))
const cancelAsk = (d: Device) => call(`cancel-${d.id}`, 'POST', `${enc(d.id)}/cancel_remember`)
const setMine = (d: Device, on: boolean) => call(`mine-${d.id}`, 'PUT', enc(d.id), { my_computer: on })
const remove = (d: Device) => call(`remove-${d.id}`, 'DELETE', enc(d.id), undefined, t('devices.removed', { name: d.name }))

async function rename(d: Device) {
  let value: string
  try {
    const out = await ElMessageBox.prompt(t('devices.renameBody'), t('devices.renameTitle'), {
      inputValue: d.name,
      inputPlaceholder: t('devices.renamePlaceholder'),
      inputValidator: (v: string) => (v.trim().length <= 40 && !/[\u0000-\u001f\u007f]/.test(v)) || t('devices.renameInvalid'),
      confirmButtonText: t('local.ok'),
      cancelButtonText: t('local.cancel'),
      appendTo: document.body,
    })
    value = out.value
  } catch {
    return
  }
  if (value.trim() === d.name) return
  await call(`rename-${d.id}`, 'PUT', enc(d.id), { name: value.trim() })
}

// ElTable rows are untyped (DefaultRow): the data are Device records
const dev = (row: unknown) => row as Device
const isOnline = (d: Device) => d.status === 'online'
const latency = (d: Device) => (isOnline(d) && d.rtt_ms != null && d.rtt_ms > 0 ? `${Math.round(d.rtt_ms)} ms` : '–')
</script>

<template>
  <GlassPanel :title="t('devices.title')" :tip="t('devices.tip')" :flush="true">
    <template #extra>
      <span class="mono rmc-count">{{ t('devices.count', { online: onlineCount, total: devices.length }) }}</span>
    </template>

    <div v-for="d in requests" :key="`ask-${d.id}`" class="rmc-request">
      <span class="rmc-request-dot" />
      <span class="rmc-request-text">
        {{ t('devices.requestText', { name: d.name }) }}
        <span class="mono rmc-request-id" :title="d.id">{{ shortId(d.id) }}</span>
      </span>
      <span class="rmc-request-actions">
        <ElButton
          size="small" type="primary" :disabled="!online" :loading="busy === `agree-${d.id}`" @click="agree(d)"
        >
          {{ t('devices.agree') }}
        </ElButton>
        <ElButton size="small" :disabled="!online" :loading="busy === `refuse-${d.id}`" @click="refuse(d)">
          {{ t('devices.refuse') }}
        </ElButton>
      </span>
    </div>

    <ElEmpty v-if="!devices.length" :image-size="56" :description="t('devices.empty')" />
    <ElTable v-else :data="devices" row-key="id" size="small">
      <ElTableColumn :label="t('devices.name')" min-width="220">
        <template #default="{ row }">
          <div class="rmc-dev">
            <span class="rmc-dev-dot" :class="{ on: isOnline(dev(row)) }" />
            <div class="rmc-dev-text">
              <div class="rmc-dev-name">
                <span class="rmc-ellipsis" :title="row.name">{{ row.name }}</span>
                <span v-if="row.listed === false" class="chip info">{{ t('devices.temporary') }}</span>
                <span v-if="row.asking === 'out'" class="chip warning">{{ t('devices.asking.out') }}</span>
              </div>
              <div class="mono rmc-dev-id" :title="row.id">{{ shortId(row.id) }}</div>
            </div>
          </div>
        </template>
      </ElTableColumn>
      <ElTableColumn :label="t('devices.status')" width="120">
        <template #default="{ row }">
          <span class="chip" :class="isOnline(dev(row)) ? 'success' : 'info'">
            {{ isOnline(dev(row)) ? t('devices.online') : row.status === 'offline' ? t('devices.offline') : row.status }}
          </span>
        </template>
      </ElTableColumn>
      <ElTableColumn :label="t('devices.rtt')" width="90" align="right">
        <template #default="{ row }">
          <span class="mono">{{ latency(dev(row)) }}</span>
        </template>
      </ElTableColumn>
      <ElTableColumn width="150">
        <template #header>
          <span class="rmc-th">{{ t('devices.myComputer') }}</span>
        </template>
        <template #default="{ row }">
          <ElTooltip v-if="row.listed !== false && row.my_computer != null" :content="t('devices.myComputerHelp')" placement="top">
            <ElSwitch
              :model-value="row.my_computer" size="small" :disabled="!online"
              :loading="busy === `mine-${row.id}`" @change="(v: string | number | boolean) => setMine(dev(row), !!v)"
            />
          </ElTooltip>
          <span v-else class="rmc-dim">–</span>
        </template>
      </ElTableColumn>
      <ElTableColumn :label="t('devices.actions')" width="180" align="right">
        <template #default="{ row }">
          <span class="rmc-actions">
            <template v-if="row.listed === false">
              <!-- an incoming request is answered in the banner above (Agree / Decline) -->
              <ElButton
                v-if="row.asking === 'in'" size="small" text type="primary" :disabled="!online"
                :loading="busy === `agree-${row.id}`" @click="agree(dev(row))"
              >
                {{ t('devices.agree') }}
              </ElButton>
              <ElButton
                v-else-if="row.asking !== 'out'" size="small" text type="primary" :disabled="!online"
                :loading="busy === `remember-${row.id}`" @click="remember(dev(row))"
              >
                {{ t('devices.remember') }}
              </ElButton>
              <ElButton
                v-else size="small" text :disabled="!online" :loading="busy === `cancel-${row.id}`"
                @click="cancelAsk(dev(row))"
              >
                {{ t('devices.cancelAsk') }}
              </ElButton>
            </template>
            <template v-else>
              <ElButton size="small" text :disabled="!online" :loading="busy === `rename-${row.id}`" @click="rename(dev(row))">
                {{ t('devices.rename') }}
              </ElButton>
              <ElPopconfirm
                :title="t('devices.removeConfirm', { name: row.name })" :confirm-button-text="t('devices.remove')"
                :cancel-button-text="t('local.cancel')" width="260" @confirm="remove(dev(row))"
              >
                <template #reference>
                  <ElButton size="small" text type="danger" :disabled="!online" :loading="busy === `remove-${row.id}`">
                    {{ t('devices.remove') }}
                  </ElButton>
                </template>
              </ElPopconfirm>
            </template>
          </span>
        </template>
      </ElTableColumn>
    </ElTable>
    <p v-if="devices.length && !online" class="rmc-foot">{{ t('devices.offlineNote') }}</p>
  </GlassPanel>
</template>

<style scoped>
.rmc-count {
  font-size: 12.5px;
  color: var(--ink-3);
}
.rmc-request {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 12px;
  margin: 10px 12px 4px;
  padding: 10px 12px;
  border-radius: 10px;
  border: 1px solid var(--note-edge);
  background: var(--note-bg);
  color: var(--note-ink);
  font-size: 13px;
}
.rmc-request-dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--warn);
  flex: none;
}
.rmc-request-text {
  flex: 1 1 240px;
  min-width: 0;
  overflow-wrap: anywhere;
}
.rmc-request-id {
  margin-left: 6px;
  font-size: 11.5px;
  opacity: 0.75;
}
.rmc-request-actions {
  display: flex;
  gap: 8px;
}
.rmc-request-actions .el-button + .el-button {
  margin-left: 0;
}
.rmc-dev {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
}
.rmc-dev-dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  flex: none;
  background: color-mix(in srgb, var(--ink-3) 45%, transparent);
}
.rmc-dev-dot.on {
  background: var(--ok);
  box-shadow: 0 0 0 3px color-mix(in srgb, var(--ok) 22%, transparent);
}
.rmc-dev-text {
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 1px;
}
.rmc-dev-name {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  color: var(--ink);
}
.rmc-dev-id {
  font-size: 11.5px;
  color: var(--ink-3);
}
.rmc-ellipsis {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  min-width: 0;
}
.rmc-th {
  white-space: nowrap;
}
.rmc-actions {
  display: inline-flex;
  gap: 2px;
}
.rmc-actions .el-button + .el-button {
  margin-left: 0;
}
.rmc-dim {
  color: var(--ink-3);
}
.rmc-foot {
  margin: 0;
  padding: 8px 14px 10px;
  font-size: 12.5px;
  color: var(--ink-3);
}
</style>
