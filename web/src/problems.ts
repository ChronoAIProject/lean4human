import { pageHref, type Locale } from './locale.ts'

const proofStatuses = ['unproved', 'proved', 'disproved'] as const
export type ProofStatus = (typeof proofStatuses)[number]
export const statusFilters = [...proofStatuses, 'all'] as const
export type StatusFilter = (typeof statusFilters)[number]

export type ProblemFilters = {
  status: StatusFilter
  q: string
  subjects: string[]
  before?: string
  after?: string
}

type SubjectFields = {
  subjects: string[]
  subjectKeys: string[]
}

export function subjectOptions({ subjects, subjectKeys }: SubjectFields) {
  const repeated = new Set<string>()
  const seen = new Set<string>()
  for (const subject of subjects) {
    if (seen.has(subject)) repeated.add(subject)
    seen.add(subject)
  }
  return subjectKeys.map((key, index) => {
    const label = subjects[index]
    return { key, label: repeated.has(label) ? label + ' (' + key + ')' : label }
  })
}

type Summary = SubjectFields & {
  problemId: string
  title: string
  status: ProofStatus
}

export type ProblemPage = {
  problems: Summary[]
  nextBefore: string | null
  previousAfter: string | null
}

type Reference = { citation: string; locator?: string; url?: string }
export type Proof = {
  proofSha: string
  commitUrl: string
  runUrl: string | null
  pullRequestUrl: string | null
  pullRequestNumber: string | null
  author: { githubId: string; login: string } | null
  runId: string | null
  runAttempt: number | null
}

export type ProblemDetail = Summary & {
  statement: string
  source: string
  assumptions: string
  leanStatement: string
  references: Reference[]
  repository: { id: string; url: string; sourceUrl: string; proofUrl: string; contributionUrl?: string }
  target: { id: string; digest: string; baselineSha: string; sourcePath: string; proofPath: string }
  proofs: Proof[]
  nextProofBefore: string | null
  disproofs: Proof[]
  nextDisproofBefore: string | null
}

type ProblemFormula = {
  problemId: string
  targetId: string
  baselineSha: string
  digest: string
  latex: string
}

export function problemFormula({ problemId, target }: Pick<ProblemDetail, 'problemId' | 'target'>, formulas: readonly ProblemFormula[]) {
  return formulas.find(formula =>
    formula.problemId === problemId &&
    formula.targetId === target.id &&
    formula.baselineSha === target.baselineSha &&
    formula.digest === target.digest
  )?.latex
}

const endpoint = '/api/v1/problems'
const contributionSuffix = '/contribute'
export const maxSubjectFilters = 8
export const maxSubjectBytes = 192
const legacySubjectCharacters = 80

export function validProblemId(value: string): boolean {
  if (value.length > 100) return false
  const parts = /^L4H-(\d{4})(\d{2})(\d{2})-([01]\d|2[0-3])([0-5]\d)([0-5]\d)-[0-9A-F]{4}(?:[0-9A-F]{2}){0,6}-(?=[A-Za-z0-9-]*[A-Za-z])[A-Za-z0-9]+(?:-[A-Za-z0-9]+)*$/.exec(value)
  if (!parts || parts[0] !== value) return false
  const [, year, month, day] = parts
  if (year === '0000') return false
  const iso = `${year}-${month}-${day}`
  const utc = new Date(iso)
  return Number.isFinite(utc.getTime()) && utc.toISOString().startsWith(iso)
}

function canonicalId(value: string | null | undefined): string | undefined {
  return value && validProblemId(value) ? value : undefined
}

export function problemRoute(url: URL) {
  const params = url.searchParams
  const status = params.get('status')
  const filters: ProblemFilters = {
    status: statusFilters.find(filter => filter === status) ?? 'unproved',
    q: (params.get('q') ?? '').trim(),
    subjects: [...new Set(params.getAll('subject').filter(Boolean))].slice(0, maxSubjectFilters),
    before: canonicalId(params.get('before')),
    after: params.has('before') ? undefined : canonicalId(params.get('after')),
  }
  const detail = url.pathname.split('/').slice(3).join('/')
  const contribute = detail.endsWith(contributionSuffix)
  const identifier = canonicalId(contribute ? detail.slice(0, -contributionSuffix.length) : detail)
  return { rawIdentifier: detail || undefined, identifier, contribute, filters }
}

