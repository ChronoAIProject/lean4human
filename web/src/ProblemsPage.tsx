import { useEffect, useRef, useState } from 'react'
import type { FormEvent } from 'react'
import {
  ArrowDown, ArrowLeft, ArrowRight, ArrowUpRight, BookOpen, CircleCheck,
  CircleDashed, CircleX, Code2, Copy, GitCommitHorizontal, LibraryBig, Search, X,
} from 'lucide-react'
import { messages } from './messages'
import { navigateTo, pageHref, type Locale } from './locale'
import problemFormulas from './problemFormulas.json'
import {
  addSubjectFilter, browseProblems, CatalogError, catalogHref, contributionHref, contributionPrompt, maxSubjectBytes, maxSubjectFilters,
  problemFormula, problemHref, problemRoute, readProblem, readSubjects, statusFilters,
} from './problems'
import type { ProblemDetail, ProblemFilters, ProblemPage, Proof, ProofStatus, StatusFilter } from './problems'
import './problems.css'

const statusIcons: Record<StatusFilter, typeof CircleCheck> = {
  unproved: CircleDashed, proved: CircleCheck, disproved: CircleX, all: LibraryBig,
}

function Status({ status, text }: { status: ProofStatus; text: string }) {
  const Icon = statusIcons[status]
  return <span className="problem-status" data-status={status}><Icon size={14} aria-hidden="true" />{text}</span>
}

function useCatalogRequest<T>(load: (signal: AbortSignal) => Promise<T>) {
  const [result, setResult] = useState<{ data: T } | { error: unknown }>()
  const [attempt, setAttempt] = useState(0)
  useEffect(() => {
    const request = new AbortController()
    void load(request.signal).then(
      data => { if (!request.signal.aborted) setResult({ data }) },
      error => { if (!request.signal.aborted) setResult({ error }) },
    )
    return () => request.abort()
  }, [load, attempt])
  const retry = () => { setResult(undefined); setAttempt(n => n + 1) }
  return { result, retry }
}

export function ProblemsPage({ locale, url }: { locale: Locale; url: URL }) {
  const route = problemRoute(url)
  if (route.rawIdentifier !== undefined) {
    return <ProblemArticle key={url.pathname} identifier={route.identifier} locale={locale} contribute={route.contribute} />
  }
  return <ProblemIndex locale={locale} filters={route.filters} />
}

function ProblemIndex({ locale, filters }: { locale: Locale; filters: ProblemFilters }) {
  const t = messages(locale, 'problems')
  const results = useRef<HTMLElement>(null)
  const [available, setAvailable] = useState<string[]>([])
  useEffect(() => {
    const request = new AbortController()
    void readSubjects(request.signal).then(
      data => { if (!request.signal.aborted) setAvailable(data.subjects) },
      () => { /* Exact subject entry remains available. */ },
    )
    return () => request.abort()
  }, [])
  const start = { ...filters, before: undefined, after: undefined }
  const activeQuery = catalogHref(locale, filters)
  return <main className="problem-index catalog-frame">
    <header className="catalog-heading">
      <div>
        <h1 id="catalog-title">{t.title}</h1>
        <p>{t.intro}</p>
      </div>
      <div className="catalog-discovery">
        <SearchForm key={filters.q} locale={locale} filters={start} />
        <button className="catalog-jump" onClick={() => {
          results.current?.focus({ preventScroll: true })
          results.current?.scrollIntoView({ block: 'start' })
        }}>{t.browse} <ArrowDown size={15} aria-hidden="true" /></button>
      </div>
    </header>
    <div className="catalog-grid">
      <aside className="catalog-filters" aria-label={t.filters}>
        <h2>{t.status}</h2>
        <nav aria-label={t.status}>
          {statusFilters.map(status => {
            const Icon = statusIcons[status]
            return <a key={status} href={catalogHref(locale, { ...start, status })}
              aria-current={filters.status === status ? 'true' : undefined}>
              <Icon size={16} aria-hidden="true" />{t[status]}
            </a>
          })}
        </nav>
        <SubjectPicker key={JSON.stringify(filters.subjects)} locale={locale} filters={start} available={available} />
      </aside>
      <section className="catalog-results" tabIndex={-1} ref={results} aria-labelledby="catalog-results-title">
        <h2 id="catalog-results-title">{t.index}</h2>
        <CatalogResults key={activeQuery} locale={locale} filters={filters} />
      </section>
    </div>
  </main>
}

