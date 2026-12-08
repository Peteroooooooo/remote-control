// Exercise the shipped page with real Vue refs/vnodes, deferred REST responses and no browser or server.
// From web/: npm run build && node --test .tests/settings-save.test.mjs
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import vm from 'node:vm'
import * as Vue from 'vue'

const bundle = readFileSync(new URL('../../ui/plugin.js', import.meta.url), 'utf8')
const done = () => new Promise(resolve => setImmediate(resolve))
function snapshot(name, at, lan = true) {
  return { fetched_at: at, host: { ok: true }, exe: { path: 'rc' }, devices: [],
    node: name === null ? null : { id: 'peer', custom_name: name, codes: [], relays: [],
      settings: { lan, public: true, boot: true, lock: true, awake: true } } }
}
function* walk(node) {
  if (Array.isArray(node)) { for (const child of node) yield* walk(child); return }
  if (!node || typeof node !== 'object') return
  yield node
  if (Array.isArray(node.children)) yield* walk(node.children)
}
async function fixture() {
  const mounted = [], intervals = [], puts = [], deviceActions = [], errors = [], provided = new Map()
  let latest = snapshot('old', 100), page, clock = 100000
  const ui = Object.fromEntries(['GlassPanel', 'InfoTip', 'ElButton', 'ElSwitch', 'ElInput', 'ElEmpty', 'ElTable', 'ElTableColumn', 'ElPopconfirm', 'ElTooltip'].map(k => [k, { name: k }]))
  ui.ElMessage = { success() {}, error: e => errors.push(e) }
  const sdk = { vue: { ...Vue, provide: (k, v) => provided.set(k, v), inject: k => provided.get(k),
      onMounted: f => mounted.push(f), onUnmounted() {} }, ui,
    i18n: { useT: () => key => key }, errorText: e => e.message, register: def => { page = def.pages[0].component },
    request(method, path, body) {
      if (path.endsWith('/jobs')) return Promise.resolve({ jobs: [], python: null })
      if (method === 'GET' && path.endsWith('/status')) return Promise.resolve(latest)
      if (method === 'POST' && path.endsWith('/agree')) return new Promise(resolve => deviceActions.push(resolve))
      if (method === 'PUT' && path.endsWith('/config'))
        return new Promise((resolve, reject) => puts.push({ body: { ...body }, resolve, reject }))
      throw new Error('Unexpected request ' + method + ' ' + path)
    } }
  vm.runInNewContext(bundle, { RobotConsole: sdk, window: { RobotConsole: sdk }, document: { visibilityState: 'visible' },
    Date: class extends Date { static now() { return clock } }, setInterval: f => intervals.push(f), clearInterval() {} })
  const render = page.setup({}, { expose() {} }), cache = []
  mounted.forEach(f => f())
  await done()
  function fields() {
    const nodes = [...walk(render({}, cache))]
    const panel = nodes.find(n => n.props?.title === 'settings.title')
    if (!panel) return null
    const controls = [...walk(panel.children.default())]
    const input = controls.find(n => n.type === ui.ElInput).props
    const lan = controls.find(n => n.type === ui.ElSwitch).props
    const save = controls.find(n => n.type === ui.ElButton && n.props.type === 'primary').props
    return { input, lan, save }
  }
  function agree() {
    const child = [...walk(render({}, cache))].find(n => n.props?.onUpdated)
    const draw = child.type.setup(child.props, { expose() {}, emit: (_, ...args) => child.props.onUpdated(...args) })
    const agreeButton = [...walk(draw({}, []).children.default())].find(n => n.type === ui.ElButton)
    return agreeButton.props.onClick()
  }
  return { fields, puts, errors, agree, deviceActions, async poll(s) { latest = s; clock += 1000; intervals[0](); await done() } }
}

