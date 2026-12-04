import test from 'node:test'
import assert from 'node:assert/strict'
import { keyIntersection, requestAgentKeys } from './agentKeys.ts'

const subject = '个人/A'
const scope = { scope: 'organization' as const, organizationId: 'a/b' }
const signal = new AbortController().signal
const actions = ['read', 'write']
const key = { id: 'key-a', name: 'Key A', ownerType: 'organization', ownerId: 'a/b', ownerActions: null, siteActions: ['read'], revision: 2 }
const page = { subject, ...scope, organizations: [], organizationsUnavailable: false, canManageSite: false, actions, keys: [key], nextCursor: null }

test('owner and site choices narrow registered actions independently, including empty and inherited limits', () => {
  for (const [ownerActions, siteActions, expected] of [
    [null, null, actions], [null, ['read'], ['read']], [['write'], null, ['write']],
    [['read'], ['write'], []], [[], null, []], [null, [], []],
  ] as const) {
    assert.deepEqual(keyIntersection(actions, {
      ownerActions: ownerActions && [...ownerActions], siteActions: siteActions && [...siteActions],
    }), expected)
  }
})

test('read is bound to the account, organization and pagination cursor', async () => {
  const result = await requestAgentKeys(subject, scope, signal, 'next key', undefined, async (url, init) => {
    assert.equal(url, '/api/v1/account/agent-keys?scope=organization&organizationId=a%2Fb&after=next+key')
    assert.equal(init?.method, 'GET')
    assert.equal(init?.credentials, 'same-origin')
    assert.equal(init?.cache, 'no-store')
    assert.equal(new Headers(init?.headers).get('X-Chrono-Expected-Subject'), encodeURIComponent(subject))
    return Response.json(page)
  })
  assert.deepEqual(result.keys, [key])
})

test('write carries the revision and only the editable layer, preserving null and empty selections', async () => {
  for (const actions of [null, [], ['read']]) {
    const edit = { keyId: key.id, revision: key.revision, actions }
    await requestAgentKeys(subject, scope, signal, null, edit, async (url, init) => {
      assert.equal(url, '/api/v1/account/agent-keys')
      assert.equal(init?.method, 'PUT')
      assert.deepEqual(JSON.parse(String(init?.body)), { ...scope, ...edit, subject })
      return Response.json({ ...page, keys: [{ ...key, ownerActions: actions, revision: 3 }] })
    })
  }
})

test('a response from a different account, owner or scope cannot populate the editor', async () => {
  for (const changed of [{ subject: 'else' }, { scope: 'site' }, { keys: [{ ...key, ownerId: 'else' }] },
    { keys: [{ ...key, siteActions: undefined }] }]) {
    await assert.rejects(requestAgentKeys(subject, scope, signal, null, undefined, async () => Response.json({ ...page, ...changed })))
  }
  for (const [status, code, message] of [[409, 'policy_conflict', 'conflict'], [409, 'account_changed', 'accountChanged'], [403, '', 'denied']] as const) {
    await assert.rejects(requestAgentKeys(subject, scope, signal, null, undefined,
      async () => Response.json({ error: code }, { status })), { message })
  }
})
