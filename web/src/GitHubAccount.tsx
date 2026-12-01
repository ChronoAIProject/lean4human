import { useEffect, useState } from 'react'
import { Link2, RefreshCw, Unlink2 } from 'lucide-react'
import { requestGitHubAccount, type GitHubAccountStatus } from './account'
import type { Locale } from './locale'
import { messages } from './messages'

export function GitHubAccount({ locale, subject }: { locale: Locale; subject: string }) {
  const copy = messages(locale, 'account')
  const [status, setStatus] = useState<GitHubAccountStatus | null>(null)
  const [error, setError] = useState('')
  const [working, setWorking] = useState(false)
  const [attempt, setAttempt] = useState(0)

  useEffect(() => {
    const controller = new AbortController()
    void requestGitHubAccount('status', subject, { signal: controller.signal }).then(next => {
      if (!controller.signal.aborted) setStatus(next)
    }).catch(cause => {
      if (!controller.signal.aborted) {
        setError(cause instanceof Error && cause.message === 'reauthentication_required' ? 'githubReauth' : 'githubLoadError')
      }
    })
    return () => controller.abort()
  }, [attempt, subject])

  function refresh() {
    setStatus(null)
    setError('')
    setAttempt(previous => previous + 1)
  }

  async function change(action: 'start' | 'unlink') {
    if (!status) return
    setWorking(true)
    setError('')
    try {
      if (action === 'start') {
        location.assign(await requestGitHubAccount('start', subject, { locale }))
        return
      }
      await requestGitHubAccount('unlink', subject)
      setStatus({ ...status, identity: null })
    } catch {
      setError(action === 'start' ? 'githubStartError' : 'githubUnlinkError')
      if (action === 'unlink') setStatus(null)
    } finally {
      setWorking(false)
    }
  }

  return <section className="account-card" aria-labelledby="github-heading">
    <span className="resource-icon tone-blue"><Link2 size={20} /></span>
    <h2 id="github-heading">{copy.githubTitle}</h2>
    {error && <p role="alert">{copy[error]}</p>}
    {!status ? (error === 'githubReauth'
      ? <a className="primary-button" href={'/api/auth/nyxid/login?' + new URLSearchParams({ lang: locale })}>{copy.signIn}</a>
      : error
        ? <button className="secondary-button" onClick={refresh}><RefreshCw size={15} /> {copy.githubRetry}</button>
        : <p role="status">{copy.githubChecking}</p>)
      : status.identity ? <>
        <p>{copy.githubLinked}</p>
        <dl className="account-details">
          <dt>{copy.githubLogin}</dt><dd>@{status.identity.login}</dd>
          <dt>{copy.githubId}</dt><dd><code>{status.identity.githubId}</code></dd>
        </dl>
        <button className="secondary-button" disabled={working} aria-busy={working} onClick={() => void change('unlink')}><Unlink2 size={15} /> {copy.githubUnlink}</button>
        {status.enabled && <div>
          <button className="secondary-button" disabled={working} onClick={() => void change('start')}><RefreshCw size={15} /> {copy.githubRefreshLogin}</button>
        </div>}
      </> : status.enabled ? <>
        <p>{copy.githubDescription}</p>
        <button className="primary-button" disabled={working} aria-busy={working} onClick={() => void change('start')}><Link2 size={15} /> {copy.githubConnect}</button>
      </> : <p>{copy.githubUnavailable}</p>}
  </section>
}
