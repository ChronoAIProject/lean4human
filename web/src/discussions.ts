import { pageHref } from './locale.ts'
import type { Locale } from './locale.ts'

export type Visibility = 'public' | 'private' | 'internal'
export const discussionsChanged = 'chrono-discussions-changed'
export type Actor = { subject: string; name: string | null }
export type DiscussionContext = {
  actor: (Actor & { kind: 'browser' | 'proxy' }) | null
  organizations: { id: string; name: string; role: string }[]
  organizationsError?: string | null
  organizationsUnavailable: boolean
}
export type ThreadSummary = {
  id: string; title: string; ownerType: 'personal' | 'organization'; ownerId: string
  visibility: Visibility; commentCount: number; author: Actor; createdAt: string; updatedAt: string
}
export type Thread = ThreadSummary & {
  body: string
  permissions: { edit: boolean; delete: boolean; changeVisibility: boolean; comment: boolean }
}
export type Reply = {
  id: string; author: Actor; body: string; createdAt: string; updatedAt: string
  permissions: { edit: boolean; delete: boolean }
}
export type Feed = { space: 'public' | 'personal' | 'organization'; orgId?: string }
export type Destination = Feed | { threadId: string } | { invalid: true }

export function destination(pathname: string, locale: Locale): Destination {
  const base = pageHref(locale, 'discussions')
  if (pathname === base) return { space: 'public' }
  if (!pathname.startsWith(base + '/')) return { invalid: true }
  const [part, encoded, ...extra] = pathname.slice(base.length + 1).split('/')
  if (extra.length) return { invalid: true }
  if (part === 'personal' && !encoded) return { space: 'personal' }
  if (part === 'organization' && !encoded) return { space: 'organization' }
  let id = ''
  try { id = decodeURIComponent(encoded ?? '') } catch { return { invalid: true } }
  if (!id || id.includes('/') || id === '.' || id === '..') return { invalid: true }
  if (part === 'organization') return { space: 'organization', orgId: id }
  if (part === 'thread') return { threadId: id }
  return { invalid: true }
}

export function feedHref(locale: Locale, { space, orgId }: Feed): string {
  const base = pageHref(locale, 'discussions')
  if (space === 'public') return base
  return base + '/' + space + (space === 'organization' && orgId ? '/' + encodeURIComponent(orgId) : '')
}

export function threadHref(locale: Locale, id: string): string {
  return pageHref(locale, 'discussions') + '/thread/' + encodeURIComponent(id)
}

export function feedPath({ space, orgId }: Feed): string {
  const args = new URLSearchParams({ space })
  if (space === 'organization' && orgId) args.set('orgId', orgId)
  return '/api/v1/threads?' + args
}

export function canPost(context: DiscussionContext | null, feed: Feed): boolean {
  if (context?.actor?.kind !== 'browser') return false
  if (feed.space !== 'organization') return true
  return context.organizations.some(org => org.id === feed.orgId && ['admin', 'member'].includes(org.role))
}

export function canPublish(context: DiscussionContext | null, feed: Feed): boolean {
  if (context?.actor?.kind !== 'browser') return false
  if (feed.space !== 'organization') return true
  return context.organizations.some(org => org.id === feed.orgId && org.role === 'admin')
}

export const limits = { title: 160, body: 16_000, comment: 2_000 } as const
export function overLimit(value: string, limit: number): boolean { return [...value.trim()].length > limit }

export function appendPage<T extends { id: string }>(prior: T[], incoming: T[]): T[] {
  return [...new Map([...prior, ...incoming].map(item => [item.id, item])).values()]
}

export class DiscussionError extends Error {
  status: number
  code: string
  constructor(status: number, code: string) {
    super('Discussion request failed (' + status + ')')
    this.status = status
    this.code = code
  }
}

export async function discussionRequest<T>(
  path: string, method = 'GET', body?: unknown, signal?: AbortSignal, request: typeof fetch = fetch,
  expectedSubject?: string | null,
): Promise<T> {
  const headers: Record<string, string> = { Accept: 'application/json' }
  if (body !== undefined) headers['Content-Type'] = 'application/json'
  if (expectedSubject !== undefined) headers['X-Chrono-Expected-Subject'] = encodeURIComponent(expectedSubject ?? '')
  const response = await request(path, {
    method, signal, credentials: expectedSubject === null ? 'omit' : 'same-origin', cache: 'no-store', headers,
    body: body === undefined ? undefined : JSON.stringify(body),
  })
  if (!response.ok) {
    const parsed = await response.json().catch(() => ({}))
    throw new DiscussionError(response.status, typeof parsed?.error === 'string' ? parsed.error : '')
  }
  return response.status === 204 ? undefined as T : response.json()
}

export function errorKey(cause: unknown): string {
  if (!(cause instanceof DiscussionError)) return 'requestError'
  if (cause.code === 'organization_sign_in_required') return 'orgLogin'
  if (cause.code === 'account_changed') return 'accountChanged'
  if (cause.status === 401) return 'signInRequired'
  if (cause.status === 403) return 'forbidden'
  if (cause.status === 404) return 'notFound'
  if (cause.code === 'visibility_conflict') return 'visibilityConflict'
  if (cause.code === 'thread_full') return 'threadFull'
  if (cause.status === 409 || cause.status === 412) return 'conflict'
  if (cause.status === 400 || cause.status === 413 || cause.status === 422) return 'invalidInput'
  if (cause.code === 'organization_unavailable') return 'orgUnavailable'
  if (cause.status === 503) return 'unavailable'
  return 'requestError'
}
