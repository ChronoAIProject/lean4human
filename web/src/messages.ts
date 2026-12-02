import { defaultLocale, docPath, pageHref } from './locale'
import type { Locale } from './locale'

export function docsUrl(path: string, locale: Locale): string {
  return import.meta.env.VITE_SOURCE_URL + '/blob/HEAD/' + docPath(path, locale)
}

type Catalog = Record<string, string>

const catalogs = import.meta.glob<Catalog>('./messages/*/*.json', { eager: true, import: 'default' })

export function messages(locale: Locale, feature: string): Catalog {
  const fallback = catalogs['./messages/' + defaultLocale + '/' + feature + '.json']
  if (!fallback) throw new Error('Missing default message catalog for ' + feature)
  return { ...fallback, ...catalogs['./messages/' + locale + '/' + feature + '.json'] }
}

export function resourceLinks(locale: Locale) {
  return {
    create: 'https://github.com/ChronoAIProject/chrono-app-template/generate',
    source: import.meta.env.VITE_SOURCE_URL as string,
    docs: docsUrl('README.md', locale),
    openapi: '/api/openapi.json',
    config: docsUrl('app.config.json', locale),
    deployment: pageHref(locale, 'deployment'),
    oauth: docsUrl('api/oauth.md', locale),
  }
}
