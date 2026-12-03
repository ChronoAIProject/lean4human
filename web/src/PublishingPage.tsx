import { useEffect, useMemo, useRef, useState } from 'react'
import { pageHref } from './locale'
import type { Locale } from './locale'
import { messages } from './messages'
import { problemHref } from './problems'
import { draftIdentifierPreview, parseSubjects, publishingApi, PublishingError } from './publishing'
import type { Problem, ProblemContent, ProblemSummary, Reference } from './publishing'
import type { BrowserAccount } from './useBrowserAccount'
import './publishing.css'

const fields = ['title', 'statement', 'source', 'assumptions', 'leanStatement'] as const
const referenceFields = ['citation', 'url', 'locator'] as const
const emptyContent: ProblemContent = {
  title: '', statement: '', source: '', assumptions: '', leanStatement: '', leanInputKind: 'proposition',
  subjects: [], references: [],
}

type Copy = Record<string, string>

export function PublishingPage({ account, locale }: { account: BrowserAccount; locale: Locale }) {
  const copy = messages(locale, 'publishing')
  return <main className="shell publishing">
    <h1>{copy.heading}</h1>
    {account.error ? <><p role="alert">{copy.sessionFailed}</p>
      <button className="secondary-button" onClick={account.refresh}>{copy.retry}</button></>
      : !account.session ? <p role="status">{copy.loading}</p>
      : !account.session.user ? <><p>{copy.signInRequired}</p>
        <a href={pageHref(locale, 'account')} className="primary-button">{copy.account}</a></>
      : <Editor key={account.session.user.subject} copy={copy} locale={locale} subject={account.session.user.subject} />}
  </main>
}

