export type KeyScope = { scope: 'personal' | 'site'; organizationId: null } |
  { scope: 'organization'; organizationId: string }

export type AgentKey = {
  id: string
  name: string
  ownerType: 'personal' | 'organization'
  ownerId: string
  revision: number
  ownerActions: string[] | null
  siteActions: string[] | null
}

export type KeyPage = KeyScope & {
  subject: string
  actions: string[]
  keys: AgentKey[]
  organizations: { id: string; name: string }[]
  organizationsUnavailable: boolean
  canManageSite: boolean
  nextCursor: string | null
}

type Edit = { keyId: string; revision: number; actions: string[] | null }

export function keyIntersection(actions: string[], key: Pick<AgentKey, 'siteActions' | 'ownerActions'>) {
  return actions.filter(id => (key.ownerActions === null || key.ownerActions.includes(id)) &&
    (key.siteActions === null || key.siteActions.includes(id)))
}

const nonempty = (value: unknown): value is string => typeof value === 'string' && value.length > 0
const strings = (value: unknown): value is string[] => Array.isArray(value) && value.every(nonempty)
const restriction = (value: unknown) => value === null || strings(value)

export async function requestAgentKeys(
  subject: string, scope: KeyScope, signal: AbortSignal, after: string | null, edit?: Edit, request = fetch,
): Promise<KeyPage> {
  const query = new URLSearchParams({ scope: scope.scope })
  if (scope.organizationId !== null) query.set('organizationId', scope.organizationId)
  if (after && !edit) query.set('after', after)
  const url = '/api/v1/account/agent-keys' + (edit ? '' : '?' + query)
  const response = await request(url, {
    signal, credentials: 'same-origin', cache: 'no-store', method: edit ? 'PUT' : 'GET',
    headers: { Accept: 'application/json', 'X-Chrono-Expected-Subject': encodeURIComponent(subject),
      ...(edit && { 'Content-Type': 'application/json' }) },
    body: edit && JSON.stringify({ ...scope, ...edit, subject }),
  })
  if (!response.ok) {
    const error = await response.json().catch(() => ({}))
    if (error?.error === 'account_changed') throw new Error('accountChanged')
    const status: Record<number, string> = { 401: 'signInRequired', 403: 'denied', 404: 'missing', 409: 'conflict' }
    throw new Error(status[response.status] ?? (edit ? 'saveFailed' : 'unavailable'))
  }
  const data: KeyPage = await response.json()
  if (data?.subject !== subject) throw new Error('accountChanged')
  if (data.scope !== scope.scope || data.organizationId !== scope.organizationId ||
      typeof data.canManageSite !== 'boolean' || typeof data.organizationsUnavailable !== 'boolean' ||
      !(data.nextCursor === null || nonempty(data.nextCursor)) || !strings(data.actions) ||
      !Array.isArray(data.organizations) || !data.organizations.every(org => org && nonempty(org.id) && nonempty(org.name)) ||
      !Array.isArray(data.keys) || !data.keys.every(key => key && nonempty(key.id) && nonempty(key.name) &&
        nonempty(key.ownerId) && ['personal', 'organization'].includes(key.ownerType) &&
        Number.isSafeInteger(key.revision) && key.revision >= 0 && restriction(key.siteActions) && restriction(key.ownerActions) &&
        (scope.scope === 'site' || (key.ownerType === scope.scope && key.ownerId === (scope.organizationId ?? subject))))) {
    throw new Error('unavailable')
  }
  if (edit && !data.keys.some(key => key.id === edit.keyId)) throw new Error('saveFailed')
  return data
}
