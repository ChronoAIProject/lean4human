import test from 'node:test'
import assert from 'node:assert/strict'
import { AssistantHost, z } from '@chronoai/nyx-assistant-sdk'
import { registerDiscussionTools } from './discussionTools.ts'

const threadId = 'a'.repeat(24), commentId = 'b'.repeat(24), cursor = 'c'.repeat(24)
const base = '/api/v1/threads', session = '/api/auth/nyxid/session'
const thread = base + '/' + threadId

function harness() {
  const calls: { path: string; method: string; subject: string | null; credentials?: RequestCredentials; body?: unknown }[] = []
  const previews: { subject: string; action: string; visibility: string; locale: string }[] = []
  const navigations: string[] = []
  const settings = { owner: 'user:one' as string | null, browser: 'user:one', path: '/zh/discussions', allow: true, updates: 0, afterRead: () => {}, afterPreview: () => {} }
  const host = new AssistantHost({ async turn() { throw Error('unexpected network turn') } })
  const remove = registerDiscussionTools(host, z, () => 'zh', () => settings.owner, {
    async request(path, init) {
      const subject = new Headers(init?.headers).get('X-Chrono-Expected-Subject')
      calls.push({ path: String(path), method: init?.method ?? 'GET', subject, credentials: init?.credentials,
        body: init?.body && JSON.parse(String(init.body)) })
      if (subject && decodeURIComponent(subject) !== settings.browser) return Response.json({ error: 'account_changed' }, { status: 409 })
      if (path === session) return Response.json({ enabled: true, user: { subject: settings.browser, name: 'User' } })
      if (init?.method === 'DELETE') return new Response(null, { status: 204 })
      if (path === '/api/v1/discussions/context') return Response.json({ actor: { subject: settings.browser }, organizations: [{ id: 'org1', name: 'Team', role: 'admin' }] })
      if (init?.method === 'GET') settings.afterRead()
      return Response.json(String(path).includes('/comments') ? { comment: { id: commentId } } : { thread: { id: threadId, title: 'Topic', visibility: 'internal', body: 'thread content' } })
    },
    async confirm(change, locale) { previews.push({ subject: change.subject, action: change.action, visibility: change.visibility, locale }); settings.afterPreview(); return settings.allow },
    changed() { settings.updates++ },
    navigate(href) { navigations.push(href) },
    currentPath() { return settings.path },
  })
  const snapshot = host.captureTools()
  const invoke = (name: string, args: unknown) => snapshot.invoke(name, args, new AbortController().signal)
  return { calls, previews, settings, snapshot, invoke, remove, navigations }
}

test('registered tools expose public pages without browser credentials, scoped reads and pagination bind the account', async () => {
  const { invoke, calls, snapshot, settings } = harness()
  assert.equal(snapshot.tools.length, 11)
  assert.equal(snapshot.context(), null)
  settings.owner = null
  assert.deepEqual(await invoke('list_discussion_spaces', {}), { ok: true, value: { spaces: ['public'] } })
  assert.equal((await invoke('list_threads', { space: 'public', before: cursor })).ok, true)
  assert.equal(calls[0].path, base + '?space=public&before=' + cursor)
  assert.equal(calls[0].credentials, 'omit')
  assert.equal(calls[0].subject, '')
  assert.equal((await invoke('read_thread', { threadId })).ok, true)
  assert.equal(calls.at(-1)?.credentials, 'omit')
  assert.equal((await invoke('list_threads', { space: 'personal' })).ok, false)
  assert.equal(calls.length, 2)
  settings.owner = 'user:one'
  const spaces = await invoke('list_discussion_spaces', { access: 'account' })
  assert.equal(spaces.ok && Object.hasOwn(spaces.value, 'organizations'), true)
  assert.equal((await invoke('list_threads', { space: 'organization', orgId: 'org1', before: cursor })).ok, true)
  assert.equal(calls.at(-2)?.path, base + '?space=organization&orgId=org1&before=' + cursor)
  assert.equal(calls.at(-2)?.subject, 'user%3Aone')
  assert.equal((await invoke('list_comments', { threadId, access: 'account', before: cursor })).ok, true)
  assert.equal(calls.at(-2)?.path, thread + '/comments?before=' + cursor)
  assert.equal((await invoke('read_thread', { threadId: '../me' })).ok, false)
})

