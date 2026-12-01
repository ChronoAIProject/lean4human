export type BrowserSession = {
  enabled: boolean
  user: { subject: string; name: string | null } | null
}

export function authNotice(marker: string | null): string {
  switch (marker) {
    case 'cancelled':
    case 'failed':
    case 'unavailable': return marker
    default: return ''
  }
}

export async function requestSession(
  action: 'session' | 'logout', signal?: AbortSignal, request: typeof fetch = fetch, expectedSubject?: string,
): Promise<BrowserSession> {
  const response = await request('/api/auth/nyxid/' + action, {
    method: action === 'logout' ? 'POST' : 'GET', credentials: 'same-origin',
    headers: { Accept: 'application/json', ...(expectedSubject === undefined ? {} : {
      'X-Chrono-Expected-Subject': encodeURIComponent(expectedSubject),
    }) }, cache: 'no-store', signal,
  })
  if (!response.ok) throw new Error('The session API returned HTTP ' + response.status + '.')
  const data = await response.json()
  if (typeof data?.enabled !== 'boolean') throw new Error('Unexpected session response.')
  if (data.user === null) return { enabled: data.enabled, user: null }
  if (action !== 'session' || !data.enabled || typeof data.user?.subject !== 'string' ||
      !data.user.subject || !(data.user.name === null || typeof data.user.name === 'string')) {
    throw new Error('Unexpected session response.')
  }
  return { enabled: true, user: { subject: data.user.subject, name: data.user.name } }
}
