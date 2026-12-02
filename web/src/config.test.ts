import assert from 'node:assert/strict'
import { test } from 'node:test'
import { configFile, isAppConfig, storedDraft } from './config.ts'
import type { AppConfig } from './config.ts'

const base: AppConfig = { name: 'Fixture', layout: 'workspace', theme: 'nyx' }
const draft: AppConfig = { name: 'Studio', layout: 'gallery', theme: 'cma' }

test('all supported layout and palette pairs survive export', () => {
  for (const layout of ['workspace', 'gallery', 'focus', 'corporate'] as const) {
    for (const theme of ['nyx', 'cma', 'chronoai'] as const) {
      const chosen = { ...base, layout, theme }
      assert.ok(isAppConfig(chosen))
      assert.deepEqual(JSON.parse(configFile(chosen)), chosen)
    }
  }
})

test('draft is scoped to the deployed defaults', () => {
  const raw = JSON.stringify({ base, draft })
  assert.deepEqual(storedDraft(raw, base), draft)
  assert.deepEqual(storedDraft(raw, draft), draft)
  assert.deepEqual(storedDraft(raw, { ...base, layout: 'focus' }), { ...base, layout: 'focus' })
  for (const broken of [null, '{', 'null', JSON.stringify({ base, draft: { ...draft, theme: 'constructor' } })]) {
    assert.deepEqual(storedDraft(broken, base), base)
  }
})

test('config validation respects Unicode names and known options', () => {
  assert.ok(isAppConfig({ ...base, name: '🌙'.repeat(80) }))
  for (const name of ['', '  ', ' tab ', 'tab\tstop', '🌙'.repeat(81)]) {
    assert.equal(isAppConfig({ ...base, name }), false)
  }
  assert.equal(isAppConfig({ ...base, layout: 'toString' }), false)
  assert.equal(isAppConfig({ ...base, theme: 'light' }), false)
})

test('site feature flags are validated and excluded from appearance exports', () => {
  const enabled = { ...base, assistant: true }
  assert.ok(isAppConfig(enabled))
  assert.equal(isAppConfig({ ...base, assistant: 'true' }), false)
  assert.deepEqual(JSON.parse(configFile(enabled)), base)
})

test('deployment service access stays out of appearance exports and rejects invalid catalog links', () => {
  const published = { ...base, agentService: { id: 'registered-id', catalogSlug: 'studio' } }
  assert.ok(isAppConfig(published))
  assert.deepEqual(JSON.parse(configFile(published)), base)
  assert.ok(isAppConfig({ ...base, agentService: { id: 'custom-connection' } }))
  for (const agentService of [null, {}, { id: '' }, { id: 'ok', catalogSlug: '../keys' }]) {
    assert.equal(isAppConfig({ ...base, agentService }), false)
  }
})
