import { defaultLocale } from './locale'
import type { Locale } from './locale'

type Catalog = Record<string, string>

const catalogs = import.meta.glob<Catalog>('./messages/*/*.json', { eager: true, import: 'default' })

export function messages(locale: Locale, feature: string): Catalog {
  const fallback = catalogs['./messages/' + defaultLocale + '/' + feature + '.json']
  if (!fallback) throw new Error('Missing default message catalog for ' + feature)
  return { ...fallback, ...catalogs['./messages/' + locale + '/' + feature + '.json'] }
}
