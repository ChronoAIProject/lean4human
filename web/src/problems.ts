import { pageHref, type Locale } from './locale.ts'

export type ProofStatus = 'unproved' | 'proved' | 'disproved' | 'conflicting'
export type StatusFilter = ProofStatus | 'all'
export const statusFilters: StatusFilter[] = ['unproved', 'proved', 'disproved', 'conflicting', 'all']

export type ProblemFilters = {
  status: StatusFilter
  q: string
  subjects: string[]
  before?: string
  after?: string
}

type Summary = (
  { problemId: string; number?: string | null } |
  { problemId?: null; number: string }
) & {
  title: string
  status: ProofStatus
  subjects: string[]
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

const endpoint = '/api/v1/problems'
const maximumNumber = '9223372036854775807'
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

function validIdentifier(value: string | null): string | undefined {
  if (!value || value.length > 120) return undefined
  if (validProblemId(value)) return value
  const number = value.replace(/^L4H-/i, '').replace(/^0+/, '')
  if (!number || !/^[1-9][0-9]{0,18}$/.test(number)) return undefined
  if (number.length === maximumNumber.length && number > maximumNumber) return undefined
  return number
}

export function problemRoute(url: URL) {
  const params = url.searchParams
  const status = params.get('status')
  const filters: ProblemFilters = {
    status: statusFilters.find(filter => filter === status) ?? 'unproved',
    q: (params.get('q') ?? '').trim(),
    subjects: [...new Set(params.getAll('subject').filter(Boolean))].slice(0, maxSubjectFilters),
    before: validIdentifier(params.get('before')),
    after: params.has('before') ? undefined : validIdentifier(params.get('after')),
  }
  const rawIdentifier = url.pathname.split('/').slice(3).join('/') || undefined
  return { rawIdentifier, identifier: validIdentifier(rawIdentifier ?? null), filters }
}

function filterQuery(filters: ProblemFilters) {
  const params = new URLSearchParams()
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

export function problemLabel(identifier: string) {
  return /^[0-9]+$/.test(identifier) ? 'L4H-' + identifier.padStart(6, '0') : identifier
}

export function problemHref(locale: Locale, identifier: string) {
  return pageHref(locale, 'problems') + '/' + encodeURIComponent(validIdentifier(identifier) ?? identifier)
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

export function browseProblems(filters: ProblemFilters, signal: AbortSignal, request = fetch) {
  return get<ProblemPage>(endpoint + filterQuery(filters), signal, request)
}

export function readProblem(
  identifier: string, signal: AbortSignal, cursors?: { proofBefore: string } | { disproofBefore: string }, request = fetch,
) {
  const query = cursors ? '?' + new URLSearchParams(cursors) : ''
  return get<ProblemDetail>(endpoint + '/' + encodeURIComponent(identifier) + query, signal, request)
}

export function readSubjects(signal: AbortSignal, request = fetch) {
  return get<{ subjects: string[] }>(endpoint + '/subjects', signal, request)
}