function filterQuery(filters: ProblemFilters, locale?: Locale) {
  const params = new URLSearchParams()
  if (locale) params.set('locale', locale)
  if (filters.status !== 'unproved') params.set('status', filters.status)
  if (filters.q) params.set('q', filters.q)
  for (const subject of filters.subjects) params.append('subject', subject)
  if (filters.before) params.set('before', filters.before)
  if (filters.after) params.set('after', filters.after)
  const query = params.toString()
  return query ? '?' + query : ''
}

export function catalogHref(locale: Locale, filters: ProblemFilters) {
  return pageHref(locale, 'problems') + filterQuery(filters)
}

export function addSubjectFilter(locale: Locale, filters: ProblemFilters, input: string) {
  // Use the same whitespace as the API so valid names containing U+FEFF remain exact.
  const subject = input.replace(/^\p{White_Space}+|\p{White_Space}+$/gu, '')
  if (!subject || filters.subjects.includes(subject) || filters.subjects.length >= maxSubjectFilters) return
  if (/\p{Cc}/u.test(subject) ||
    (new TextEncoder().encode(subject).length > maxSubjectBytes && [...subject].length > legacySubjectCharacters)) return
  return catalogHref(locale, { ...filters, subjects: [...filters.subjects, subject] })
}

export function problemHref(locale: Locale, identifier: string) {
  return pageHref(locale, 'problems') + '/' + encodeURIComponent(identifier)
}

export function contributionHref(locale: Locale, identifier: string) {
  return problemHref(locale, identifier) + contributionSuffix
}

export function contributionPrompt(problem: ProblemDetail, copy: Record<string, string>) {
  const { problemId, repository, target } = problem
  const values: Record<string, string> = {
    problemId, repository: repository.url, targetId: target.id, baselineSha: target.baselineSha,
    sourceUrl: repository.sourceUrl, sourcePath: target.sourcePath, proofPath: target.proofPath,
  }
  const fields = copy.promptFields.replace(/\{(\w+)\}/g, (placeholder, key: string) => values[key] ?? placeholder)
  return [copy.promptIntroduction, fields, copy.promptInstructions].join('\n\n')
}

export class CatalogError extends Error {
  readonly status: number

  constructor(status: number) {
    super('Catalog API returned HTTP ' + status)
    this.status = status
  }
}

async function get<T>(url: string, signal: AbortSignal, request: typeof fetch): Promise<T> {
  const response = await request(url, { signal, headers: { Accept: 'application/json' } })
  if (!response.ok) throw new CatalogError(response.status)
  return response.json() as Promise<T>
}

function validateProofStatus(status: unknown) {
  if (!proofStatuses.some(supported => supported === status)) {
    throw new Error('Catalog API returned an unsupported proof status')
  }
}

export async function browseProblems(locale: Locale, filters: ProblemFilters, signal: AbortSignal, request = fetch) {
  const page = await get<ProblemPage>(endpoint + filterQuery(filters, locale), signal, request)
  for (const problem of page.problems) validateProofStatus(problem?.status)
  return page
}

export async function readVerifiedExample(
  locale: Locale, status: 'proved' | 'disproved', signal: AbortSignal, request = fetch,
) {
  const query = new URLSearchParams({ locale, status, limit: '1' })
  const page = await get<ProblemPage>(endpoint + '?' + query, signal, request)
  const example = page.problems[0]
  if (!example) return null
  if (example.status !== status || !validProblemId(example.problemId) ||
    typeof example.title !== 'string' || !Array.isArray(example.subjects)) {
    throw new Error('Catalog API returned an invalid verified example')
  }
  return example
}

export async function readProblem(
  locale: Locale, identifier: string, signal: AbortSignal, cursors?: { proofBefore: string } | { disproofBefore: string }, request = fetch,
) {
  const query = new URLSearchParams({ locale, ...cursors })
  const problem = await get<ProblemDetail>(endpoint + '/' + encodeURIComponent(identifier) + '?' + query, signal, request)
  validateProofStatus(problem?.status)
  return problem
}

export async function readSubjects(locale: Locale, selected: string[], signal: AbortSignal, request = fetch) {
  const query = new URLSearchParams({ locale })
  for (const key of selected) query.append('subject', key)
  return subjectOptions(await get<SubjectFields>(endpoint + '/subjects?' + query, signal, request))
}
