export type ProofStatus = 'unproved' | 'proved'
export type StatusFilter = ProofStatus | 'all'

export type ProblemFilters = {
  status: StatusFilter
  q: string
  subjects: string[]
  before?: string
  after?: string
}

type Summary = {
  number: string
  researchId?: string
  formalVersionId?: string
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
export type Proof = { proofSha: string; commitUrl: string; runUrl: string | null }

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
}

const endpoint = '/api/v1/problems'
const maximumNumber = '9223372036854775807'
const claimId = /^l4h:1:1(?:\.[1-9][0-9]*)*:claim:[1-9][0-9]*$/
const formalVersionId = /^l4h:1:1(?:\.[1-9][0-9]*)*:formal:[1-9][0-9]*@[1-9][0-9]*$/
export const maxSubjectFilters = 8
export const maxSubjectBytes = 192
const legacySubjectCharacters = 80

function validNumber(value: string | null): string | undefined {
  const number = value?.replace(/^0+/, '')
  if (!number || !/^[1-9][0-9]{0,18}$/.test(number)) return undefined
  if (number.length === maximumNumber.length && number > maximumNumber) return undefined
  return number
}

export function isClaimId(value: unknown): boolean {
  return typeof value === 'string' && claimId.test(value)
}

export function isFormalVersionId(value: unknown): boolean {
  return typeof value === 'string' && formalVersionId.test(value)
}

function seekCursor(value: string | null) {
  return value && /^id:[0-9a-f]{24}$/.test(value) ? value : validNumber(value)
}

function readIdentifier(segment: string) {
  let id: string
  try { id = decodeURIComponent(segment) } catch { return undefined }
  if (isClaimId(id)) return id
  if (/^l4h-/i.test(id)) return validNumber(id.slice(4)) ? id : undefined
  return validNumber(id)
}

export function problemRoute(hash: string) {
  const [path, query] = hash.slice(1).split('?', 2)
  const params = new URLSearchParams(query)
  const status = params.get('status')
  const filters: ProblemFilters = {
    status: status === 'all' || status === 'proved' ? status : 'unproved',
    q: (params.get('q') ?? '').trim(),
    subjects: [...new Set(params.getAll('subject').filter(Boolean))].slice(0, maxSubjectFilters),
    before: seekCursor(params.get('before')),
    after: params.has('before') ? undefined : seekCursor(params.get('after')),
  }
  const segment = path.startsWith('problems/') ? path.slice('problems/'.length) : undefined
  const identifier = segment === undefined ? undefined : readIdentifier(segment)
  return { detail: segment !== undefined, identifier, filters }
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

export function catalogHash(filters: ProblemFilters) {
  return '#problems' + filterQuery(filters)
}

export function addSubjectFilter(filters: ProblemFilters, input: string) {
  // Use the same whitespace as the API so valid names containing U+FEFF remain exact.
  const subject = input.replace(/^\p{White_Space}+|\p{White_Space}+$/gu, '')
  if (!subject || filters.subjects.includes(subject) || filters.subjects.length >= maxSubjectFilters) return
  if (/\p{Cc}/u.test(subject) ||
    (new TextEncoder().encode(subject).length > maxSubjectBytes && [...subject].length > legacySubjectCharacters)) return
  return catalogHash({ ...filters, subjects: [...filters.subjects, subject] })
}

export function problemLabel(identifier: string) {
  return /^[0-9]+$/.test(identifier) ? 'L4H-' + identifier.padStart(6, '0') : identifier
}

export function problemHash(identifier: string) {
  return '#problems/' + encodeURIComponent(identifier)
}

export function problemLocation(locale: string, identifier: string) {
  return '/' + locale + '/' + problemHash(identifier)
}

export function researchLocation(identifier: string) {
  return '/api/v1/research/' + encodeURIComponent(identifier)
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

export function readProblem(identifier: string, signal: AbortSignal, before?: string, request = fetch) {
  const query = before ? '?' + new URLSearchParams({ proofBefore: before }) : ''
  return get<ProblemDetail>(endpoint + '/' + encodeURIComponent(identifier) + query, signal, request)
}

export function readSubjects(signal: AbortSignal, request = fetch) {
  return get<{ subjects: string[] }>(endpoint + '/subjects', signal, request)
}
