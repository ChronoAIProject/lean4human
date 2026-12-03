import test from 'node:test'
import assert from 'node:assert/strict'
import { languageLocation, isPortalPath, pageHref, portalPages, resolveRoute } from './locale.ts'
import { addSubjectFilter, browseProblems, catalogHref, contributionHref, contributionPrompt, maxSubjectBytes, problemFormula, problemHref, problemRoute, readProblem, readSubjects, statusFilters } from './problems.ts'
import enProblems from './messages/en/problems.json' with { type: 'json' }
import zhProblems from './messages/zh/problems.json' with { type: 'json' }
import type { ProblemDetail } from './problems.ts'

test('the first visit uses English and a returning visit uses the saved language', () => {
  assert.equal(resolveRoute(new URL('https://app.test/'), null).locale, 'en')
  assert.equal(resolveRoute(new URL('https://app.test/'), 'zh').locale, 'zh')
  assert.equal(resolveRoute(new URL('https://app.test/'), 'other').locale, 'en')
})

test('shareable page links use the explicit language and survive switching back and refreshing', () => {
  for (const page of portalPages) {
    const url = new URL(pageHref('zh', page), 'https://app.test')
    assert.equal(url.hash, '')
    const route = resolveRoute(url, 'en')
    assert.equal(route.locale, 'zh')
    assert.equal(route.page, page)
    assert.equal(languageLocation(url, 'zh'), url.pathname)
    const translated = new URL(languageLocation(url, 'en'), url)
    assert.equal(translated.pathname, pageHref('en', page))
    assert.equal(resolveRoute(translated, 'zh').page, page)
    assert.equal(languageLocation(translated, 'zh'), url.pathname)
    assert.equal(isPortalPath(url.pathname), true)
  }
  assert.equal(pageHref('zh', 'account'), '/zh/account')
  for (const path of ['/api/auth/nyxid/login', '/assets/index.js', '/en/other']) assert.equal(isPortalPath(path), false)
})

test('published bookmarks and a legacy OAuth return resolve to the canonical path', () => {
  for (const [before, after] of [
    ['/?auth=cancelled&source=a%2Fb#account', '/zh/account?auth=cancelled&source=a%2Fb'],
    ['/zh/#problems/L4H-20261202-120102-ABCD-EveryEvenIntegerAboveTwo', '/zh/problems/L4H-20261202-120102-ABCD-EveryEvenIntegerAboveTwo'],
    ['/zh/account/?source=link#browser-heading', '/zh/account?source=link#browser-heading'],
  ]) {
    const url = new URL(before, 'https://app.test')
    assert.equal(languageLocation(url, 'zh'), after)
    assert.equal(resolveRoute(url, 'zh').page, resolveRoute(new URL(after, url), null).page)
  }
})

test('retired pages lead to the catalog in the selected locale', () => {
  for (const path of ['/zh/overview', '/zh/studio', '/zh/developers', '/zh/developers/identity',
    '/zh/discussions/thread/123', '/zh/publishing', '/zh/#discussions/thread/123', '/zh/#publishing',
    '/zh/#overview', '/zh/#studio', '/zh/#settings', '/zh/#developers/identity', '/zh/#identity']) {
    const url = new URL(path, 'https://app.test')
    if (!url.hash) assert.equal(isPortalPath(url.pathname), false, path)
    assert.equal(resolveRoute(url, 'en').page, 'problems', path)
    assert.equal(languageLocation(url, 'zh'), '/zh/problems', path)
  }
})

test('a third registered language uses the same navigation rules', () => {
  const languages = { defaultLocale: 'en', locales: [{ code: 'en', label: 'English' }, { code: 'pt-BR', label: 'Português' }] }
  const url = new URL('https://app.test/pt-BR/account')
  assert.equal(resolveRoute(url, null, languages).locale, 'pt-BR')
  assert.equal(resolveRoute(new URL('https://app.test/'), 'pt-BR', languages).locale, 'pt-BR')
  assert.equal(resolveRoute(new URL('https://app.test/en/account'), 'pt-BR', languages).locale, 'en')
})

function catalogRoute(href: string) {
  return problemRoute(new URL(href, 'https://app.test'))
}

