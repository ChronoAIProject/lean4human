import registry from '../../locales.json' with { type: 'json' }

export type Locale = string
export const { defaultLocale, locales } = registry
export const developerTopics = ['quickstart', 'identity', 'architecture', 'deployment'] as const
export type DeveloperTopic = typeof developerTopics[number]
export const portalPages = ['problems', 'overview', 'discussions', 'developers', 'studio', 'account', 'publishing', ...developerTopics] as const
export type Page = typeof portalPages[number]

export function isDeveloperTopic(value: string): value is DeveloperTopic {
  return developerTopics.some(topic => topic === value)
}

export function pageHash(page: Page): string {
  return isDeveloperTopic(page) ? '#developers/' + page : '#' + page
}

export function resolveRoute(url: URL, saved: string | null, languages = registry): { locale: Locale; page: Page } {
  const code = url.pathname.replace(/^\/|\/$/g, '')
  const explicit = languages.locales.find(item => item.code === code)
  const remembered = languages.locales.find(item => item.code === saved)
  const locale = explicit?.code ?? remembered?.code ?? languages.defaultLocale
  let page = portalPages.find(candidate => pageHash(candidate) === url.hash) ?? 'problems'
  if (/^#problems(?:[/?]|$)/.test(url.hash)) page = 'problems'
  if (url.hash === '#settings') page = 'studio'
  if (url.hash.startsWith('#discussions/')) page = 'discussions'
  if (url.hash === '#identity') page = 'identity'
  return { locale, page }
}

export function languageLocation(url: URL, locale: Locale): string {
  return '/' + locale + '/' + url.search + url.hash
}

export function localized<T>(catalogs: Record<Locale, T>, locale: Locale): T {
  return catalogs[locale] ?? catalogs[defaultLocale]
}

export function docPath(path: string, locale: Locale): string {
  return locale === defaultLocale ? path : path.replace(/\.md$/, '.' + locale + '.md')
}
