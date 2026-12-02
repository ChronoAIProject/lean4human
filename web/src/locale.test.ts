import test from 'node:test'
import assert from 'node:assert/strict'
import { docPath, languageLocation, localized, pageHash, resolveRoute } from './locale.ts'
import { addSubjectFilter, browseProblems, catalogHash, maxSubjectBytes, problemHash, problemRoute, readProblem, statusFilters } from './problems.ts'
import type { ProblemDetail } from './problems.ts'
import { compileGuide } from './guideMarkdown.ts'

test('the first visit uses English and a returning visit uses the saved language', () => {
  assert.equal(resolveRoute(new URL('https://app.test/'), null).locale, 'en')
  assert.equal(resolveRoute(new URL('https://app.test/'), 'zh').locale, 'zh')
  assert.equal(resolveRoute(new URL('https://app.test/'), 'other').locale, 'en')
})

test('an explicit deep link takes precedence over saved language', () => {
  assert.deepEqual(resolveRoute(new URL('https://app.test/en/#identity'), 'zh'), { locale: 'en', page: 'identity' })
  assert.deepEqual(resolveRoute(new URL('https://app.test/zh#settings'), 'en'), { locale: 'zh', page: 'studio' })
})

test('localizing a legacy OAuth return preserves the status, query parameters and account destination', () => {
  const url = new URL('https://app.test/?auth=cancelled&source=a%2Fb#account')
  const { locale, page } = resolveRoute(url, 'zh')
  assert.equal(page, 'account')
  assert.equal(languageLocation(url, locale), '/zh/?auth=cancelled&source=a%2Fb#account')
  url.search = ''
  assert.equal(languageLocation(url, 'en'), '/en/#account')
})

test('switching language round-trips each portal page', () => {
  assert.equal(resolveRoute(new URL('https://app.test/zh/#publishing'), 'en').page, 'publishing')
  for (const hash of ['', '#studio', '#settings', '#account', '#publishing', '#discussions/thread/123', '#identity', '#developers',
    '#developers/quickstart', '#developers/identity', '#developers/architecture', '#developers/deployment']) {
    const original = new URL('https://app.test/en/' + hash)
    const translated = new URL(languageLocation(original, 'zh'), original)
    assert.equal(translated.pathname, '/zh/')
    assert.equal(resolveRoute(original, 'zh').page, resolveRoute(translated, 'en').page)
    assert.equal(languageLocation(translated, 'en'), original.pathname + original.hash)
  }
})

test('developer center routes share the canonical topic hashes and keep the identity alias', () => {
  const hub = new URL('https://app.test/zh/#developers')
  assert.deepEqual(resolveRoute(hub, 'en'), { locale: 'zh', page: 'developers' })
  for (const topic of ['quickstart', 'identity', 'architecture', 'deployment'] as const) {
    assert.equal(pageHash(topic), '#developers/' + topic)
    assert.deepEqual(resolveRoute(new URL(pageHash(topic), hub), 'en'), { locale: 'zh', page: topic })
  }
  assert.deepEqual(resolveRoute(new URL('#identity', hub), 'en'), { locale: 'zh', page: 'identity' })
})

test('guide compilation preserves app actions and links to the correct repository anchors', () => {
  const source = 'https://github.com/example/custom-template'
  const html = compileGuide([
    '[Identity](./identity.zh.md)',
    '[Architecture](../docs/architecture.md)',
    '[Deployment](deployment.md)',
    '[Section of Identity](identity.zh.md#browser-setup)',
    '[OAuth](../api/oauth.zh.md#client)',
    '[Local section](#verify)',
    '[Studio](/#studio)',
    '[OpenAPI](/api/openapi.json)',
    '[External](https://example.com/docs#task)',
    '[English](quickstart.md)',
  ].join('\n\n'), 'quickstart.zh.md', source)
  for (const href of ['#developers/identity', '#developers/architecture', '#developers/deployment',
    source + '/blob/HEAD/docs/identity.zh.md#browser-setup', source + '/blob/HEAD/api/oauth.zh.md#client',
    source + '/blob/HEAD/docs/quickstart.zh.md#verify', '#studio', '/api/openapi.json', 'https://example.com/docs#task',
    '/en/#developers/quickstart']) {
    assert.ok(html.includes('href="' + href + '"'), href)
  }
})