test('the homepage is the default and a canonical problem link survives a locale switch', () => {
  const root = new URL('https://app.test/')
  assert.deepEqual(resolveRoute(root, null), { locale: 'en', page: 'home', suffix: '/' })
  assert.deepEqual(resolveRoute(new URL('/zh', root), 'en'), { locale: 'zh', page: 'home', suffix: '/' })
  assert.equal(languageLocation(new URL('/en/?source=link', root), 'zh'), '/zh/?source=link')
  const problemId = 'L4H-20261202-120102-ABCD-EveryEvenIntegerAboveTwo'
  const detail = new URL(problemHref('en', problemId), root)
  const translated = new URL(languageLocation(detail, 'zh'), detail)
  assert.deepEqual(resolveRoute(translated, 'en'), { locale: 'zh', page: 'problems', suffix: '/problems/' + problemId })
  assert.equal(problemRoute(translated).identifier, problemId)
  for (const oldId of ['1', 'L4H-000001', '9007199254740993']) {
    assert.equal(catalogRoute('/en/problems/' + oldId).identifier, undefined)
    assert.equal(catalogRoute('/en/problems?before=' + oldId).filters.before, undefined)
    assert.equal(catalogRoute('/en/problems?after=' + oldId).filters.after, undefined)
  }
})

test('both catalog entry points expose the same status filters and default to open problems', () => {
  assert.deepEqual(statusFilters, ['unproved', 'proved', 'disproved', 'all'])
  for (const [locale, other] of [['en', 'zh'], ['zh', 'en']] as const) {
    const entry = new URL(`https://app.test/${locale}/problems`)
    assert.deepEqual(resolveRoute(entry, other), { locale, page: 'problems', suffix: '/problems' })
    const initial = problemRoute(entry).filters
    assert.equal(initial.status, 'unproved')
    for (const status of statusFilters) {
      const href = catalogHref(locale, { ...initial, status })
      assert.equal(href, pageHref(locale, 'problems') + (status === 'unproved' ? '' : `?status=${status}`))
      const link = new URL(href, entry)
      const translated = new URL(languageLocation(link, other), link)
      assert.deepEqual(resolveRoute(translated, locale), { locale: other, page: 'problems', suffix: '/problems' + link.search })
      assert.deepEqual(problemRoute(translated).filters, { ...initial, status })
    }
  }
  assert.equal(catalogRoute('/en/problems?status=conflicting').filters.status, 'unproved')
})

const problem: ProblemDetail = {
  problemId: 'L4H-20261202-120102-ABCD-TwoIsEven',
  title: 'Two is even', status: 'unproved', subjects: ['Arithmetic'], subjectKeys: ['算术'],
  statement: 'Two is even.', source: '', assumptions: '', leanStatement: 'Even (2 : Nat)', references: [],
  repository: {
    id: '42', url: 'https://github.com/example/two-is-even',
    sourceUrl: 'https://github.com/example/two-is-even/blob/main/Statement.lean',
    proofUrl: 'https://github.com/example/two-is-even/blob/main/Proof.lean',
  },
  target: { id: 'two-is-even', digest: 'a'.repeat(64), baselineSha: 'b'.repeat(40), sourcePath: 'Statement.lean', proofPath: 'Proof.lean' },
  proofs: [], nextProofBefore: null, disproofs: [], nextDisproofBefore: null,
}

test('the detail formula requires the same problem and pinned target', () => {
  const formula = {
    problemId: problem.problemId,
    targetId: problem.target.id,
    baselineSha: problem.target.baselineSha,
    digest: problem.target.digest,
    latex: String.raw`2 \in 2\mathbb{N}`,
  }
  const otherProblem = { ...formula, problemId: 'L4H-20261202-120102-ABCD-FourIsEven', latex: '4 = 2 + 2' }
  assert.equal(problemFormula(problem, [otherProblem, formula]), formula.latex)
  assert.equal(problemFormula(problem, []), undefined)
  assert.equal(problemFormula(problem, [otherProblem]), undefined)
  assert.equal(problemFormula(problem, [{ ...formula, targetId: 'two-is-odd' }]), undefined)
  assert.equal(problemFormula(problem, [{ ...formula, baselineSha: 'c'.repeat(40) }]), undefined)
  assert.equal(problemFormula(problem, [{ ...formula, digest: 'd'.repeat(64) }]), undefined)
})

test('contribution links preserve their problem and page when switching languages', () => {
  const href = contributionHref('en', problem.problemId)
  assert.equal(href, problemHref('en', problem.problemId) + '/contribute')
  const url = new URL(href, 'https://app.test')
  assert.equal(problemRoute(url).identifier, problem.problemId)
  assert.equal(problemRoute(url).contribute, true)
  assert.equal(isPortalPath(url.pathname), true)
  const translated = new URL(languageLocation(url, 'zh'), url)
  assert.equal(translated.pathname, contributionHref('zh', problem.problemId))
  assert.equal(problemRoute(translated).contribute, true)
  assert.equal(catalogRoute(problemHref('en', problem.problemId)).contribute, false)
  assert.equal(catalogRoute(href + '/other').identifier, undefined)
  assert.equal(catalogRoute(contributionHref('en', 'L4H-000001')).identifier, undefined)
})

