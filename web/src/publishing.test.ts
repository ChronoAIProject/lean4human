import test from 'node:test'
import assert from 'node:assert/strict'
import { parseSubjects, publishingApi, PublishingError } from './publishing.ts'
import type { Problem, ProblemContent } from './publishing.ts'

const content: ProblemContent = {
  title: 'Additive displacement',
  statement: 'Uniform displacement is additive.',
  source: 'Original formulation.',
  assumptions: 'Fixed velocity',
  leanStatement: 'theorem displacement : True := by\n  trivial',
  leanInputKind: 'file',
  subjects: ['Physics', 'Mathematics'],
  references: [{ citation: 'arXiv:2401.12345v2', locator: 'Theorem 2' }],
}
const draft: Problem = { id: 'abc123', revision: 4, publishedRevision: null, number: null, stage: 'draft', title: content.title, content, provisioning: null, repository: null }

test('publishing uses the saved revision only and binds the browser subject', async () => {
  const signal = new AbortController().signal
  const queued = { ...draft, stage: 'queued', publishedRevision: 4, number: 'L4H-1000000' }
  const api = publishingApi('test/subject', async (path, options) => {
    assert.equal(path, '/api/v1/admin/problems/abc123/publish')
    assert.equal(options?.method, 'POST')
    assert.equal(options.credentials, 'same-origin')
    assert.equal(options.signal, signal)
    assert.equal(new Headers(options.headers).get('x-chrono-expected-subject'), 'test%2Fsubject')
    assert.deepEqual(JSON.parse(String(options.body)), { revision: 4 })
    return Response.json(queued)
  })
  assert.deepEqual(await api.publish(signal, draft), queued)
})

test('recovering a numbered publication sends its internal ID without an editor revision', async () => {
  const signal = new AbortController().signal
  const failed = { ...draft, stage: 'failed', publishedRevision: 2, number: 'L4H-1000000' }
  const api = publishingApi('admin', async (path, options) => {
    assert.equal(path, '/api/v1/admin/problems/abc123/recover')
    assert.equal(options?.method, 'POST')
    assert.equal(options?.body, undefined)
    assert.equal(new Headers(options?.headers).get('x-chrono-expected-subject'), 'admin')
    return Response.json(failed)
  })
  assert.deepEqual(await api.recover(signal, draft.id), failed)
})

test('recover keeps the saved publication on a partial response', async () => {
  const saved = { ...draft, stage: 'queued', number: 'L4H-000001', publishedRevision: 4 }
  const signal = new AbortController().signal
  const api = publishingApi('admin', async (path, options) => {
    assert.equal(path, '/api/v1/admin/problems/abc123/recover')
    assert.equal(options?.method, 'POST')
    assert.equal(options.credentials, 'same-origin')
    assert.equal(options.body, undefined)
    assert.equal(options.signal, signal)
    assert.equal(new Headers(options.headers).get('X-Chrono-Expected-Subject'), 'admin')
    return Response.json({ ...saved, error: 'provisioning_unavailable' }, { status: 503 })
  })
  await assert.rejects(api.recover(signal, draft.id), error =>
    error instanceof PublishingError &&
    error.code === 'provisioning_unavailable' && error.publication?.number === saved.number)
})

test('draft and published edits send the correct fields and surface stale revisions', async () => {
  const signal = new AbortController().signal
  const calls: { path: string; method?: string; body: unknown }[] = []
  const api = publishingApi('admin', async (path, options) => {
    calls.push({ path: String(path), method: options?.method, body: JSON.parse(String(options?.body)) })
    return Response.json({ error: 'problem_revision_conflict' }, { status: 409 })
  })
  for (const current of [undefined, draft, { ...draft, stage: 'ready' as const }]) {
    await assert.rejects(api.save(signal, content, current), error =>
      error instanceof PublishingError && error.status === 409 && error.code === 'problem_revision_conflict')
  }
  assert.deepEqual(calls, [
    { path: '/api/v1/admin/problems', method: 'POST', body: content },
    { path: '/api/v1/admin/problems/abc123', method: 'PUT', body: { revision: 4, content } },
    {
      path: '/api/v1/admin/problems/abc123/metadata', method: 'PATCH',
      body: { revision: 4, title: content.title, subjects: content.subjects, references: content.references },
    },
  ])
  assert.deepEqual(parseSubjects(' Physics \r\n\n数学\n'), ['Physics', '数学'])
})
