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

export type GitHubAccountStatus = {
  enabled: boolean
  identity: { githubId: string; login: string } | null
}

export function githubNotice(marker: string | null): string {
  switch (marker) {
    case 'cancelled': return 'githubCancelled'
    case 'conflict': return 'githubConflict'
    case 'failed': return 'githubFailed'
    case 'unavailable': return 'githubUnavailable'
    default: return ''
  }
}

type GitHubAccountOptions = { signal?: AbortSignal; locale?: string; request?: typeof fetch }

export function requestGitHubAccount(action: 'status', subject: string, options?: GitHubAccountOptions): Promise<GitHubAccountStatus>
export function requestGitHubAccount(action: 'start', subject: string, options?: GitHubAccountOptions): Promise<string>
export function requestGitHubAccount(action: 'unlink', subject: string, options?: GitHubAccountOptions): Promise<void>
export async function requestGitHubAccount(
  action: 'status' | 'start' | 'unlink', subject: string, { signal, locale, request = fetch }: GitHubAccountOptions = {},
): Promise<GitHubAccountStatus | string | void> {
  const endpoint = action === 'start' ? 'start?' + new URLSearchParams({ lang: locale ?? '' }) : 'identity'
  const response = await request('/api/auth/github/' + endpoint, {
    method: action === 'status' ? 'GET' : action === 'start' ? 'POST' : 'DELETE',
    credentials: 'same-origin',
    headers: { Accept: 'application/json', 'X-Chrono-Expected-Subject': encodeURIComponent(subject) },
    cache: 'no-store',
    signal,
  })
  if (!response.ok) {
    if (response.status === 401 && (await response.json()).error === 'reauthentication_required') {
      throw new Error('reauthentication_required')
    }
    throw new Error('The GitHub account API returned HTTP ' + response.status + '.')
  }
  if (action === 'unlink') {
    if (response.status !== 204) throw new Error('GitHub unlinking was not confirmed.')
    return
  }
  const data = await response.json()
  if (action === 'start') {
    if (typeof data?.authorizeUrl !== 'string') throw new Error('Missing GitHub authorization URL.')
    const url = new URL(data.authorizeUrl)
    if (url.origin !== 'https://github.com' || url.pathname !== '/login/oauth/authorize' || url.username || url.password) {
      throw new Error('Unexpected GitHub authorization URL.')
    }
    return url.href
  }
  if (typeof data?.enabled !== 'boolean') throw new Error('Unexpected GitHub account response.')
  if (data.identity === null) return { enabled: data.enabled, identity: null }
  const { githubId, login } = data.identity ?? {}
  if (typeof githubId !== 'string' || !/^[1-9][0-9]*$/.test(githubId) || typeof login !== 'string' || !login) {
    throw new Error('Unexpected GitHub identity.')
  }
  return { enabled: data.enabled, identity: { githubId, login } }
}
