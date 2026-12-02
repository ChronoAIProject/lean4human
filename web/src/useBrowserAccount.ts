import { useCallback, useEffect, useRef, useState } from 'react'
import { resolveRoute } from './locale'
import { accountChannelName, requestSession } from './account'
import type { BrowserSession } from './account'

export function useBrowserAccount(enabled: boolean) {
  const [session, setSession] = useState<BrowserSession | null>(null)
  const [error, setError] = useState('')
  const [leaving, setLeaving] = useState(false)
  const current = useRef<AbortController | null>(null)
  const channel = useRef<BroadcastChannel | null>(null)
  const refresh = useCallback(async () => {
    current.current?.abort()
    const request = new AbortController()
    current.current = request
    try {
      const next = await requestSession('session', request.signal)
      if (!request.signal.aborted) { setSession(next); setError('') }
    } catch {
      if (!request.signal.aborted) { setSession(null); setError('sessionError') }
    }
  }, [])

  useEffect(() => {
    if (!enabled) return
    void refresh()
    try { channel.current = new BroadcastChannel(accountChannelName) } catch { /* Focus also rechecks the session. */ }
    if (channel.current) {
      channel.current.onmessage = refresh
      // OAuth returns to a new document. Other open tabs may hold the previous account.
      if (resolveRoute(new URL(location.href), null).page === 'account') channel.current.postMessage('refresh')
    }
    const visible = () => { if (document.visibilityState === 'visible') void refresh() }
    const restored = (event: PageTransitionEvent) => { if (event.persisted) void refresh() }
    document.addEventListener('visibilitychange', visible)
    window.addEventListener('pageshow', restored)
    return () => {
      current.current?.abort()
      channel.current?.close()
      channel.current = null
      document.removeEventListener('visibilitychange', visible)
      window.removeEventListener('pageshow', restored)
    }
  }, [enabled, refresh])

  async function logout(expectedSubject?: string, signal?: AbortSignal) {
    setLeaving(true)
    current.current?.abort()
    try {
      const next = await requestSession('logout', signal, fetch, expectedSubject)
      current.current?.abort()
      setSession(next)
      setError('')
      channel.current?.postMessage('refresh')
      return next
    } catch (cause) {
      setSession(null)
      setError('logoutError')
      throw cause
    } finally { setLeaving(false) }
  }

  return { session, error, refresh, logout, leaving }
}

export type BrowserAccount = ReturnType<typeof useBrowserAccount>
