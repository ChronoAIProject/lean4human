import { useEffect, useState } from 'react'
import { readContributions, type ContributionPage } from './account'
import type { Locale } from './locale'
import { messages } from './messages'
import { problemLabel, problemLocation, researchLocation } from './problems'

export function AccountContributions({ locale, subject, githubId, bindingChanged }: {
  locale: Locale; subject: string; githubId: string; bindingChanged: () => void
}) {
  const copy = messages(locale, 'account')
  const [cursors, setCursors] = useState<(string | undefined)[]>([undefined])
  const [page, setPage] = useState<ContributionPage | null>(null)
  const [failed, setFailed] = useState(false)
  const [attempt, setAttempt] = useState(0)
  const cursor = cursors.at(-1)
  const next = page?.nextCursor

  useEffect(() => {
    const controller = new AbortController()
    void readContributions(subject, githubId, { cursor, signal: controller.signal }).then(result => {
      if (!controller.signal.aborted) setPage(result)
    }).catch(cause => {
      if (controller.signal.aborted) return
      if (cause instanceof Error && cause.message === 'github_binding_changed') {
        bindingChanged()
      } else {
        setFailed(true)
      }
    })
    return () => controller.abort()
  }, [subject, githubId, cursor, attempt, bindingChanged])

  function goTo(nextCursors: (string | undefined)[]) {
    setPage(null)
    setFailed(false)
    setCursors(nextCursors)
  }

  return <section className="account-card account-contributions" aria-labelledby="account-contributions-heading">
    <h2 id="account-contributions-heading">{copy.contributionsTitle}</h2>
    {failed ? <>
      <p role="alert">{copy.contributionsError}</p>
      <button className="secondary-button" onClick={() => { setFailed(false); setAttempt(value => value + 1) }}>
        {copy.contributionsRetry}
      </button>
    </> : !page ? <p role="status">{copy.contributionsLoading}</p>
      : page.contributions.length === 0 ? <p>{copy.contributionsEmpty}</p>
        : <ul className="account-contribution-list">
          {page.contributions.map(row => <li key={row.repositoryId + ':' + row.pullRequestNumber}>
            <a href={problemLocation(locale, row.researchId ?? row.problemNumber)}>
              {problemLabel(row.researchId ?? row.problemNumber)} · {row.problemTitle}
            </a>
            <div className="account-contribution-links">
              {row.formalVersionId &&
                <a href={researchLocation(row.formalVersionId)}><code>{row.formalVersionId}</code></a>}
              <a href={row.pullRequestUrl}>{copy.contributionPr.replace('{number}', row.pullRequestNumber)}</a>
              <a href={row.commitUrl}>{copy.contributionCommit} <code>{row.proofSha}</code></a>
              <a href={row.runUrl}>{copy.contributionRun}</a>
            </div>
          </li>)}
        </ul>}
    {(cursors.length > 1 || next) && <nav className="account-contribution-links" aria-label={copy.contributionsTitle}>
      {cursors.length > 1 && <button className="secondary-button" onClick={() => goTo(cursors.slice(0, -1))}>
        {copy.contributionsPrevious}
      </button>}
      {next && <button className="secondary-button" onClick={() => goTo([...cursors, next])}>
        {copy.contributionsNext}
      </button>}
    </nav>}
  </section>
}
