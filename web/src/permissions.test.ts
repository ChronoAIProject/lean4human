import assert from 'node:assert/strict'
import test from 'node:test'
import { requestPermissions } from './permissions.ts'

const subject = 'user:管理'
const signal = new AbortController().signal
const policy = {
  organizationId: 'org-a', currentRole: 'admin', roles: ['admin', 'member', 'viewer'],
  revision: 2, subject, actions: [{ id: 'review', defaultRoles: ['admin'], roles: [], overridden: true }],
}

test('reads current effective roles and allows an empty rule to deny every role', async () => {
  const result = await requestPermissions(subject, signal, undefined, async (url, options) => {
    assert.equal(url, '/api/v1/admin/permissions')
    assert.equal(options?.method, 'GET')
    assert.equal(options?.credentials, 'same-origin')
    assert.equal(options?.cache, 'no-store')
    return Response.json(policy)
  })
  assert.deepEqual(result, policy)
})

test('writes an override or restores defaults for the observed revision and signed-in subject', async () => {
  for (const roles of [null, [], ['member']]) {
    const change = { organizationId: 'org-a', revision: 2, action: 'review', roles }
    const updated = { ...policy, revision: 3, actions: [
      { id: 'review', roles: roles ?? ['admin'], overridden: roles !== null, defaultRoles: ['admin'] },
    ] }
    const received = await requestPermissions(subject, signal, change, async (url, options) => {
      assert.equal(url, '/api/v1/admin/permissions')
      assert.equal(options?.method, 'PUT')
      assert.equal(new Headers(options?.headers).get('Content-Type'), 'application/json')
      assert.deepEqual(JSON.parse(String(options?.body)), { organizationId: 'org-a', revision: 2, action: 'review', roles, subject })
      return Response.json(updated)
    })
    assert.deepEqual(received, updated)
  }
})

test('consumes policy responses only for the signed-in subject and declared roles', async () => {
  await assert.rejects(requestPermissions(subject, signal, undefined,
    async () => Response.json({ ...policy, subject: 'other' })), /accountChanged/)
  await assert.rejects(requestPermissions(subject, signal, undefined,
    async () => Response.json({ ...policy, roles: ['viewer'] })), /unavailable/)
  await assert.rejects(requestPermissions(subject, signal, undefined,
    async () => Response.json({ ...policy, actions: [{ ...policy.actions[0], roles: ['other'] }] })), /unavailable/)
})

test('reports stale revisions, session changes and authorization failures for recovery', async () => {
  const cases = [
    [401, 'login_required', 'signInRequired'], [403, 'denied', 'denied'], [404, 'unconfigured', 'unconfigured'],
    [409, 'policy_conflict', 'conflict'], [409, 'account_changed', 'accountChanged'], [503, 'unavailable', 'saveFailed'],
  ] as const
  for (const [status, error, reason] of cases) {
    await assert.rejects(requestPermissions(subject, signal, { organizationId: 'org-a', revision: 2, action: 'review', roles: [] },
      async () => Response.json({ error }, { status })), { message: reason })
  }
})
