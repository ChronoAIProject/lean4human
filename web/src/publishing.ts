export type Reference = { citation: string; url?: string; locator?: string }

export type ProblemContent = {
  title: string
  statementSlug?: string | null
  statement: string
  source: string
  assumptions: string
  leanStatement: string
  leanInputKind: 'file' | 'proposition'
  subjects: string[]
  references: Reference[]
}

export type ProblemStage = 'draft' | 'queued' | 'provisioning' | 'ready' | 'failed'

export type ProblemSummary = {
  id: string
  revision: number
  problemId: string | null
  stage: ProblemStage
  title: string
}

export type Problem = ProblemSummary & {
  content: ProblemContent
  publishedRevision: number | null
  provisioning: {
    step: string | null
    errorCode: string | null
    httpStatus: number | null
    requestId: string | null
  } | null
  repository: {
    id: string | null
    url: string | null
    defaultBranch: string | null
    initialCommitSha: string | null
    publicationUrl: string | null
  } | null
}
export type ProblemPage = { problems: ProblemSummary[]; nextCursor: string | null }

export class PublishingError extends Error {
  readonly status: number
  readonly code: string
  readonly publication?: Problem
  readonly diagnostic?: string

  constructor(status: number, code: string, publication?: Problem, diagnostic?: string) {
    super(code)
    this.status = status
    this.code = code
    this.publication = publication
    this.diagnostic = diagnostic
  }
}

export function parseSubjects(value: string): string[] {
  return value.split(/\r?\n/).map(line => line.trim()).filter(Boolean)
}

const maxStatementSlugLength = 100 - 'L4H-YYYYMMDD-HHMMSS-0000000000000000-'.length
const statementSlugPattern = /^[A-Za-z0-9]+(?:-[A-Za-z0-9]+)*$/

export function draftIdentifierPreview(
  { title, statementSlug }: Pick<ProblemContent, 'title' | 'statementSlug'>,
  draftId?: string,
) {
  const words = Array.from(title).every(char => char.charCodeAt(0) < 128) ? title.match(/[A-Za-z0-9]+/g) : null
  const slug = statementSlug || (words ?? []).map(word => word[0].toUpperCase() + word.slice(1)).join('')
  const remaining = maxStatementSlugLength - slug.length
  const valid = remaining >= 0 && /[A-Za-z]/.test(slug) && statementSlugPattern.exec(slug)?.[0] === slug
  let candidate = null
  if (valid && draftId && /^[0-9a-f]{24}$/i.test(draftId)) {
    const iso = new Date(parseInt(draftId.slice(0, 8), 16) * 1000).toISOString()
    const date = iso.slice(0, 10).replaceAll('-', '')
    const clock = iso.slice(11, 19).replaceAll(':', '')
    const suffix = draftId.slice(-4).toUpperCase()
    candidate = `L4H-${date}-${clock}-${suffix}-${slug}`
  }
  return { slug, remaining, valid, candidate }
}

export function publishingApi(subject: string, request: typeof fetch = fetch) {
  async function call<T>(path: string, signal: AbortSignal, method = 'GET', body?: unknown): Promise<T> {
    const headers: Record<string, string> = {
      Accept: 'application/json',
      'X-Chrono-Expected-Subject': encodeURIComponent(subject),
    }
    if (body !== undefined) headers['Content-Type'] = 'application/json'
    const response = await request('/api/v1/admin/problems' + path, {
      method, credentials: 'same-origin', cache: 'no-store', headers, signal,
      body: body === undefined ? undefined : JSON.stringify(body),
    })
    const data = await response.json().catch(() => null)
    if (!response.ok) {
      const code = data?.error ?? 'requestFailed'
      const publication = response.status === 503 && code === 'provisioning_unavailable' ? data : undefined
      const diagnostic = response.status === 400 && code === 'invalid_lean_target' && typeof data.diagnostic === 'string'
        ? data.diagnostic : undefined
      throw new PublishingError(response.status, code, publication, diagnostic)
    }
    return data as T
  }

  const path = (id: string) => '/' + encodeURIComponent(id)
  return {
    list: (signal: AbortSignal, before?: string) =>
      call<ProblemPage>(before ? '?' + new URLSearchParams({ before }) : '', signal),
    open: (signal: AbortSignal, id: string) => call<Problem>(path(id), signal),
    save: (signal: AbortSignal, content: ProblemContent, row?: Problem) => {
      if (!row) return call<Problem>('', signal, 'POST', content)
      if (row.stage === 'draft') {
        return call<Problem>(path(row.id), signal, 'PUT', { revision: row.revision, content })
      }
      const { title, subjects, references } = content
      return call<Problem>(path(row.id) + '/metadata', signal, 'PATCH', { revision: row.revision, title, subjects, references })
    },
    publish: (signal: AbortSignal, { id, revision }: Pick<Problem, 'id' | 'revision'>) =>
      call<Problem>(path(id) + '/publish', signal, 'POST', { revision }),
    recover: (signal: AbortSignal, id: string) => call<Problem>(path(id) + '/recover', signal, 'POST'),
  }
}
