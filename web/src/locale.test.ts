import test from 'node:test'
import assert from 'node:assert/strict'
import { docPath, languageLocation, localized, pageHash, resolveRoute } from './locale.ts'
import { addSubjectFilter, browseProblems, catalogHash, maxSubjectBytes, problemHash, problemLabel, problemLocation, problemRoute, readProblem, researchLocation } from './problems.ts'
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

test('the catalog is the default and a decimal problem link survives a locale switch', () => {
  const root = new URL('https://app.test/')
  assert.deepEqual(resolveRoute(root, null), { locale: 'en', page: 'problems' })
  const number = '9007199254740993'
  const detail = new URL('/en/' + problemHash(number), root)
  const translated = new URL(languageLocation(detail, 'zh'), detail)
  assert.deepEqual(resolveRoute(translated, 'en'), { locale: 'zh', page: 'problems' })
  assert.equal(problemRoute(translated.hash).identifier, number)
  assert.equal(problemLabel(number), 'L4H-' + number)
  assert.equal(problemLabel('1'), 'L4H-000001')
  assert.equal(problemRoute('#problems/L4H-000001').identifier, 'L4H-000001')
  assert.equal(problemRoute('#problems/000001').identifier, '1')
  assert.equal(problemRoute('#problems/9223372036854775808').identifier, undefined)
})

test('localized links carry full research IDs, version citations and mixed-page cursors', async () => {
  const serial = '9'.repeat(41)
  const claim = 'l4h:1:1.23:claim:' + serial
  const formal = 'l4h:1:1.23:formal:' + serial + '@1'
  const english = new URL(problemLocation('en', claim), 'https://app.test')
  const chinese = new URL(languageLocation(english, 'zh'), english)
  assert.equal(problemLocation('zh', claim), chinese.pathname + chinese.hash)
  assert.deepEqual(resolveRoute(chinese, 'en'), { locale: 'zh', page: 'problems' })
  assert.equal(problemRoute(chinese.hash).identifier, claim)
  assert.equal(problemLabel(claim), claim)
  assert.equal(problemRoute('#problems/%').identifier, undefined)
  assert.equal(problemRoute(problemHash(formal)).identifier, undefined)
  const evidence = new URL(researchLocation(formal), english)
  assert.equal(decodeURIComponent(evidence.pathname), '/api/v1/research/' + formal)

  const signal = new AbortController().signal
  const request: typeof fetch = async (url, options) => {
    assert.equal(decodeURIComponent(String(url)), '/api/v1/problems/' + claim)
    assert.equal(options?.signal, signal)
    return Response.json({ researchId: claim, formalVersionId: formal })
  }
  const problem = await readProblem(problemRoute(chinese.hash).identifier!, signal, undefined, request)
  assert.equal(problem.formalVersionId, formal)
  const after = 'id:0123456789abcdef01234567'
  const filters = { status: 'all', q: claim, subjects: ['Logic'], after } as const
  const hash = catalogHash({ ...filters, subjects: [...filters.subjects] })
  const seek = problemRoute(hash).filters
  assert.equal(seek.after, after)
  assert.equal(seek.q, claim)
  await browseProblems(seek, signal, async url => {
    const query = new URL(String(url), english).searchParams
    assert.equal(query.get('after'), after)
    assert.equal(query.get('q'), claim)
    return Response.json({ problems: [], nextBefore: null, previousAfter: null })
  })
})

test('catalog search sends each subject once and leaves cursors as decimal strings', async () => {
  const hash = '#problems?status=all&q=%239007199254740993&subject=Physics&subject=Statistics&subject=Physics&before=9007199254740993'
  const link = new URL('https://app.test/en/' + hash)
  const localized = new URL(languageLocation(link, 'zh'), link)
  assert.equal(resolveRoute(localized, 'en').page, 'problems')
  assert.equal(localized.hash, hash)
  const controller = new AbortController()
  const request: typeof fetch = async (url, options) => {
    assert.equal(url, '/api/v1/problems?status=all&q=%239007199254740993&subject=Physics&subject=Statistics&before=9007199254740993')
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