test('one pending PUT; poll still updates status; stale reply cannot replace newer server values or post-click edits', async () => {
  const { fields, poll, puts } = await fixture()
  fields().input['onUpdate:modelValue']('  sent  ')
  const sent = fields().save.onClick()
  const duplicate = fields().save.onClick()
  assert.equal(puts.length, 1)
  await duplicate
  assert.deepEqual(puts[0].body, { name: 'sent' })
  fields().input['onUpdate:modelValue']('old') // appears clean against the previous baseline
  await poll(snapshot('newest', 150, false))
  assert.equal(fields().input.modelValue, 'old')
  assert.equal(fields().save.loading, true)
  puts[0].resolve(snapshot('sent', 110)) // delayed by >30 s: not a server clock reset
  await sent
  assert.equal(fields().input.modelValue, 'old')
  assert.equal(fields().lan.modelValue, false)
  const again = fields().save.onClick()
  assert.deepEqual(puts[1].body, { name: 'old' })
  puts[1].resolve(snapshot('old', 160, false))
  await again
  assert.equal(fields().save.disabled, true)
})

test('successful response normalizes untouched name and keeps a later switch even across an offline response', async () => {
  const { fields, poll, puts } = await fixture()
  fields().input['onUpdate:modelValue']('  sent  ')
  const sent = fields().save.onClick()
  fields().lan['onUpdate:modelValue'](false)
  puts[0].resolve(snapshot(null, 110))
  await sent
  assert.equal(fields(), null)
  await poll(snapshot('sent', 115))
  assert.equal(fields().input.modelValue, 'sent')
  assert.equal(fields().lan.modelValue, false)
  const again = fields().save.onClick()
  assert.deepEqual(puts[1].body, { lan: false })
  puts[1].resolve(snapshot('sent', 120, false))
  await again
  assert.equal(fields().save.disabled, true)
})

test('rejected PUT preserves editable draft and retry sends its changed fields', async () => {
  const { fields, puts, errors } = await fixture()
  fields().input['onUpdate:modelValue']('sent')
  const sent = fields().save.onClick()
  fields().input['onUpdate:modelValue']('  later  ')
  puts[0].reject(new Error('offline'))
  await sent
  assert.deepEqual(errors, ['offline'])
  assert.equal(fields().input.modelValue, '  later  ')
  assert.equal(fields().save.loading, false)
  const again = fields().save.onClick()
  assert.deepEqual(puts[1].body, { name: 'later' })
  puts[1].resolve(snapshot('later', 110))
  await again
  assert.equal(fields().input.modelValue, 'later')
  assert.equal(fields().save.disabled, true)
})

test('a slow device action cannot rewind the clock after a newer settings save', async () => {
  const { fields, poll, puts, agree, deviceActions } = await fixture()
  const before = snapshot('old', 101)
  before.devices.push({ id: 'phone', name: 'Phone', asking: 'in' })
  await poll(before)
  const action = agree()
  await poll(snapshot('old', 145))
  fields().input['onUpdate:modelValue']('saved')
  const save = fields().save.onClick()
  puts[0].resolve(snapshot('saved', 152))
  await save
  deviceActions[0](snapshot('old', 103))
  await action
  assert.equal(fields().input.modelValue, 'saved')
  // A genuinely later request can still observe a restarted backend clock.
  await poll(snapshot('restarted', 30))
  assert.equal(fields().input.modelValue, 'restarted')
})

test('equal stamps: concurrent device response arriving after the PUT cannot clobber the committed form', async () => {
  const { fields, poll, agree, puts, deviceActions } = await fixture()
  const before = snapshot('old', 110)
  before.devices.push({ id: 'phone', name: 'Phone', asking: 'in' })
  await poll(before)
  fields().input['onUpdate:modelValue']('saved')
  const save = fields().save.onClick()
  const action = agree() // starts after PUT, in the same millisecond, but reads the old state
  puts[0].resolve(snapshot('saved', 110))
  await save
  deviceActions[0](before)
  await action
  assert.equal(fields().input.modelValue, 'saved')
  assert.equal(fields().save.disabled, true)
  await poll(snapshot('external', 110))
  assert.equal(fields().input.modelValue, 'external')
})