test('the copied prompt uses the selected language for every field and preserves the target values', () => {
  const values = [problem.problemId, problem.repository.url, problem.target.id, problem.target.baselineSha,
    problem.repository.sourceUrl, problem.target.sourcePath, problem.target.proofPath]
  for (const [copy, labels] of [
    [enProblems, ['Problem: ', 'Repository: ', 'Target ID: ', 'Baseline commit: ', 'Pinned target: ', 'Target file: ', 'Solution file: ']],
    [zhProblems, ['题号：', '仓库：', '目标标识：', '基线提交：', '固定目标：', '目标文件：', '解答文件：']],
  ] as const) {
    assert.equal(contributionPrompt(problem, copy), [
      copy.promptIntroduction, '', ...labels.map((label, index) => label + values[index]), '', copy.promptInstructions,
    ].join('\n'))
  }
})

test('localized subject choices distinguish equal labels and keep filter keys across language changes', async () => {
  const signal = new AbortController().signal
  const keys = ['数论', 'arithmetic', 'legacy.$1']
  const selected = keys.slice(1)
  const origin = new URL('https://app.test/')
  const available = await readSubjects('en', selected, signal, async (url, init) => {
    const request = new URL(String(url), origin)
    assert.equal(request.pathname, '/api/v1/problems/subjects')
    assert.equal(request.searchParams.get('locale'), 'en')
    assert.deepEqual(request.searchParams.getAll('subject'), selected)
    assert.equal(init?.signal, signal)
    return Response.json({ subjects: ['Number theory', 'Number theory', 'Older classification'], subjectKeys: keys })
  })
  assert.deepEqual(available.map(option => option.label), [
    'Number theory (数论)', 'Number theory (arithmetic)', 'Older classification',
  ])
  for (const [index, option] of available.entries()) {
    const href = addSubjectFilter('en', catalogRoute('/en/problems').filters, option.key)!
    const translated = new URL(languageLocation(new URL(href, origin), 'zh'), origin)
    assert.deepEqual(problemRoute(translated).filters.subjects, [keys[index]])
  }
})

test('catalog list and detail accept the initial status and both terminal outcomes', async () => {
  const signal = new AbortController().signal
  for (const status of ['unproved', 'proved', 'disproved'] as const) {
    const detail = { ...problem, status }
    const summary = { problemId: detail.problemId, title: detail.title, subjects: detail.subjects, status }
    const page = { problems: [summary], nextBefore: null, previousAfter: null }
    const filters = catalogRoute(catalogHref('en', { status, q: '', subjects: [] })).filters
    assert.deepEqual(await browseProblems('en', filters, signal, async () => Response.json(page)), page)
    assert.deepEqual(await readProblem('en', detail.problemId, signal, undefined, async () => Response.json(detail)), detail)
  }
})

test('catalog list and detail reject unsupported verdicts before rendering', async () => {
  const signal = new AbortController().signal
  const filters = catalogRoute('/en/problems?status=all').filters
  const summary = { problemId: problem.problemId, title: problem.title, subjects: problem.subjects, status: problem.status }
  for (const status of ['conflicting', 'all', undefined]) {
    const page = { problems: [summary, { ...summary, status }], nextBefore: null, previousAfter: null }
    await assert.rejects(browseProblems('en', filters, signal, async () => Response.json(page)), /unsupported proof status/)
    await assert.rejects(readProblem('en', problem.problemId, signal, undefined,
      async () => Response.json({ ...problem, status })), /unsupported proof status/)
  }
})

test('problem detail and evidence pages fetch the selected language for the same identifier', async () => {
  const signal = new AbortController().signal
  const origin = new URL(problemHref('en', problem.problemId), 'https://app.test')
  for (const [language, cursors] of [
    ['en', undefined], ['zh', undefined], ['zh', { proofBefore: 'a'.repeat(40) }], ['zh', { disproofBefore: 'b'.repeat(40) }],
  ] as const) {
    const url = new URL(languageLocation(origin, language), origin)
    const { locale } = resolveRoute(url, null)
    const { identifier } = problemRoute(url)
    assert.equal(identifier, problem.problemId)
    const response = { ...problem, title: language === 'zh' ? '二是偶数' : problem.title }
    const detail = await readProblem(locale, identifier, signal, cursors, async input => {
      const requested = new URL(String(input), origin)
      assert.equal(requested.pathname, '/api/v1/problems/' + problem.problemId)
      assert.deepEqual(Object.fromEntries(requested.searchParams), { locale: language, ...cursors })
      return Response.json(response)
    })
    assert.deepEqual(detail, response)
  }
})

