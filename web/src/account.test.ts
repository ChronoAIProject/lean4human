import assert from 'node:assert/strict'
import test from 'node:test'
import { authNotice, githubNotice, requestGitHubAccount, requestSession } from './account.ts'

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

test('GitHub linking and unlinking use the current subject and same-origin API', async () => {
  const urls = { status: '/api/auth/github/identity', start: '/api/auth/github/start?lang=zh', unlink: '/api/auth/github/identity' }
  const methods = { status: 'GET', start: 'POST', unlink: 'DELETE' }
  const status = { enabled: true, identity: { githubId: '9007199254740993', login: 'ada' } }
  const authorizeUrl = 'https://github.com/login/oauth/authorize?state=fixture'
  const requestFor = (action: keyof typeof urls): typeof fetch => async (url, init) => {
    assert.equal(url, urls[action])
    assert.equal(init?.method, methods[action])
    assert.equal(init?.credentials, 'same-origin')
    assert.equal(init?.cache, 'no-store')
    assert.equal(new Headers(init?.headers).get('X-Chrono-Expected-Subject'), 'Ada%2F%E7%94%B2')
    if (action === 'status') return Response.json(status)
    if (action === 'start') return Response.json({ authorizeUrl })
    return new Response(null, { status: 204 })
  }
  assert.deepEqual(await requestGitHubAccount('status', 'Ada/甲', { request: requestFor('status') }), status)
  assert.equal(await requestGitHubAccount('start', 'Ada/甲', { locale: 'zh', request: requestFor('start') }), authorizeUrl)
  assert.equal(await requestGitHubAccount('unlink', 'Ada/甲', { request: requestFor('unlink') }), undefined)
})

test('the GitHub account client accepts only confirmed status and GitHub authorization redirects', async () => {
  assert.equal(githubNotice('conflict'), 'githubConflict')
  assert.equal(githubNotice('arbitrary message'), '')
  await assert.rejects(requestGitHubAccount('status', 'ada', {
    request: async () => Response.json({ enabled: true, identity: { githubId: 123, login: 'ada' } }),
  }))
  await assert.rejects(requestGitHubAccount('unlink', 'ada', {
    request: async () => Response.json({}),
  }))
  await assert.rejects(requestGitHubAccount('start', 'ada', {
    request: async () => Response.json({ authorizeUrl: 'https://outside.example/login/oauth/authorize' }),
  }))
})