test('a third registered language uses the same navigation, catalog and documentation rules', () => {
  const languages = { defaultLocale: 'en', locales: [{ code: 'en', label: 'English' }, { code: 'pt-BR', label: 'Português' }] }
  const url = new URL('https://app.test/pt-BR/#identity')
  assert.equal(resolveRoute(url, null, languages).locale, 'pt-BR')
  assert.equal(resolveRoute(new URL('https://app.test/'), 'pt-BR', languages).locale, 'pt-BR')
  assert.equal(resolveRoute(new URL('https://app.test/en/#identity'), 'pt-BR', languages).locale, 'en')
  assert.equal(localized({ en: 'guide', 'pt-BR': 'guia' }, 'pt-BR'), 'guia')
  assert.equal(localized({ en: 'guide' }, 'pt-BR'), 'guide')
  assert.equal(docPath('api/README.md', 'pt-BR'), 'api/README.pt-BR.md')
  assert.equal(docPath('api/README.md', 'en'), 'api/README.md')
})

test('the catalog is the default and a canonical problem link survives a locale switch', () => {
  const root = new URL('https://app.test/')
  assert.deepEqual(resolveRoute(root, null), { locale: 'en', page: 'problems' })
  const problemId = 'L4H-20261202-120102-ABCD-EveryEvenIntegerAboveTwo'
  const detail = new URL('/en/' + problemHash(problemId), root)
  const translated = new URL(languageLocation(detail, 'zh'), detail)
  assert.deepEqual(resolveRoute(translated, 'en'), { locale: 'zh', page: 'problems' })
  assert.equal(problemRoute(translated.hash).identifier, problemId)
  for (const oldId of ['1', 'L4H-000001', '9007199254740993']) {
    assert.equal(problemRoute('#problems/' + oldId).identifier, undefined)
    assert.equal(problemRoute('#problems?before=' + oldId).filters.before, undefined)
    assert.equal(problemRoute('#problems?after=' + oldId).filters.after, undefined)
  }
})

test('both catalog entry points expose the same status filters and default to open problems', () => {
  assert.deepEqual(statusFilters, ['unproved', 'proved', 'disproved', 'all'])
  for (const [locale, other] of [['en', 'zh'], ['zh', 'en']] as const) {
    const entry = new URL(`https://app.test/${locale}/`)
    assert.deepEqual(resolveRoute(entry, other), { locale, page: 'problems' })
    const initial = problemRoute(entry.hash).filters
    assert.equal(initial.status, 'unproved')
    for (const status of statusFilters) {
      const hash = catalogHash({ ...initial, status })
      assert.equal(hash, status === 'unproved' ? '#problems' : `#problems?status=${status}`)
      const link = new URL(hash, entry)
      const translated = new URL(languageLocation(link, other), link)
      assert.deepEqual(resolveRoute(translated, locale), { locale: other, page: 'problems' })
      assert.deepEqual(problemRoute(translated.hash).filters, { ...initial, status })
    }
  }
  assert.equal(problemRoute('#problems?status=conflicting').filters.status, 'unproved')
})

const problem: ProblemDetail = {
  problemId: 'L4H-20261202-120102-ABCD-TwoIsEven',
  title: 'Two is even', status: 'unproved', subjects: ['Arithmetic'],
  statement: 'Two is even.', source: '', assumptions: '', leanStatement: 'Even (2 : Nat)', references: [],
  repository: {
    id: '42', url: 'https://github.com/example/two-is-even',
    sourceUrl: 'https://github.com/example/two-is-even/blob/main/Statement.lean',
    proofUrl: 'https://github.com/example/two-is-even/blob/main/Proof.lean',
  },
  target: { id: 'two-is-even', digest: 'a'.repeat(64), baselineSha: 'b'.repeat(40), sourcePath: 'Statement.lean', proofPath: 'Proof.lean' },
  proofs: [], nextProofBefore: null, disproofs: [], nextDisproofBefore: null,
}

test('catalog list and detail accept the initial status and both terminal outcomes', async () => {
  const signal = new AbortController().signal
  for (const status of ['unproved', 'proved', 'disproved'] as const) {
    const detail = { ...problem, status }
    const summary = { problemId: detail.problemId, title: detail.title, subjects: detail.subjects, status }
    const page = { problems: [summary], nextBefore: null, previousAfter: null }
    const filters = problemRoute(catalogHash({ status, q: '', subjects: [] })).filters
    assert.deepEqual(await browseProblems(filters, signal, async () => Response.json(page)), page)
    assert.deepEqual(await readProblem(detail.problemId, signal, undefined, async () => Response.json(detail)), detail)
  }
})

test('catalog list and detail reject unsupported verdicts before rendering', async () => {
  const signal = new AbortController().signal
  const filters = problemRoute('#problems?status=all').filters
  const summary = { problemId: problem.problemId, title: problem.title, subjects: problem.subjects, status: problem.status }
  for (const status of ['conflicting', 'all', undefined]) {
    const page = { problems: [summary, { ...summary, status }], nextBefore: null, previousAfter: null }
    await assert.rejects(browseProblems(filters, signal, async () => Response.json(page)), /unsupported proof status/)
    await assert.rejects(readProblem(problem.problemId, signal, undefined,
      async () => Response.json({ ...problem, status })), /unsupported proof status/)
  }
})

