import test from 'node:test'
import assert from 'node:assert/strict'
import { docPath, languageLocation, isPortalPath, localized, pageHref, portalPages, resolveRoute } from './locale.ts'
import { addSubjectFilter, browseProblems, catalogHref, maxSubjectBytes, problemHref, problemRoute } from './problems.ts'
import { compileGuide } from './guideMarkdown.ts'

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
  assert.equal(pageHref('zh', 'overview'), '/zh/overview')
  assert.equal(pageHref('zh', 'identity'), '/zh/developers/identity')
  assert.equal(pageHref('en', 'studio'), '/en/studio')
  for (const path of ['/api/auth/nyxid/login', '/assets/index.js', '/en/other']) assert.equal(isPortalPath(path), false)
})

test('published bookmarks and a legacy OAuth return resolve to the canonical path', () => {
  for (const [before, after] of [
    ['/?auth=cancelled&source=a%2Fb#account', '/zh/account?auth=cancelled&source=a%2Fb'],
    ['/zh#settings', '/zh/studio#settings'],
    ['/zh/#problems/L4H-20261202-120102-ABCD-EveryEvenIntegerAboveTwo', '/zh/problems/L4H-20261202-120102-ABCD-EveryEvenIntegerAboveTwo'],
    ['/zh/#publishing', '/zh/publishing'],
    ['/zh/#overview', '/zh/overview'],
    ['/zh/#studio', '/zh/studio'],
    ['/zh/#identity', '/zh/developers/identity'],
    ['/zh/#developers/architecture', '/zh/developers/architecture'],
    ['/zh/?source=chat#discussions/thread/123', '/zh/discussions/thread/123?source=chat'],
    ['/zh/#discussions/organization/team%3A1', '/zh/discussions/organization/team%3A1'],
    ['/zh/account/?source=link#browser-heading', '/zh/account?source=link#browser-heading'],
    ['/developers/deployment', '/zh/developers/deployment'],
  ]) {
    const url = new URL(before, 'https://app.test')
    assert.equal(languageLocation(url, 'zh'), after)
    assert.equal(resolveRoute(url, 'zh').page, resolveRoute(new URL(after, url), null).page)
  }
})

test('changing language keeps the Studio inspector anchor and URL parameters', () => {
  const bookmark = new URL('https://app.test/zh/?source=preview#settings')
  const studio = new URL(languageLocation(bookmark, 'zh'), bookmark)
  assert.equal(studio.pathname, '/zh/studio')
  assert.equal(languageLocation(studio, 'en'), '/en/studio?source=preview#settings')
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
    '[Studio](/zh/studio)',
    '[OpenAPI](/api/openapi.json)',
    '[External](https://example.com/docs#task)',
    '[English](quickstart.md)',
  ].join('\n\n'), 'quickstart.zh.md', source)
  for (const href of ['identity', 'architecture', 'deployment',
    source + '/blob/HEAD/docs/identity.zh.md#browser-setup', source + '/blob/HEAD/api/oauth.zh.md#client',
    source + '/blob/HEAD/docs/quickstart.zh.md#verify', '/zh/studio', '/api/openapi.json', 'https://example.com/docs#task',
    '/en/developers/quickstart']) {
    assert.ok(html.includes('href="' + href + '"'), href)
  }
})

test('a third registered language uses the same navigation, catalog and documentation rules', () => {
  const languages = { defaultLocale: 'en', locales: [{ code: 'en', label: 'English' }, { code: 'pt-BR', label: 'Português' }] }
  const url = new URL('https://app.test/pt-BR/developers/identity')
  assert.equal(resolveRoute(url, null, languages).locale, 'pt-BR')
  assert.equal(resolveRoute(new URL('https://app.test/'), 'pt-BR', languages).locale, 'pt-BR')
  assert.equal(resolveRoute(new URL('https://app.test/en/developers/identity'), 'pt-BR', languages).locale, 'en')
  assert.equal(localized({ en: 'guide', 'pt-BR': 'guia' }, 'pt-BR'), 'guia')
  assert.equal(localized({ en: 'guide' }, 'pt-BR'), 'guide')
  assert.equal(docPath('api/README.md', 'pt-BR'), 'api/README.pt-BR.md')
  assert.equal(docPath('api/README.md', 'en'), 'api/README.md')
})

function catalogRoute(href: string) {
  return problemRoute(new URL(href, 'https://app.test'))
}

test('the catalog is the default and a canonical problem link survives a locale switch', () => {
  const root = new URL('https://app.test/')
  assert.deepEqual(resolveRoute(root, null), { locale: 'en', page: 'problems', suffix: '/problems' })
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
    assert.equal(url, '/api/v1/problems?status=all&q=L4H-20261202-120102-ABCD-EveryEvenIntegerAboveTwo&subject=Physics&subject=Statistics&before=L4H-20261202-120103-FEDCBA-AnotherStatement')
    assert.equal(options?.signal, controller.signal)
    return Response.json({ problems: [], nextBefore: null, previousAfter: null })
  }
  assert.deepEqual(await browseProblems(problemRoute(localized).filters, controller.signal, request),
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
    await browseProblems(catalogRoute(href).filters, signal, request)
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
