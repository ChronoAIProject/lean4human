import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { flushSync } from 'react-dom'
import { createRoot } from 'react-dom/client'
import { ArrowUpRight, BookOpen, CircleAlert, LibraryBig, MessagesSquare, PanelsTopLeft, SlidersHorizontal, UserRound } from 'lucide-react'
import '@fontsource-variable/mona-sans/wght.css'
import '@fontsource-variable/geist/wght.css'
import { AppPage } from './AppPage'
import { ProblemsPage } from './ProblemsPage'
import { LanguageSwitcher } from './LanguageSwitcher'
import { Studio } from './Studio'
import { Account } from './AccountPage'
import { useBrowserAccount } from './useBrowserAccount'
import { requestSession } from './account'
import type { Device, Portal } from './portalTools'
import { Assistant } from './Assistant'
import { Discussions } from './DiscussionsPage'
import { DeveloperCenter } from './DeveloperCenter'
import { PublishingPage } from './PublishingPage'
import { configFile, isAppConfig, storedDraft } from './config'
import type { AppConfig } from './config'
import { isDeveloperTopic, isPortalPath, languageLocation, navigateTo, navigationEvent, pageHref, resolveRoute } from './locale'
import type { Locale, Page } from './locale'
import { resourceLinks, messages } from './messages'
import './styles.css'
import './navigation.css'
import './corporate.css'

const draftKey = 'chrono-app:studio-draft'
const languageKey = 'chrono-app:language'
const pages = [
  { id: 'problems', icon: LibraryBig },
  { id: 'overview', icon: PanelsTopLeft },
  { id: 'discussions', icon: MessagesSquare },
  { id: 'developers', icon: BookOpen },
  { id: 'studio', icon: SlidersHorizontal },
  { id: 'account', icon: UserRound },
] as const

function readRoute() {
  let saved: string | null = null
  try { saved = localStorage.getItem(languageKey) } catch { /* Explicit language URLs also work without storage. */ }
  const url = new URL(location.href)
  const route = resolveRoute(url, saved)
  const target = '/' + route.locale + route.suffix
  if (new URL(target, url).href !== url.href) history.replaceState(history.state, '', target)
  document.documentElement.lang = route.locale
  try { localStorage.setItem(languageKey, route.locale) } catch { /* Storage is optional. */ }
  return route
}

type ConfigError = number | 'network' | 'invalid'

