import { useEffect, useLayoutEffect, useState } from 'react'
import { flushSync } from 'react-dom'
import { createRoot } from 'react-dom/client'
import { ArrowUpRight, LibraryBig, UserRound } from 'lucide-react'
import '@fontsource-variable/mona-sans/wght.css'
import '@fontsource-variable/geist/wght.css'
import '@fontsource-variable/inter/wght.css'
import '@fontsource-variable/inter-tight/wght.css'
import { ProblemsPage } from './ProblemsPage'
import { HomePage } from './HomePage'
import { LanguageSwitcher } from './LanguageSwitcher'
import { Account } from './AccountPage'
import { PermissionsPage } from './PermissionsPage'
import { useBrowserAccount } from './useBrowserAccount'
import { requestSession } from './account'
import type { Portal } from './portalTools'
import { Assistant } from './Assistant'
import { isAppConfig } from './config'
import type { AppConfig } from './config'
import { isPortalPath, languageLocation, navigateTo, navigationEvent, pageHref, portalPages, resolveRoute } from './locale'
import type { Locale, Page } from './locale'
import { messages } from './messages'
import './styles.css'
import './navigation.css'

const languageKey = 'chrono-app:language'

function readRoute() {
  let saved: string | null = null
  try { saved = localStorage.getItem(languageKey) } catch { /* Explicit language URLs also work without storage. */ }
  const url = new URL(location.href)
  const route = resolveRoute(url, saved)
  const target = '/' + route.locale + route.suffix
  if (new URL(target, url).href !== url.href) history.replaceState(history.state, '', target)
  document.documentElement.lang = route.locale
  return route
}

function Application() {
  const [{ page, locale }, setRoute] = useState(readRoute)
  const [base, setBase] = useState<AppConfig | null>(null)
  const t = messages(locale, 'shell')
  const title = page === 'admin' ? messages(locale, 'permissions').title : t[page]
  const account = useBrowserAccount(base?.assistant === true || page === 'account' || page === 'admin' || page === 'home')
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
    document.title = title + ' · ' + (base?.name ?? 'Lean4Human')
  }, [title, base?.name])

  useEffect(() => {
    const request = new AbortController()
    async function load() {
      try {
        const response = await fetch('/api/app', { signal: request.signal, headers: { Accept: 'application/json' } })
        if (!response.ok) return
        const config: unknown = await response.json()
        if (!request.signal.aborted && isAppConfig(config)) setBase(config)
      } catch { /* Catalog and account pages also work when configuration is unavailable. */ }
    }
    void load()
    return () => request.abort()
  }, [])

  function selectLanguage(next: Locale) {
    try { localStorage.setItem(languageKey, next) } catch { /* Language URLs work without storage. */ }
    if (locale === next) return
    navigateTo(languageLocation(new URL(location.href), next))
  }

  function navigate(page: Page) {
    navigateTo(pageHref(locale, page))
  }

  const portal: Portal | null = base?.assistant ? {
    page, locale, base,
    navigate: next => flushSync(() => navigate(next)),
    language: next => flushSync(() => selectLanguage(next)),
    account: (signal, expected) => requestSession('session', signal, fetch, expected),
    signIn: () => {
      flushSync(() => navigate('account'))
      const link = document.getElementById('nyxid-sign-in')
      link?.focus()
      return Boolean(link)
    },
    logout: account.logout,
  } : null
  const theme = base?.theme ?? 'nyx'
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
      <a className="portal-brand" href={pageHref(locale, 'home')} aria-label={t.brand}>
        <span className="brand-mark"><LibraryBig size={19} strokeWidth={2} aria-hidden="true" /></span>Lean4Human
      </a>
      <nav className="main-nav" aria-label={t.nav}>
        {portalPages.filter(id => id !== 'account' && id !== 'admin').map(id =>
          <a key={id} aria-current={page === id ? 'page' : undefined} href={pageHref(locale, id)}>{t[id]}</a>)}
      </nav>
      <div className="portal-tools">
        <a className="nav-account" aria-label={t.account} aria-current={page === 'account' ? 'page' : undefined} href={pageHref(locale, 'account')}>
          <UserRound size={16} strokeWidth={1.7} aria-hidden="true" /><span>{t.account}</span>
        </a>
        <LanguageSwitcher locale={locale} label={t.language} onSelect={selectLanguage} />
      </div>
    </div></header>
    {page === 'home' ? <HomePage locale={locale} account={account} />
      : page === 'problems' ? <ProblemsPage locale={locale} url={new URL(location.href)} />
      : page === 'admin' ? <PermissionsPage locale={locale} account={account} />
      : <Account config={base} locale={locale} account={account}
          serviceChat={serviceChat} changeChat={() => setServiceChatOwner(serviceChat ? null : subject)} />}
    <footer className="footer"><span>Lean4Human</span><a href={import.meta.env.VITE_SOURCE_URL} target="_blank" rel="noreferrer">GitHub <ArrowUpRight size={12} /></a></footer>
    {portal && (account.session || account.error) && <Assistant portal={portal}
      key={JSON.stringify([subject, serviceChat])} subject={subject} service={serviceChat ? base?.agentService : undefined} />}
  </div>
}

createRoot(document.getElementById('root')!).render(<Application />)
