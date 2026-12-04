import { useEffect, useState } from 'react'
import { ArrowLeft, ArrowUpRight, Copy, KeyRound, LogIn, LogOut, Network, RefreshCw } from 'lucide-react'
import { authNotice, cliServicePrompt, githubNotice } from './account'
import { GitHubAccount } from './GitHubAccount'
import type { AppConfig } from './config'
import type { BrowserAccount } from './useBrowserAccount'

import { messages } from './messages'
import { pageHref } from './locale'
import type { Locale } from './locale'

function CliPrompt({ prompt, copy }: { prompt: string; copy: Record<string, string> }) {
  const [status, setStatus] = useState('')

  async function copyPrompt() {
    try {
      await navigator.clipboard.writeText(prompt)
      setStatus(copy.cliCopied)
    } catch {
      setStatus(copy.cliManual)
    }
  }

  return <details className="cli-prompt">
    <summary>{copy.cliTitle}</summary>
    <textarea aria-label={copy.cliPromptLabel} value={prompt} readOnly rows={7} />
    <button type="button" className="secondary-button" onClick={copyPrompt}><Copy size={15} />{copy.cliCopy}</button>
    <span role="status">{status}</span>
  </details>
}

export function Account({ config, locale, account, serviceChat, changeChat }: {
  config: AppConfig | null; locale: Locale; account: BrowserAccount; serviceChat: boolean; changeChat: () => void
}) {
  const copy = messages(locale, 'account')
  const displayName = config?.name || copy.appFallback
  const agent = config?.agentService
  const prompt = config && cliServicePrompt(copy, location.origin, agent)
  const { session, leaving, error } = account
  const setupDescription = !agent?.catalogSlug ? copy.existingDescription
    : session && !session.hostedNyxID ? copy.hostedSignInRequired
    : session?.user ? copy.addDescription : copy.signInForService
  const [notice, setNotice] = useState(() => authNotice(new URLSearchParams(location.search).get('auth')))
  const [githubOutcome, setGitHubOutcome] = useState(() => githubNotice(new URLSearchParams(location.search).get('github')))

  useEffect(() => {
    const url = new URL(location.href)
    if (url.searchParams.has('auth') || url.searchParams.has('github')) {
      url.searchParams.delete('auth')
      url.searchParams.delete('github')
      history.replaceState(history.state, '', url)
    }
  }, [])

  async function logout() {
    setNotice('')
    setGitHubOutcome('')
    try { await account.logout(); setNotice('signedOut') } catch { /* The session card shows the error. */ }
  }

  return <main className="shell account">
    <header className="account-heading">
      <a className="back-link" href={pageHref(locale, 'problems')}><ArrowLeft size={15} aria-hidden="true" /> {copy.catalog}</a>
      <h1>{copy.title}</h1>
    </header>
    {notice && <p className="notice" role="status">{copy[notice]}</p>}
    {githubOutcome && <p className="notice" role="status">{copy[githubOutcome]}</p>}
    <div className="account-grid">
      <section className="account-card" aria-labelledby="browser-heading">
        <h2 id="browser-heading"><KeyRound aria-hidden="true" />{copy.session}</h2>
        <div className="account-body">
          {error ? <>
            <p role="alert">{copy[error]}</p>
            <button className="secondary-button" onClick={account.refresh}><RefreshCw size={15} /> {copy.check}</button>
          </> : !session ? <p role="status">{copy.checking}</p>
          : session.user ? <>
            <p>{copy.signedIn.replace('{appName}', () => displayName)}</p>
            <dl className="account-details">
              {session.user.name && <><dt>{copy.name}</dt><dd>{session.user.name}</dd></>}
              <dt>{copy.accountId}</dt><dd><code>{session.user.subject}</code></dd>
            </dl>
            <a className="secondary-button" href={pageHref(locale, 'admin')}>{messages(locale, 'permissions').title}</a>
            <button disabled={leaving} className="secondary-button" onClick={logout}><LogOut size={15} />{leaving ? copy.signingOut : copy.signOut}</button>
          </> : session.enabled ? <>
            <p>{copy.signInDescription.replace('{appName}', () => displayName)}</p>
            <a className="primary-button" id="nyxid-sign-in" href={'/api/auth/nyxid/login?' + new URLSearchParams({ lang: locale })}><LogIn size={15} /> {copy.signIn}</a>
          </> : <p>{copy.disabled}</p>}
        </div>
      </section>
      {session?.user && !error && <GitHubAccount key={session.user.subject} locale={locale} subject={session.user.subject} />}
      {(agent || prompt) && <section className="account-card" aria-labelledby="registration-heading">
        <h2 id="registration-heading"><Network aria-hidden="true" />{copy.registration}</h2>
        <div className="account-body">
          {agent && <>
            <p>{setupDescription}</p>
            <div className="account-links">
              {agent.catalogSlug && session?.hostedNyxID && session.user && <form action="/api/auth/nyxid/service" method="post">
                <input type="hidden" name="subject" value={session.user.subject} />
                <input type="hidden" name="lang" value={locale} />
                <button type="submit" className="primary-button">{copy.addService} <ArrowUpRight size={14} /></button>
              </form>}
              <a className="secondary-button" target="_blank" rel="noreferrer"
                href={'https://nyxid.ai/keys?' + new URLSearchParams({ tab: 'nyxid', action: 'setup-agent', ...(agent.catalogSlug ? {} : { service: agent.id }) })}>
                {copy.authorizeKey} <ArrowUpRight size={14} /></a>
            </div>
            {config?.assistant && session?.hostedNyxID && session.user && <>
              <p>{agent.catalogSlug ? copy.chatDescription : copy.existingChatDescription}</p>
              <button className="secondary-button" onClick={changeChat}>{serviceChat ? copy.pageChat : copy.serviceChat}</button>
            </>}
          </>}
          {prompt && <CliPrompt key={prompt} prompt={prompt} copy={copy} />}
        </div>
      </section>}
    </div>
  </main>
}