test('navigation opens only a permitted, typed discussion destination in the visible page', async () => {
  const { invoke, settings, navigations } = harness()
  assert.equal((await invoke('show_discussion', { space: 'organization', orgId: 'org1' })).ok, true)
  assert.equal((await invoke('show_discussion', { threadId })).ok, true)
  settings.browser = 'different'
  assert.equal((await invoke('show_discussion', { threadId, access: 'account' })).ok, false)
  assert.equal((await invoke('show_discussion', { space: 'personal' })).ok, false)
  assert.equal((await invoke('show_discussion', { space: 'public', threadId })).ok, false)
  assert.deepEqual(navigations, ['/zh/discussions/organization/org1', '/zh/discussions/thread/' + threadId])
})

test('an explicit request can read the currently open thread with its access guard', async () => {
  const { invoke, settings, calls, snapshot } = harness()
  assert.equal((await invoke('read_thread', {})).ok, false)
  settings.path = '/zh/discussions/thread/' + threadId
  assert.equal(snapshot.context(), null)
  assert.equal((await invoke('read_thread', { access: 'account' })).ok, true)
  assert.equal(calls.at(-2)?.path, thread)
  assert.equal(calls.at(-2)?.subject, 'user%3Aone')
  settings.browser = ''
  assert.equal((await invoke('read_thread', { access: 'account' })).ok, false)
})

test('writes match the UI and send exact targets, audience and payload; deleting requires browser confirmation', async () => {
  const { invoke, calls, settings, previews } = harness()
  const expectedVisibility = 'internal'
  for (const [tool, args, method, path, body] of [
    ['create_thread', { ownerType: 'organization', orgId: 'org1', visibility: 'internal', title: 'Update', body: 'Initial' }, 'POST', base,
      { ownerType: 'organization', orgId: 'org1', visibility: 'internal', title: 'Update', body: 'Initial' }],
    ['edit_thread', { threadId, expectedVisibility, title: 'Edit' }, 'PATCH', thread, { expectedVisibility, title: 'Edit' }],
    ['create_comment', { threadId, expectedVisibility, body: 'Reply' }, 'POST', thread + '/comments', { expectedVisibility, body: 'Reply' }],
    ['edit_comment', { threadId, commentId, expectedVisibility, body: 'Edit reply' }, 'PATCH', thread + '/comments/' + commentId, { expectedVisibility, body: 'Edit reply' }],
    ['delete_comment', { threadId, commentId, expectedVisibility }, 'DELETE', thread + '/comments/' + commentId + '?expectedVisibility=internal', undefined],
    ['delete_thread', { threadId, expectedVisibility }, 'DELETE', thread + '?expectedVisibility=internal', undefined],
  ] as const) {
    if (method === 'DELETE') {
      settings.allow = false
      assert.equal((await invoke(tool, args)).ok, false)
      assert.equal(calls.at(-1)?.path, session)
      settings.allow = true
    }
    const result = await invoke(tool, args)
    assert.equal(result.ok, true)
    assert.equal(calls.at(-2)?.method, method)
    assert.equal(calls.at(-2)?.path, path)
    assert.equal(calls.at(-2)?.credentials, 'same-origin')
    assert.equal(calls.at(-2)?.subject, 'user%3Aone')
    assert.deepEqual(calls.at(-2)?.body, body)
    if (method === 'DELETE') {
      assert.equal(previews.at(-1)?.visibility, expectedVisibility)
      assert.equal(previews.at(-1)?.locale, 'zh')
    }
  }
  assert.equal(settings.updates, 6)
  assert.equal(previews.length, 4)
  assert.equal(calls.filter(call => call.method !== 'GET').length, 6)
})

test('a switch before confirmation prevents writes and a sign-out during a protected read suppresses private results', async () => {
  const { invoke, settings, calls, remove } = harness()
  settings.afterPreview = () => { settings.owner = 'other' }
  const write = await invoke('delete_thread', { threadId, expectedVisibility: 'internal' })
  assert.equal(write.ok ? '' : write.code, 'account_changed')
  assert.equal(calls.filter(call => call.method !== 'GET').length, 0)
  settings.owner = 'user:one'
  settings.afterRead = () => { settings.browser = '' }
  const read = await invoke('read_thread', { threadId, access: 'account' })
  assert.equal(read.ok ? '' : read.code, 'account_changed')
  assert.doesNotMatch(JSON.stringify(read), /thread content/)
  remove()
  const revoked = await invoke('read_thread', { threadId })
  assert.equal(revoked.ok ? '' : revoked.code, 'tool_unavailable')
})
