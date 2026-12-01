import { Marked } from 'marked'
import { defaultLocale, isDeveloperTopic, locales, pageHash, portalPages } from './locale.ts'

export function guideEdition(path: string) {
  const match = /^([a-z]+)(?:\.([\w-]+))?\.md$/.exec(path)
  if (!match || !isDeveloperTopic(match[1])) return undefined
  return { topic: match[1], locale: match[2] ?? defaultLocale }
}

export function compileGuide(markdown: string, file: string, sourceUrl: string) {
  const docs = new URL(sourceUrl + '/blob/HEAD/docs/')
  const source = new URL(file, docs)
  const current = guideEdition(file)

  const guide = new Marked({
    walkTokens(token) {
      if (token.type !== 'link' && token.type !== 'image') return
      const { href } = token
      if (token.type === 'image') {
        if (!/^(?:[a-z][\w+.-]*:|\/)/i.test(href)) {
          token.href = new URL(href, sourceUrl + '/raw/HEAD/docs/').href
        }
        return
      }

      const hash = href.startsWith('/#') ? href.slice(1) : href
      if (portalPages.some(page => pageHash(page) === hash)) {
        token.href = hash
        return
      }
      if (href.startsWith('/') && !href.startsWith('//')) return

      const destination = new URL(href, source)
      if (!destination.hash && destination.origin === docs.origin && destination.pathname.startsWith(docs.pathname)) {
        const edition = guideEdition(destination.pathname.slice(docs.pathname.length))
        if (edition) {
          const route = pageHash(edition.topic)
          // A link to another edition of this article acts like the language picker.
          token.href = current?.topic === edition.topic && current.locale !== edition.locale && locales.some(({ code }) => code === edition.locale)
            ? '/' + edition.locale + '/' + route
            : route
          return
        }
      }
      token.href = destination.href
    },
  })
  return guide.parse(markdown, { async: false })
}