function SearchForm({ locale, filters }: { locale: Locale; filters: ProblemFilters }) {
  const t = messages(locale, 'problems')
  const [query, setQuery] = useState(filters.q)
  function search(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    navigateTo(catalogHref(locale, { ...filters, q: query.trim() }))
  }
  return <form className="catalog-search" onSubmit={search} role="search" aria-label={t.search}>
    <Search size={18} aria-hidden="true" />
    <input type="search" aria-label={t.searchHint} placeholder={t.searchHint}
      maxLength={120} value={query} onChange={event => setQuery(event.target.value)} />
    <button type="submit">{t.search}</button>
  </form>
}

function SubjectPicker({ locale, filters, available }: {
  locale: Locale; filters: ProblemFilters; available: string[]
}) {
  const t = messages(locale, 'problems')
  const [subject, setSubject] = useState('')
  const href = addSubjectFilter(locale, filters, subject)
  function add(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (href) navigateTo(href)
  }
  return <div className="catalog-subjects">
    <h2><label htmlFor="catalog-subject">{t.subjects}</label></h2>
    {filters.subjects.length < maxSubjectFilters && <form className="catalog-subject-form" onSubmit={add}>
      <input id="catalog-subject" list="catalog-subject-options" placeholder={t.subjectHint}
        maxLength={maxSubjectBytes} value={subject} onChange={event => setSubject(event.target.value)} />
      <datalist id="catalog-subject-options">
        {available.filter(name => !filters.subjects.includes(name)).map(name => <option key={name} value={name} />)}
      </datalist>
      <button type="submit" disabled={!href}>{t.add}</button>
    </form>}
    {filters.subjects.length > 0 && <ul className="catalog-tags">
      {filters.subjects.map(name => <li key={name}><a
        aria-label={t.remove.replace('{subject}', name)}
        href={catalogHref(locale, { ...filters, subjects: filters.subjects.filter(subject => subject !== name) })}
      >{name}<X size={12} aria-hidden="true" /></a></li>)}
    </ul>}
  </div>
}