test('canonical problem links and page cursors preserve the exact long identifier', () => {
  const identifier = 'L4H-20261202-120102-ABCD-EveryEvenIntegerAboveTwo'
  assert.equal(problemRoute(problemHash(identifier)).identifier, identifier)
  const hash = catalogHash({ status: 'disproved', q: '', subjects: [], before: identifier })
  assert.deepEqual(problemRoute(hash).filters, { status: 'disproved', q: '', subjects: [], before: identifier, after: undefined })
  assert.equal(problemRoute(problemHash(identifier.toLowerCase())).identifier, undefined)
  assert.equal(problemRoute(problemHash(identifier.replace('20261202', '20260230'))).identifier, undefined)
  assert.equal(problemRoute(problemHash(identifier.replace('120102', '240102'))).identifier, undefined)
  assert.equal(problemRoute(problemHash(identifier.replace('EveryEvenIntegerAboveTwo', '123'))).identifier, undefined)
  for (const size of [4, 6, 8, 10, 12, 14, 16]) {
    const extended = identifier.replace('ABCD', 'A'.repeat(size))
    assert.equal(problemRoute(problemHash(extended)).identifier, extended)
  }
  for (const suffix of ['ABC', 'ABCDE', 'abcd', 'GBCD', 'A'.repeat(18)]) {
    assert.equal(problemRoute(problemHash(identifier.replace('ABCD', suffix))).identifier, undefined)
  }
})

test('catalog search sends each subject once and preserves the exact search identifier and page cursor', async () => {
  const hash = '#problems?status=all&q=L4H-20261202-120102-ABCD-EveryEvenIntegerAboveTwo&subject=Physics&subject=Statistics&subject=Physics&before=L4H-20261202-120103-FEDCBA-AnotherStatement'
  const link = new URL('https://app.test/en/' + hash)
  const localized = new URL(languageLocation(link, 'zh'), link)
  assert.equal(resolveRoute(localized, 'en').page, 'problems')
  assert.equal(localized.hash, hash)
  const controller = new AbortController()
  const request: typeof fetch = async (url, options) => {
    assert.equal(url, '/api/v1/problems?status=all&q=L4H-20261202-120102-ABCD-EveryEvenIntegerAboveTwo&subject=Physics&subject=Statistics&before=L4H-20261202-120103-FEDCBA-AnotherStatement')
    assert.equal(options?.signal, controller.signal)
    return Response.json({ problems: [], nextBefore: null, previousAfter: null })
  }
  assert.deepEqual(await browseProblems(problemRoute(localized.hash).filters, controller.signal, request),
    { problems: [], nextBefore: null, previousAfter: null })
})

test('published subject links and the picker send complete long names', async () => {
  const longName = 'A'.repeat(177) + ' + & = # ? %\uFEFF'
  const second = '学'.repeat(64)
  assert.equal(new TextEncoder().encode(longName).length, 192)
  assert.ok(longName.length <= maxSubjectBytes)

  const start = problemRoute('#problems?status=all').filters
  const tag = catalogHash({ ...start, subjects: [longName] })
  assert.equal(addSubjectFilter(start, longName), tag)
  const combined = addSubjectFilter(problemRoute(tag).filters, second)
  assert.ok(combined)
  const signal = new AbortController().signal
  for (const [hash, names] of [[tag, [longName]], [combined, [longName, second]]] as const) {
    const request: typeof fetch = async (url, options) => {
      const parsed = new URL(String(url), 'https://app.test')
      assert.equal(parsed.pathname, '/api/v1/problems')
      assert.equal(parsed.searchParams.get('status'), 'all')
      assert.deepEqual(parsed.searchParams.getAll('subject'), names)
      assert.equal(options?.signal, signal)
      return Response.json({ problems: [], nextBefore: null, previousAfter: null })
    }
    await browseProblems(problemRoute(hash).filters, signal, request)
  }

  const legacyName = '🧮'.repeat(80)
  const legacyLink = addSubjectFilter(start, legacyName)
  assert.ok(legacyLink)
  assert.deepEqual(problemRoute(legacyLink).filters.subjects, [legacyName])
  assert.equal(addSubjectFilter(start, 'A'.repeat(193)), undefined)
  const eight = { ...start, subjects: Array.from('甲乙丙丁戊己庚辛', suffix => '学'.repeat(63) + suffix) }
  assert.deepEqual(problemRoute(catalogHash(eight)).filters.subjects, eight.subjects)
  assert.equal(addSubjectFilter(eight, second), undefined)
})
