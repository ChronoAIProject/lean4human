import test from 'node:test'
import assert from 'node:assert/strict'
import { draftIdentifierPreview, parseSubjects, publishingApi, PublishingError } from './publishing.ts'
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
const problemId = 'L4H-20261202-120102-ABCD-Displacement'
const draft: Problem = { id: 'abc123', revision: 4, publishedRevision: null, problemId: null, stage: 'draft', title: content.title, content, provisioning: null, repository: null }

test('publishing uses the saved revision only and binds the browser subject', async () => {
  const signal = new AbortController().signal
  const queued = { ...draft, stage: 'queued', publishedRevision: 4, problemId }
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

test('a rejected Lean input carries the checker diagnostic as exact text', async () => {
  const diagnostic = 'Target.lean:4:9: error: unexpected term\n  found <term> & expected Prop'
  const api = publishingApi('admin', async () =>
    Response.json({ error: 'invalid_lean_target', diagnostic }, { status: 400 }))

  await assert.rejects(api.publish(new AbortController().signal, draft), error =>
    error instanceof PublishingError && error.status === 400 && error.code === 'invalid_lean_target' &&
    error.diagnostic === diagnostic && error.publication === undefined)
})

test('publishing ignores non-text Lean diagnostics and diagnostics on other errors', async () => {
  const errors = [
    { error: 'invalid_lean_target', diagnostic: { message: 'Lean error' }, status: 400 },
    { error: 'invalid_lean_target', diagnostic: 'Server error', status: 500 },
    { error: 'invalid_problem_input', diagnostic: 'Unexpected detail', status: 400 },
  ]
  const signal = new AbortController().signal
  for (const { error: code, diagnostic, status } of errors) {
    const api = publishingApi('admin', async () => Response.json({ error: code, diagnostic }, { status }))
    await assert.rejects(api.publish(signal, draft), error =>
      error instanceof PublishingError && error.status === status && error.code === code && error.diagnostic === undefined)
  }
})

test('recovering an identified publication sends its internal ID without an editor revision', async () => {
  const signal = new AbortController().signal
  const failed = { ...draft, stage: 'failed', publishedRevision: 2, problemId }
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
  const saved = { ...draft, stage: 'queued', problemId, publishedRevision: 4 }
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
    error.code === 'provisioning_unavailable' && error.publication?.problemId === saved.problemId)
})

test('draft and published edits send the correct fields and surface stale revisions', async () => {
  const signal = new AbortController().signal
  const edited = { ...content, statementSlug: 'UniformDisplacement-Is-Additive', translations: { zh: { title: '位移' } } }
  const calls: { path: string; method?: string; body: unknown }[] = []
  const api = publishingApi('admin', async (path, options) => {
    calls.push({ path: String(path), method: options?.method, body: JSON.parse(String(options?.body)) })
    return Response.json({ error: 'problem_revision_conflict' }, { status: 409 })
  })
  for (const current of [undefined, draft, { ...draft, stage: 'ready' as const, problemId }]) {
    await assert.rejects(api.save(signal, edited, current), error =>
      error instanceof PublishingError && error.status === 409 && error.code === 'problem_revision_conflict')
  }
  assert.deepEqual(calls, [
    { path: '/api/v1/admin/problems', method: 'POST', body: edited },
    { path: '/api/v1/admin/problems/abc123', method: 'PUT', body: { revision: 4, content: edited } },
    {
      path: '/api/v1/admin/problems/abc123/metadata', method: 'PATCH',
      body: { revision: 4, title: content.title, translations: edited.translations, subjects: content.subjects, references: content.references },
    },
  ])
  assert.deepEqual(parseSubjects(' Physics \r\n\n数学\n'), ['Physics', '数学'])
})

test('preview uses the draft ObjectId UTC timestamp and reserves the full suffix length', () => {
  const id = '6b1047b5001234567890abcd'
  const preview = (title: string, statementSlug?: string) => draftIdentifierPreview({ title, statementSlug }, id)
  assert.equal(preview('Additive displacement!').candidate, 'L4H-20261202-163045-ABCD-AdditiveDisplacement')
  assert.equal(draftIdentifierPreview({ title: 'A proposition' }).candidate, null)
  assert.equal(preview('加法 n').valid, false)
  assert.equal(preview('Title', '12-34').valid, false)
  assert.equal(preview('Title', 'A--B').valid, false)
  assert.equal(preview('Title', 'A\n').valid, false)
  const longest = preview('Title', 'a'.repeat(63))
  assert.equal(longest.remaining, 0)
  assert.equal(longest.candidate?.replace('ABCD', '01234567890AABCD').length, 100)
  assert.equal(preview('Title', 'a'.repeat(64)).valid, false)
})