function CatalogResults({ locale, filters }: { locale: Locale; filters: ProblemFilters }) {
  const t = messages(locale, 'problems')
  const [load] = useState(() => (signal: AbortSignal) => browseProblems(locale, filters, signal))
  const { result, retry } = useCatalogRequest<ProblemPage>(load)
  const reset: ProblemFilters = { status: 'all', q: '', subjects: [] }
  if (!result) return <div className="catalog-message" role="status"><p>{t.loading}</p></div>
  if ('error' in result) {
    const invalid = result.error instanceof CatalogError && result.error.status === 400
    return <div className="catalog-message" role="alert">
      <h3>{invalid ? t.invalid : t.unavailable}</h3>
      {invalid ? <a href={catalogHref(locale, reset)}>{t.clear} <ArrowRight size={15} aria-hidden="true" /></a>
        : <button onClick={retry}>{t.retry}</button>}
    </div>
  }
  if (!result.data.problems.length) {
    const narrowed = Boolean(filters.q || filters.subjects.length || filters.before || filters.after)
    return <div className="catalog-message" role="status">
      <BookOpen size={24} aria-hidden="true" />
      <h3>{narrowed ? t.noMatches : t[filters.status + 'Empty']}</h3>
      {filters.status !== 'all' || narrowed
        ? <a href={catalogHref(locale, reset)}>{t.viewAll} <ArrowRight size={15} aria-hidden="true" /></a>
        : <p>{t.emptyNote}</p>}
    </div>
  }
  const { problems, previousAfter, nextBefore } = result.data
  return <>
    <ol className="catalog-list" aria-label={t.index}>
      {problems.map(problem => <li className="catalog-row" key={problem.problemId}>
        <a href={problemHref(locale, problem.problemId)} className="catalog-row-link">
          <div>
            <strong>{problem.title}</strong>
            <span className="catalog-identifier">{problem.problemId}</span>
          </div>
          <Status status={problem.status} text={t[problem.status]} />
          <ArrowRight className="catalog-row-arrow" size={17} aria-hidden="true" />
        </a>
        {problem.subjects.length > 0 && <ul className="catalog-tags catalog-row-tags">
          {problem.subjects.map(subject => <li key={subject}><a
            href={catalogHref(locale, { ...filters, subjects: [subject], before: undefined, after: undefined })}
          >{subject}</a></li>)}
        </ul>}
      </li>)}
    </ol>
    {(previousAfter || nextBefore) && <nav className="catalog-pagination" aria-label={t.pagination}>
      {previousAfter && <a href={catalogHref(locale, { ...filters, before: undefined, after: previousAfter })}><ArrowLeft size={15} aria-hidden="true" />{t.previous}</a>}
      {nextBefore && <a href={catalogHref(locale, { ...filters, before: nextBefore, after: undefined })}>{t.next}<ArrowRight size={15} aria-hidden="true" /></a>}
    </nav>}
  </>
}

