import assert from 'node:assert/strict'
import test from 'node:test'
import { authNotice, requestSession } from './account.ts'

const signedIn = { enabled: true, user: { subject: 'person-1', name: 'Ada' } }
const signedOut = { enabled: true, user: null }

test('the session endpoint supplies the account when sign-in is enabled', async () => {
  for (const state of [signedIn, { ...signedIn, user: { subject: 'person-1', name: null } }, signedOut, { enabled: false, user: null }]) {
    const result = await requestSession('session', undefined, async (url, init) => {
      assert.equal(url, '/api/auth/nyxid/session')
      assert.equal(init?.method, 'GET')
      assert.equal(init?.credentials, 'same-origin')
      assert.equal(init?.cache, 'no-store')
      return Response.json(state)
    })
    assert.deepEqual(result, state)
  }
})

test('logout posts to the same-origin API and checks that the session ended', async () => {
  const result = await requestSession('logout', undefined, async (url, init) => {
    assert.equal(url, '/api/auth/nyxid/logout')
    assert.equal(init?.method, 'POST')
    assert.equal(init?.credentials, 'same-origin')
    assert.equal(init?.body, undefined)
    return Response.json(signedOut)
  })
  assert.deepEqual(result, signedOut)
  await assert.rejects(requestSession('logout', undefined, async () => Response.json(signedIn)))
})

test('unavailable or malformed responses never appear as signed out', async () => {
  for (const payload of [null, {}, { enabled: false, user: signedIn.user }, { enabled: true, user: {} }]) {
    await assert.rejects(requestSession('session', undefined, async () => Response.json(payload)))
  }
  await assert.rejects(requestSession('session', undefined, async () => new Response(null, { status: 503 })), /503/)
})

test('only fixed provider outcomes reach the browser message', () => {
  for (const code of ['cancelled', 'unavailable', 'failed']) assert.equal(authNotice(code), code)
  for (const marker of [null, 'anything from a query', 'constructor']) assert.equal(authNotice(marker), '')
})

test('assistant account calls bind the request to the verified subject', async () => {
  for (const action of ['session', 'logout'] as const) {
    await requestSession(action, undefined, async (_, init) => {
      assert.equal(new Headers(init?.headers).get('X-Chrono-Expected-Subject'), 'Ada%2F%E7%94%B2')
      return Response.json(signedOut)
    }, 'Ada/甲')
  }
})