test('canonical problem links and page cursors preserve the exact long identifier', () => {
  const identifier = 'L4H-20261202-120102-ABCD-EveryEvenIntegerAboveTwo'
  assert.equal(catalogRoute(problemHref('en', identifier)).identifier, identifier)
  const hash = catalogHref('en', { status: 'disproved', q: '', subjects: [], before: identifier })
  assert.deepEqual(catalogRoute(hash).filters, { status: 'disproved', q: '', subjects: [], before: identifier, after: undefined })
  assert.equal(catalogRoute(problemHref('en', identifier.toLowerCase())).identifier, undefined)
  assert.equal(catalogRoute(problemHref('en', identifier.replace('20261202', '20260230'))).identifier, undefined)
  assert.equal(catalogRoute(problemHref('en', identifier.replace('120102', '240102'))).identifier, undefined)
  assert.equal(catalogRoute(problemHref('en', identifier.replace('EveryEvenIntegerAboveTwo', '123'))).identifier, undefined)
  for (const size of [4, 6, 8, 10, 12, 14, 16]) {
    const extended = identifier.replace('ABCD', 'A'.repeat(size))
    assert.equal(catalogRoute(problemHref('en', extended)).identifier, extended)
  }
  for (const suffix of ['ABC', 'ABCDE', 'abcd', 'GBCD', 'A'.repeat(18)]) {
    assert.equal(catalogRoute(problemHref('en', identifier.replace('ABCD', suffix))).identifier, undefined)
  }
})

test('catalog search sends each subject once and preserves the exact search identifier and page cursor', async () => {
  const hash = '#problems?status=all&q=L4H-20261202-120102-ABCD-EveryEvenIntegerAboveTwo&subject=Physics&subject=Statistics&subject=Physics&before=L4H-20261202-120103-FEDCBA-AnotherStatement'
  const link = new URL('https://app.test/en/' + hash)
  const localized = new URL(languageLocation(link, 'zh'), link)
  assert.equal(resolveRoute(localized, 'en').page, 'problems')
  assert.equal(localized.pathname + localized.search, '/zh/' + hash.slice(1))
  assert.equal(localized.hash, '')
  const controller = new AbortController()
  const request: typeof fetch = async (url, options) => {
    assert.equal(url, '/api/v1/problems?locale=zh&status=all&q=L4H-20261202-120102-ABCD-EveryEvenIntegerAboveTwo&subject=Physics&subject=Statistics&before=L4H-20261202-120103-FEDCBA-AnotherStatement')
    assert.equal(options?.signal, controller.signal)
    return Response.json({ problems: [], nextBefore: null, previousAfter: null })
  }
  assert.deepEqual(await browseProblems(resolveRoute(localized, 'en').locale, problemRoute(localized).filters, controller.signal, request),
    { problems: [], nextBefore: null, previousAfter: null })
})

test('published subject links and the picker send complete long names', async () => {
  const longName = 'A'.repeat(177) + ' + & = # ? %\uFEFF'
  const second = '学'.repeat(64)
  assert.equal(new TextEncoder().encode(longName).length, 192)
  assert.ok(longName.length <= maxSubjectBytes)

  const start = catalogRoute('/en/problems?status=all').filters
  const tag = catalogHref('en', { ...start, subjects: [longName] })
  assert.equal(addSubjectFilter('en', start, longName), tag)
  const combined = addSubjectFilter('en', catalogRoute(tag).filters, second)
  assert.ok(combined)
  const signal = new AbortController().signal
  for (const [href, names] of [[tag, [longName]], [combined, [longName, second]]] as const) {
    const request: typeof fetch = async (url, options) => {
      const parsed = new URL(String(url), 'https://app.test')
      assert.equal(parsed.pathname, '/api/v1/problems')
      assert.equal(parsed.searchParams.get('status'), 'all')
      assert.deepEqual(parsed.searchParams.getAll('subject'), names)
      assert.equal(options?.signal, signal)
      return Response.json({ problems: [], nextBefore: null, previousAfter: null })
    }
    await browseProblems('en', catalogRoute(href).filters, signal, request)
  }

  const legacyName = '🧮'.repeat(80)
  const legacyLink = addSubjectFilter('en', start, legacyName)
  assert.ok(legacyLink)
  assert.deepEqual(catalogRoute(legacyLink).filters.subjects, [legacyName])
  assert.equal(addSubjectFilter('en', start, 'A'.repeat(193)), undefined)
  const eight = { ...start, subjects: Array.from('甲乙丙丁戊己庚辛', suffix => '学'.repeat(63) + suffix) }
  assert.deepEqual(catalogRoute(catalogHref('en', eight)).filters.subjects, eight.subjects)
  assert.equal(addSubjectFilter('en', eight, second), undefined)
})
