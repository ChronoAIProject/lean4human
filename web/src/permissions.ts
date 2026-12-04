export type PermissionAction = {
  id: string
  defaultRoles: string[]
  roles: string[]
  overridden: boolean
}

export type PermissionPolicy = {
  organizationId: string
  subject: string
  currentRole: string
  roles: string[]
  revision: number
  actions: PermissionAction[]
}

export type PermissionChange = { organizationId: string; revision: number; action: string; roles: string[] | null }

const roleList = (value: unknown): value is string[] =>
  Array.isArray(value) && value.every(role => typeof role === 'string' && role.length > 0)

export async function requestPermissions(
  subject: string, signal: AbortSignal, change?: PermissionChange, request: typeof fetch = fetch,
): Promise<PermissionPolicy> {
  const response = await request('/api/v1/admin/permissions', {
    signal, credentials: 'same-origin', cache: 'no-store',
    method: change ? 'PUT' : 'GET',
    headers: { Accept: 'application/json',
      ...(change && { 'Content-Type': 'application/json' }) },
    body: change && JSON.stringify({ ...change, subject }),
  })
  if (!response.ok) {
    if (response.status === 409) {
      const { error } = await response.json().catch(() => ({}))
      if (error === 'policy_conflict') throw new Error('conflict')
      if (error === 'account_changed') throw new Error('accountChanged')
    }
    const status: Record<number, string> = { 401: 'signInRequired', 403: 'denied', 404: 'unconfigured' }
    throw new Error(status[response.status] ?? (change ? 'saveFailed' : 'unavailable'))
  }
  const data = await response.json()
  if (data?.subject !== subject) throw new Error('accountChanged')
  if (typeof data.organizationId !== 'string' || !data.organizationId ||
      !roleList(data.roles) || !data.roles.includes(data.currentRole) ||
      !Number.isSafeInteger(data.revision) || data.revision < 0 ||
      !Array.isArray(data.actions) || !data.actions.every((a: PermissionAction | null) => a &&
        typeof a.id === 'string' && a.id && typeof a.overridden === 'boolean' &&
        roleList(a.defaultRoles) && roleList(a.roles) &&
        [...a.roles, ...a.defaultRoles].every(role => data.roles.includes(role)))) {
    throw new Error(change ? 'saveFailed' : 'unavailable')
  }
  return data
}

export async function checkManagementAccess(
  subject: string, signal: AbortSignal, request: typeof fetch = fetch,
): Promise<boolean> {
  try {
    const policy = await requestPermissions(subject, signal, undefined, request)
    return !signal.aborted && policy.currentRole === 'admin'
  } catch {
    return false
  }
}
