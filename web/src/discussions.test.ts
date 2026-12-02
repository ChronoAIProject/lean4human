import test from 'node:test'
import assert from 'node:assert/strict'
import { destination, feedHref, feedPath, threadHref, canPost, canPublish, overLimit, limits, discussionRequest, DiscussionError, errorKey, appendPage } from './discussions.ts'
import type { DiscussionContext } from './discussions.ts'
import { languageLocation, resolveRoute } from './locale.ts'

test('feed and thread links remain scoped when switching languages or sharing', () => {
  const href = threadHref('en', 'thread-123')
  const url = new URL(href, 'https://app.test')
  assert.equal(resolveRoute(url, null).page, 'discussions')
  assert.equal(languageLocation(url, 'zh'), '/zh/discussions/thread/thread-123')
  assert.deepEqual(destination(href, 'en'), { threadId: 'thread-123' })
  const feed = { space: 'organization' as const, orgId: 'org:a' }
  assert.deepEqual(destination(feedHref('zh', feed), 'zh'), feed)
  assert.equal(feedPath(feed), '/api/v1/threads?space=organization&orgId=org%3Aa')
  for (const bad of ['/en/discussions/thread', '/en/discussions/thread/a%2Fb', '/en/discussions/thread/%', '/en/discussions/thread/..']) {
    assert.deepEqual(destination(bad, 'en'), { invalid: true })
  }
})

test('only eligible owners can create threads; pagination merges duplicate IDs', () => {
  const context: DiscussionContext = { actor: { subject: 'me', name: null, kind:'browser' }, organizations: [
    { id: 'a', name: 'A', role: 'admin' }, { id: 'm', name: 'M', role:'member' }, { id:'v', name:'V', role:'viewer' },
  ], organizationsUnavailable: false }
  assert.equal(canPost(null, { space:'public' }), false)
  assert.equal(canPost(context, { space:'personal' }), true)
  for (const [id, expected] of [['a',true],['m',true],['v',false],['other',false]] as const) {
    assert.equal(canPost(context,{ space:'organization', orgId:id }), expected)
  }
  assert.equal(canPublish(context,{ space:'organization', orgId:'a' }), true)
  assert.equal(canPublish(context,{ space:'organization', orgId:'m' }), false)
  const proxy: DiscussionContext = { ...context, actor: { subject: 'me', name: null, kind: 'proxy' } }
  assert.equal(canPost(proxy, { space: 'personal' }), false)
  assert.equal(canPublish(proxy, { space: 'organization', orgId: 'a' }), false)
  assert.deepEqual(appendPage([{ id:'a' }], [{ id:'a' },{ id:'b' }]), [{ id:'a' },{ id:'b' }])
})

test('mutations use browser cookies, distinguish organization recovery, and accept an empty deletion response', async () => {
  const send = async (url: RequestInfo|URL, init?: RequestInit) => {
    assert.equal(url, '/api/v1/threads/t/comments')
    assert.equal(init?.method, 'POST')
    assert.equal(init?.credentials, 'same-origin')
    assert.deepEqual(JSON.parse(String(init?.body)), { body:'reply', expectedVisibility:'public' })
    return Response.json({ comment:{id:'c'} }, { status:201 })
  }
  assert.deepEqual(await discussionRequest('/api/v1/threads/t/comments','POST',{body:'reply',expectedVisibility:'public'},undefined,send), { comment:{id:'c'} })
  assert.equal(await discussionRequest('/api/v1/threads/t','DELETE',undefined,undefined,async()=>new Response(null,{status:204})),undefined)
  assert.equal(errorKey(new DiscussionError(401,'organization_sign_in_required')), 'orgLogin')
  assert.equal(errorKey(new DiscussionError(404,'')), 'notFound')
})

test('composer limits and privacy conflict match the API', () => {
  assert.equal(overLimit('🌙'.repeat(160),limits.title), false)
  assert.equal(overLimit('🌙'.repeat(161),limits.title), true)
  assert.equal(overLimit('文'.repeat(2001),limits.comment), true)
  assert.equal(errorKey(new DiscussionError(409,'visibility_conflict')), 'visibilityConflict')
  assert.equal(errorKey(new DiscussionError(409,'thread_full')), 'threadFull')
})