function Editor({ copy, locale, subject }: { copy: Copy; locale: Locale; subject: string }) {
  const api = useMemo(() => publishingApi(subject), [subject])
  const [rows, setRows] = useState<ProblemSummary[] | null>(null)
  const [cursor, setCursor] = useState<string | null>(null)
  const [row, setRow] = useState<Problem>()
  const [content, setContent] = useState<ProblemContent>()
  const [subjects, setSubjects] = useState('')
  const [preview, setPreview] = useState(false)
  const [busy, setBusy] = useState(false)
  const [feedback, setFeedback] = useState('')
  const [error, setError] = useState<Pick<PublishingError, 'code' | 'diagnostic'>>()
  const current = useRef<AbortController | null>(null)

  function fail(cause: unknown) {
    if (cause instanceof PublishingError) {
      if (cause.publication) update(cause.publication)
      if (cause.status === 401 || cause.status === 403 || cause.code === 'account_changed') {
        setRows(null)
        setContent(undefined)
        setRow(undefined)
      }
      if (cause.status === 400 && cause.code === 'invalid_lean_target') setPreview(false)
      setError({ code: cause.code, diagnostic: cause.diagnostic })
    } else {
      setError({ code: 'requestFailed' })
    }
  }

  useEffect(() => {
    const request = new AbortController()
    api.list(request.signal).then(page => {
      if (request.signal.aborted) return
      setRows(page.problems)
      setCursor(page.nextCursor)
    }).catch(cause => { if (!request.signal.aborted) fail(cause) })
    return () => {
      request.abort()
      current.current?.abort()
    }
  }, [api])

  async function run(action: (signal: AbortSignal) => Promise<void>) {
    if (current.current) return
    const request = new AbortController()
    current.current = request
    setBusy(true)
    setFeedback('')
    setError(undefined)
    try {
      await action(request.signal)
    } catch (cause) {
      if (!request.signal.aborted) fail(cause)
    } finally {
      current.current = null
      if (!request.signal.aborted) setBusy(false)
    }
  }

  function select(next?: Problem) {
    setRow(next)
    setContent(next?.content ?? emptyContent)
    setSubjects(next?.content.subjects.join('\n') ?? '')
    setPreview(false)
    setError(undefined)
    setFeedback('')
  }

  function update(next: Problem, message = '') {
    select(next)
    setRows(previous => previous?.some(entry => entry.id === next.id)
      ? previous.map(entry => entry.id === next.id ? next : entry)
      : [next, ...previous ?? []])
    setFeedback(message)
  }

  async function load(signal: AbortSignal, before?: string) {
    const page = await api.list(signal, before)
    if (signal.aborted) return
    setRows(previous => before ? [...previous ?? [], ...page.problems] : page.problems)
    setCursor(page.nextCursor)
  }

  async function open(signal: AbortSignal, id: string) {
    const next = await api.open(signal, id)
    if (!signal.aborted) update(next)
  }

  const dirty = content !== row?.content || subjects !== row?.content.subjects.join('\n')
  const draft = !row || row.stage === 'draft'
  const identifier = row?.problemId
  const identifierPreview = draft && content ? draftIdentifierPreview(content, row?.id) : undefined
  const invalidSlug = Boolean(content?.statementSlug && !identifierPreview?.valid && draft)
  const publicLink = row?.stage === 'ready' && identifier
    ? new URL(problemHref(locale, identifier), window.location.origin).href
    : undefined
  const canPublish = row?.stage === 'draft' && !dirty && row.content.title.trim() &&
    row.content.statement.trim() && row.content.leanStatement.trim() && identifierPreview?.candidate
  const canRecover = row && identifier && row.publishedRevision !== null &&
    (row.stage === 'queued' || row.stage === 'provisioning' || row.stage === 'failed')
  const progress = row?.provisioning
  const repository = row?.repository

  async function copyText(value: string) {
    setError(undefined)
    setFeedback('')
    try {
      await navigator.clipboard.writeText(value)
      setFeedback('copied')
    } catch {
      setError({ code: 'copyFailed' })
    }
  }

  function changeReference(index: number, field: keyof Reference, value: string) {
    setContent(previous => previous && {
      ...previous,
      references: previous.references.map((reference, i) => i === index ? { ...reference, [field]: value } : reference),
    })
  }

  return <>
    {error && <div role="alert">
      <p>{copy[error.code] ?? copy.requestFailed}</p>
      {error.diagnostic && <pre>{error.diagnostic}</pre>}
    </div>}
    {feedback && <p role="status">{copy[feedback]}</p>}
    {!rows ? error
      ? <button className="secondary-button" disabled={busy} onClick={() => void run(load)}>{copy.retry}</button>
      : <p role="status">{copy.loading}</p>
      : <div className="publishing-layout">
        <section className="publishing-list" aria-label={copy.problems}>
          <button className="secondary-button" disabled={busy} onClick={() => select()}>{copy.newDraft}</button>
          {rows.length === 0 && <p>{copy.empty}</p>}
          <ul>{rows.map(entry => <li key={entry.id}>
            <button type="button" disabled={busy} aria-pressed={row?.id === entry.id}
              onClick={() => void run(signal => open(signal, entry.id))}>
              <strong>{entry.title || copy.untitled}</strong>
              <span>{[entry.problemId, copy[entry.stage]].filter(Boolean).join(' · ')}</span>
            </button>
          </li>)}</ul>
          {cursor && <button className="secondary-button" disabled={busy}
            onClick={() => void run(signal => load(signal, cursor))}>{copy.more}</button>}
        </section>
        {content && <section className="publishing-editor">
          <header className="publishing-actions">
            <h2>{identifier ?? copy.draft}</h2>
            {row && <span>{copy[row.stage]}</span>}
            {row && <button className="secondary-button" disabled={busy}
              onClick={() => void run(signal => open(signal, row.id))}>{copy.reload}</button>}
            {canRecover && <button className="primary-button" disabled={busy || dirty}
              onClick={() => void run(async signal => {
                const next = await api.recover(signal, row.id)
                if (!signal.aborted) update(next, 'recovered')
              })}>{copy.recover}</button>}
          </header>
          {row?.stage === 'queued' && <p>{copy.queuedHelp}</p>}
          {row?.stage !== 'ready' && progress?.step && <p>{copy[progress.step] ?? progress.step}</p>}
          {progress?.errorCode && <div role="alert">
            <p>{copy[progress.errorCode] ?? progress.errorCode}</p>
            {progress.httpStatus && <p>{copy.githubStatus.replace('{status}', String(progress.httpStatus))}</p>}
            {progress.requestId && <p>{copy.githubRequestId} <code>{progress.requestId}</code></p>}
          </div>}
          <div className="publishing-actions">
            {repository?.url && <a href={repository.url}>{copy.repository}</a>}
            {repository?.publicationUrl && <a href={repository.publicationUrl}>{copy.publicationInput}</a>}
            {repository?.url && repository.initialCommitSha && /^[0-9a-f]{40}([0-9a-f]{24})?$/.test(repository.initialCommitSha) &&
              <a href={repository.url + '/commit/' + repository.initialCommitSha}>{copy.initialCommit}</a>}
            {identifier && <button type="button" className="secondary-button" onClick={() => void copyText(identifier)}>
              {copy.copyIdentifier}
            </button>}
            {publicLink && <>
              <a href={publicLink}>{copy.publicProblem}</a>
              <button type="button" className="secondary-button" onClick={() => void copyText(publicLink)}>{copy.copyPublicLink}</button>
            </>}
          </div>
          {preview && row ? <div className="publishing-preview">
            <h3>{copy.preview}</h3>
            {identifierPreview?.candidate && <div>
              <p>{copy.identifierPreview}</p>
              <pre>{identifierPreview.candidate}</pre>
            </div>}
            <dl>{fields.map(field => <div key={field}>
              <dt>{field === 'leanStatement' ? copy[row.content.leanInputKind] : copy[field]}</dt>
              <dd><pre>{row.content[field] || copy.blank}</pre></dd>
            </div>)}</dl>
            <button type="button" className="secondary-button" disabled={busy} onClick={() => setPreview(false)}>{copy.back}</button>
          </div> : <form onSubmit={event => {
            event.preventDefault()
            void run(async signal => {
              const next = await api.save(signal, { ...content, subjects: parseSubjects(subjects) }, row)
              if (!signal.aborted) update(next, 'saved')
            })
          }}>
            <fieldset disabled={busy}>
              <label>{copy.title}
                <input value={content.title} onChange={event => setContent({ ...content, title: event.target.value })} />
              </label>
              {draft && identifierPreview && <label>{copy.statementSlug}
                <input value={content.statementSlug ?? ''} placeholder={identifierPreview.slug}
                  pattern="[A-Za-z0-9]+(?:\x2d[A-Za-z0-9]+)*" autoCapitalize="off" spellCheck={false}
                  aria-describedby="statement-slug-help" aria-invalid={invalidSlug}
                  onChange={event => setContent({ ...content, statementSlug: event.target.value || undefined })} />
                <span id="statement-slug-help">{copy.statementSlugHelp}</span>
                {identifierPreview.remaining >= 0
                  ? <span>{copy.slugRemaining.replace('{count}', String(identifierPreview.remaining))}</span>
                  : <span role="status">{copy.statement_slug_too_long}</span>}
              </label>}
              {(['statement', 'source', 'assumptions'] as const).map(field => <label key={field}>{copy[field]}
                <textarea value={content[field]} readOnly={!draft} rows={3}
                  onChange={event => setContent({ ...content, [field]: event.target.value })} />
              </label>)}
              {draft && <label>{copy.leanInputKind}
                <select value={content.leanInputKind} onChange={event => {
                  const leanInputKind = event.target.value === 'file' ? 'file' : 'proposition'
                  setContent({ ...content, leanInputKind })
                }}>
                  <option value="proposition">{copy.proposition}</option>
                  <option value="file">{copy.file}</option>
                </select>
              </label>}
              {draft && content.leanInputKind === 'file' && <label>{copy.chooseLeanFile}
                <input type="file" accept=".lean" onChange={event => {
                  const file = event.currentTarget.files?.[0]
                  event.currentTarget.value = ''
                  if (!file) return
                  void run(async signal => {
                    try {
                      if (file.size > 64 * 1024) throw new Error('Lean file too large')
                      const leanStatement = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true })
                        .decode(await file.arrayBuffer())
                      if (!signal.aborted) setContent({ ...content, leanStatement })
                    } catch {
                      if (!signal.aborted) setError({ code: 'leanFileFailed' })
                    }
                  })
                }} />
              </label>}
              <label>{draft ? copy.leanStatement : copy[content.leanInputKind]}
                <textarea value={content.leanStatement} readOnly={!draft} rows={7} className="publishing-lean"
                  onChange={event => setContent({ ...content, leanStatement: event.target.value })} />
                {draft && <span>{copy[content.leanInputKind + 'Help']}</span>}
              </label>
              <label>{copy.subjects}<textarea rows={3} value={subjects} onChange={event => setSubjects(event.target.value)} />
                <span>{copy.subjectHelp}</span>
              </label>
              <fieldset>
                <legend>{copy.references}</legend>
                <p>{copy.referenceHelp}</p>
                {content.references.map((reference, index) => <fieldset className="publishing-reference" key={index}>
                  <legend>{copy.reference.replace('{number}', String(index + 1))}</legend>
                  {referenceFields.map(field => <label key={field}>{copy[field]}
                    <input type={field === 'url' ? 'url' : 'text'} value={reference[field] ?? ''}
                      onChange={event => changeReference(index, field, event.target.value)} />
                  </label>)}
                  <button type="button" className="secondary-button" onClick={() =>
                    setContent({ ...content, references: content.references.filter((_, i) => i !== index) })
                  }>{copy.removeReference}</button>
                </fieldset>)}
                <button type="button" className="secondary-button" disabled={content.references.length >= 32}
                  onClick={() => setContent({ ...content, references: [...content.references, { citation: '' }] })}
                >{copy.addReference}</button>
              </fieldset>
              <div className="publishing-actions">
                <button type="submit" className="primary-button" disabled={!dirty || invalidSlug}>{draft ? copy.saveDraft : copy.saveMetadata}</button>
                {draft && <button type="button" className="secondary-button" disabled={!canPublish} onClick={() => {
                  setError(undefined)
                  setFeedback('')
                  setPreview(true)
                }}>{copy.preview}</button>}
              </div>
              {draft && !canPublish && <p>{copy.previewHelp}</p>}
            </fieldset>
          </form>}
          {preview && canPublish && row && <>
            <p>{copy.publishHelp}</p>
            <button type="button" className="primary-button" disabled={busy}
              onClick={() => void run(async signal => {
                const next = await api.publish(signal, row)
                if (!signal.aborted) update(next, 'published')
              })}>{copy.publish}</button>
          </>}
        </section>}
      </div>}
  </>
}