function ProblemMath({ text, wrap = false }: { text: string; wrap?: boolean }) {
  const paragraph = useRef<HTMLParagraphElement>(null)
  useEffect(() => {
    const element = paragraph.current
    if (!element || !/\$|\\(?:\(|\[)/.test(text)) return

    let active = true
    void Promise.all([
      import('katex/contrib/auto-render'),
      import('katex/dist/katex.min.css'),
    ]).then(([{ default: renderMath }]) => {
      if (!active) return
      renderMath(element, {
        delimiters: [
          { left: '$$', right: '$$', display: true },
          { left: '\\[', right: '\\]', display: true },
          { left: '$', right: '$', display: false },
          { left: '\\(', right: '\\)', display: false },
        ],
        trust: false,
        // Fixed-size parentheses let KaTeX wrap within the generated groups.
        preProcess: wrap
          ? math => math.replaceAll('\\left(', '\\bigl(').replaceAll('\\right)', '\\bigr)')
          : undefined,
      })
    }, () => { /* The original text remains visible if the assets fail to load. */ })
    return () => { active = false }
  }, [text, wrap])

  // KaTeX updates this paragraph's descendants. Replace the node if its input changes.
  const className = wrap ? 'problem-math problem-math--wrap' : 'problem-math'
  return <p key={String(wrap) + text} className={className} ref={paragraph}>{text}</p>
}

function ProblemArticle({ identifier, locale, contribute }: { identifier?: string; locale: Locale; contribute: boolean }) {
  const t = messages(locale, 'problems')
  const [load] = useState(() => (signal: AbortSignal) =>
    identifier ? readProblem(locale, identifier, signal) : Promise.reject(new CatalogError(404)))
  const { result, retry } = useCatalogRequest(load)
  const back = <a className="catalog-back" href={pageHref(locale, 'problems')}><ArrowLeft size={15} aria-hidden="true" />{t.index}</a>
  if (!result || 'error' in result) {
    const missing = result?.error instanceof CatalogError && result.error.status === 404
    return <main className="catalog-frame catalog-article">
      {back}
      <div className="catalog-message" role={result && !missing ? 'alert' : 'status'}>
        <h1>{!result ? t.loading : missing ? t.missing : t.unavailable}</h1>
        {result && !missing && <button onClick={retry}>{t.retry}</button>}
      </div>
    </main>
  }
  const problem = result.data
  if (contribute) return <ProofContribution key={locale} locale={locale} problem={problem} />
  const formula = problemFormula(problem, problemFormulas)
  return <main className="catalog-frame catalog-article">
    {back}
    <header className="problem-title">
      <Status status={problem.status} text={t[problem.status]} />
      <h1>{problem.title}</h1>
      <span className="catalog-identifier">{problem.problemId}</span>
      {problem.subjects.length > 0 && <ul className="catalog-tags">
        {problem.subjects.map(subject => <li key={subject}><a href={catalogHref(locale, { status: 'all', q: '', subjects: [subject] })}>{subject}</a></li>)}
      </ul>}
    </header>
    <div className="problem-detail-grid">
      <div className="problem-paper">
        <section><h2>{t.statement}</h2><ProblemMath text={problem.statement} /></section>
        {problem.assumptions && <section><h2>{t.assumptions}</h2><ProblemMath text={problem.assumptions} /></section>}
        {formula && <section><h2>{t.formula}</h2><ProblemMath text={String.raw`\[${formula}\]`} wrap /></section>}
        <section>
          <h2><Code2 size={19} aria-hidden="true" />{t.lean}</h2>
          <pre tabIndex={0}><code>{problem.leanStatement}</code></pre>
          <a className="catalog-text-link" href={problem.repository.sourceUrl}>{t.pinnedSource}<ArrowUpRight size={15} aria-hidden="true" /></a>
        </section>
        {(problem.source || problem.references.length > 0) && <section>
          <h2>{t.sources}</h2>
          {problem.source && <p>{problem.source}</p>}
          {problem.references.length > 0 && <ol className="problem-references">
            {problem.references.map((reference, index) => <li key={index}>
              {reference.url ? <a className="catalog-text-link" href={reference.url}>{reference.citation}<ArrowUpRight size={14} aria-hidden="true" /></a> : reference.citation}
              {reference.locator && <span>{reference.locator}</span>}
            </li>)}
          </ol>}
        </section>}
      </div>
      <aside className="problem-sidebar">
        <section>
          <h2>{t.participate}</h2>
          <a className="primary-button" href={contributionHref(locale, problem.problemId)}>
            {t.contributeProof}<ArrowRight size={16} aria-hidden="true" />
          </a>
          <a className="catalog-text-link" href={problem.repository.url}>{t.repository}<ArrowUpRight size={15} aria-hidden="true" /></a>
          <dl><dt>{t.baseline}</dt><dd><code>{problem.target.baselineSha}</code></dd></dl>
        </section>
        <ProofHistory locale={locale} problem={problem} />
        {problem.disproofs?.length > 0 && <ProofHistory locale={locale} problem={problem} disproof />}
      </aside>
    </div>
  </main>
}

function ProofContribution({ locale, problem }: { locale: Locale; problem: ProblemDetail }) {
  const t = messages(locale, 'problems')
  const prompt = contributionPrompt(problem, t.promptIntroduction, t.promptInstructions)
  const cloneCommands = [
    'git clone YOUR_FORK_URL lean4human-proof',
    'cd lean4human-proof',
    'git remote add upstream ' + problem.repository.url,
    'git fetch upstream',
    'git remote set-head upstream --auto',
    'git switch -c lean-proof upstream/HEAD',
  ].join('\n')
  const promptField = useRef<HTMLTextAreaElement>(null)
  const [copyStatus, setCopyStatus] = useState('')

  async function copyPrompt() {
    try {
      await navigator.clipboard.writeText(prompt)
      setCopyStatus(t.promptCopied)
    } catch {
      promptField.current?.focus()
      promptField.current?.select()
      setCopyStatus(t.promptSelected)
    }
  }

  return <main className="catalog-frame catalog-article">
    <a className="catalog-back" href={problemHref(locale, problem.problemId)}>
      <ArrowLeft size={15} aria-hidden="true" />{t.backToProblem}
    </a>
    <header className="problem-title">
      <h1>{t.contributeProof}</h1>
      <p className="contribution-problem-name">{problem.title}</p>
      <span className="catalog-identifier">{problem.problemId}</span>
    </header>
    <div className="contribution-grid">
      <section className="contribution-panel" aria-labelledby="agent-heading">
        <h2 id="agent-heading">{t.agentHeading}</h2>
        <p>{t.agentDescription}</p>
        <div className="contribution-copy">
          <button className="primary-button" onClick={() => void copyPrompt()}>
            <Copy size={16} aria-hidden="true" />{t.copyPrompt}
          </button>
          <span role="status">{copyStatus}</span>
        </div>
        <textarea ref={promptField} aria-label={t.agentPrompt} className="contribution-prompt" value={prompt} readOnly rows={12} />
      </section>
      <section className="contribution-panel" aria-labelledby="local-heading">
        <h2 id="local-heading">{t.localHeading}</h2>
        <a className="catalog-text-link" href={problem.repository.url}>
          {t.repository}<ArrowUpRight size={15} aria-hidden="true" />
        </a>
        <ol className="contribution-steps">
          <li>{t.cloneStep}<pre tabIndex={0}><code>{cloneCommands}</code></pre></li>
          <li>{t.solutionStep} <code>{problem.target.proofPath}</code></li>
          <li>{t.pushStep}<pre tabIndex={0}><code>git push -u origin lean-proof</code></pre><p>{t.pullRequestStep}</p></li>
        </ol>
      </section>
    </div>
  </main>
}

function ProofHistory({ locale, problem, disproof = false }: { locale: Locale; problem: ProblemDetail; disproof?: boolean }) {
  const t = messages(locale, 'problems')
  const [proofs, setProofs] = useState<Proof[]>(disproof ? problem.disproofs : problem.proofs)
  const [cursor, setCursor] = useState(disproof ? problem.nextDisproofBefore : problem.nextProofBefore)
  const [loading, setLoading] = useState(false)
  const [failed, setFailed] = useState(false)
  const active = useRef<AbortController | null>(null)
  useEffect(() => () => active.current?.abort(), [])
  async function more() {
    if (!cursor || active.current) return
    const request = new AbortController()
    active.current = request
    setLoading(true)
    setFailed(false)
    try {
      const next = await readProblem(locale, problem.problemId, request.signal,
        disproof ? { disproofBefore: cursor } : { proofBefore: cursor })
      if (request.signal.aborted) return
      setProofs(previous => [...previous, ...(disproof ? next.disproofs : next.proofs)])
      setCursor(disproof ? next.nextDisproofBefore : next.nextProofBefore)
    } catch {
      if (!request.signal.aborted) setFailed(true)
    } finally {
      if (!request.signal.aborted) setLoading(false)
      active.current = null
    }
  }
  return <section>
    <h2>{disproof ? t.disproofHistory : t.history}</h2>
    {proofs.length === 0 ? <p>{t.noProof}</p> : <ul className="problem-history">
      {proofs.map(proof => <li key={proof.proofSha}>
        <a className="catalog-text-link" href={proof.commitUrl} title={proof.proofSha}>
          <GitCommitHorizontal size={16} aria-hidden="true" /><code>{proof.proofSha.slice(0, 12)}</code><ArrowUpRight size={14} aria-hidden="true" />
        </a>
        {proof.runUrl && <a className="catalog-text-link" href={proof.runUrl}>{t.run}<ArrowUpRight size={14} aria-hidden="true" /></a>}
        {proof.pullRequestUrl && <a className="catalog-text-link" href={proof.pullRequestUrl}>{t.pullRequest}<ArrowUpRight size={14} aria-hidden="true" /></a>}
      </li>)}
    </ul>}
    {failed && <p role="alert">{t.unavailable}</p>}
    {cursor && <button className="catalog-more" onClick={() => void more()} disabled={loading}>
      {loading ? t.loading : failed ? t.retry : disproof ? t.moreDisproofs : t.more}
    </button>}
  </section>
}