function Application() {
  const [{ page, locale }, setRoute] = useState(readRoute)
  const [base, setBase] = useState<AppConfig | null>(null)
  const [draft, setDraft] = useState<AppConfig | null>(null)
  const [error, setError] = useState<ConfigError | null>(null)
  const [attempt, setAttempt] = useState(0)
  const t = messages(locale, 'shell')
  const topic = isDeveloperTopic(page) ? page : undefined
  const section = topic ? 'developers' : page === 'publishing' ? 'account' : page
  const title = topic ? messages(locale, 'developers')[topic] : page === 'publishing' ? messages(locale, 'publishing').heading : t[page]
  const previousPage = useRef(page)
  const links = resourceLinks(locale)
  const account = useBrowserAccount(base?.assistant === true || page === 'account' || page === 'publishing')
  const [device, setDevice] = useState<Device>('desktop')
  const [notice, setNotice] = useState('')
  const [serviceChatOwner, setServiceChatOwner] = useState<string | null>(null)
  const subject = account.session?.user?.subject ?? null
  const serviceChat = Boolean(account.session?.hostedNyxID && subject && subject === serviceChatOwner && base?.agentService)
  useEffect(() => { setServiceChatOwner(null) }, [subject])

  useEffect(() => {
    let previousPath = location.pathname
    function changed() {
      const route = readRoute()
      setRoute(route)
      const updatingFilters = location.pathname === previousPath && route.page === 'problems'
      if (!location.hash && !updatingFilters) window.scrollTo(0, 0)
      previousPath = location.pathname
    }
    window.addEventListener('popstate', changed)
    window.addEventListener('hashchange', changed)
    window.addEventListener(navigationEvent, changed)
    return () => {
      window.removeEventListener('popstate', changed)
      window.removeEventListener('hashchange', changed)
      window.removeEventListener(navigationEvent, changed)
    }
  }, [])

  useEffect(() => {
    document.title = title + ' · ' + (page === 'problems' ? 'Lean4Human' : base?.name ?? t.portal)
  }, [title, t.portal, page, base?.name])

  useEffect(() => {
    if (previousPage.current !== page && section === 'developers') {
      document.querySelector<HTMLElement>('main.developer-center')?.focus({ preventScroll: true })
    }
    previousPage.current = page
  }, [page, section])

  useEffect(() => {
    const request = new AbortController()
    async function load() {
      let response: Response
      try {
        response = await fetch('/api/app', { signal: request.signal, headers: { Accept: 'application/json' } })
      } catch {
        if (!request.signal.aborted) setError('network')
        return
      }
      if (request.signal.aborted) return
      if (!response.ok) { setError(response.status); return }
      const config: unknown = await response.json().catch(() => null)
      if (request.signal.aborted) return
      if (!isAppConfig(config)) { setError('invalid'); return }
      let saved: string | null = null
      try { saved = localStorage.getItem(draftKey) } catch { /* Browser storage is optional. */ }
      setBase(config)
      setDraft(storedDraft(saved, config))
    }
    void load()
    return () => request.abort()
  }, [attempt])

  function selectLanguage(next: Locale) {
    if (locale === next) return
    navigateTo(languageLocation(new URL(location.href), next))
  }

  function save(value: AppConfig) {
    setDraft(value)
    try { localStorage.setItem(draftKey, JSON.stringify({ base, draft: value })) } catch { /* Preserve the current selection in memory. */ }
  }

  function navigate(page: Page) {
    navigateTo(pageHref(locale, page))
  }

  function select(value: AppConfig) { save(value); setNotice('') }
  function reset() { if (base) { save(base); setNotice('restored') } }
  function download() {
    if (!draft) return
    const url = URL.createObjectURL(new Blob([configFile(draft)], { type: 'application/json' }))
    const link = document.createElement('a')
    link.href = url
    link.download = 'app.config.json'
    link.click()
    window.setTimeout(() => URL.revokeObjectURL(url), 1000)
    setNotice('downloaded')
  }

  const portal: Portal | null = base?.assistant && draft ? {
    page, locale, base, draft, device,
    navigate: next => flushSync(() => navigate(next)),
    language: next => flushSync(() => selectLanguage(next)),
    preview: ({ layout, theme, device: size }) => flushSync(() => {
      navigate('studio')
      select({ ...draft, layout: layout ?? draft.layout, theme: theme ?? draft.theme })
      if (size) setDevice(size)
    }),
    reset: () => flushSync(() => { navigate('studio'); reset() }),
    download: () => { flushSync(() => navigate('studio')); download() },
    resource: resource => {
      flushSync(() => navigate(resource === 'oauth' ? 'account' : 'developers'))
      const url = new URL(links[resource], location.href).href
      Array.from(document.links).find(link => link.href === url)?.focus()
      return url
    },
    guide: topic => {
      flushSync(() => navigate(topic))
      // The published guide includes reference material inside collapsed disclosures.
      return document.querySelector<HTMLElement>('.developer-article article')?.textContent.trim() ?? null
    },
    account: (signal, expected) => requestSession('session', signal, fetch, expected),
    signIn: () => {
      flushSync(() => navigate('account'))
      const link = document.getElementById('nyxid-sign-in')
      link?.focus()
      return Boolean(link)
    },
    logout: account.logout,
  } : null
  const isCatalog = page === 'problems'
  const theme = (page === 'studio' ? draft : base)?.theme ?? 'nyx'
  useLayoutEffect(() => { document.documentElement.dataset.theme = theme }, [theme])

  return <div className="site" onClick={event => {
    if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return
    const link = event.target instanceof Element ? event.target.closest('a[href]') : null
    if (!(link instanceof HTMLAnchorElement) || link.hasAttribute('download') || (link.target && link.target !== '_self')) return
    if (link.origin !== location.origin || !isPortalPath(link.pathname)) return
    // Let the browser scroll to same-document anchors and preserve native link gestures.
    if (link.hash && link.pathname === location.pathname && link.search === location.search) return
    event.preventDefault()
    navigateTo(link.pathname + link.search + link.hash)
  }}>
    <header className="topbar portal-header"><div className="topbar-inner">
      <a className="brand portal-brand" href={pageHref(locale, 'problems')} aria-label={t.home}><span className="brand-mark"><LibraryBig size={19} strokeWidth={2} /></span><span>Lean4Human</span></a>
      <nav className="main-nav" aria-label={t.nav}>
        {pages.map(({ id, icon: Icon }) => <a key={id} className={section === id ? 'active' : ''} aria-current={section === id ? 'page' : undefined} href={pageHref(locale, id)}><Icon size={15} aria-hidden="true" />{t[id]}</a>)}
      </nav>
      <div className="portal-tools">
        {!isCatalog && <a className="docs-link" href={links.docs} aria-label={t.docs} target="_blank" rel="noreferrer"><BookOpen size={15} /><span>{t.docs}</span><ArrowUpRight size={13} /></a>}
        <LanguageSwitcher locale={locale} label={t.language} onSelect={selectLanguage} />
      </div>
    </div></header>
    {isCatalog ? <ProblemsPage locale={locale} url={new URL(location.href)} />
      : page === 'discussions' ? <Discussions key={account.session?.user?.subject} locale={locale} pathname={location.pathname} />
      : section === 'developers' ? <DeveloperCenter locale={locale} topic={topic} onLanguage={selectLanguage} />
      : page === 'account' ? <Account config={base} locale={locale} account={account}
          serviceChat={serviceChat} changeChat={() => setServiceChatOwner(serviceChat ? null : subject)} />
      : page === 'publishing' ? <PublishingPage locale={locale} account={account} />
      : error !== null ? <main className="shell state-panel" role="alert"><CircleAlert size={25} /><h1>{t.unavailable}</h1>
        <p>{typeof error === 'number' ? t.http.replace('{status}', String(error)) : t[error]}</p>
        <button className="primary-button" onClick={() => { setError(null); setAttempt(attempt + 1) }}>{t.retry}</button></main>
      : !base || !draft ? <main className="shell state-panel" role="status">{t.loading}</main>
      : page === 'studio' ? <Studio locale={locale} draft={draft} update={select} reset={reset} device={device} setDevice={setDevice} notice={notice} download={download} />
      : <main className="shell overview"><div className="page-heading"><h2>{t.overview}</h2><span className="connected"><i />{t.connected}</span></div><AppPage config={base} locale={locale} /></main>}
    <footer className="footer"><span>{isCatalog ? "Lean4Human" : t.template}</span><a href={isCatalog ? "https://github.com/the-omega-institute/lean4human" : links.source} target="_blank" rel="noreferrer">{isCatalog ? "GitHub" : t.source} <ArrowUpRight size={12} /></a></footer>
    {portal && (account.session || account.error) && <Assistant portal={portal}
      key={JSON.stringify([subject, serviceChat])} subject={subject} service={serviceChat ? base?.agentService : undefined} />}
  </div>
}

createRoot(document.getElementById('root')!).render(<Application />)
