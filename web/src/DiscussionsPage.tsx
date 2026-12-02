import { useEffect, useRef, useState } from 'react'
import type { FormEvent } from 'react'
import { ArrowLeft, ChevronRight, Globe2, LockKeyhole, MessageSquare, Plus, UsersRound } from 'lucide-react'
import { messages } from './messages'
import { navigateTo, pageHref } from './locale'
import type { Locale } from './locale'
import {
  appendPage, canPost, canPublish, destination, discussionRequest, discussionsChanged, errorKey, feedHref, feedPath, limits, overLimit, threadHref,
} from './discussions'
import type { DiscussionContext, Feed, Reply, Thread, ThreadSummary, Visibility } from './discussions'
import './discussions.css'

type Copy = Record<string, string>
type Props = { t: Copy; locale: Locale }
const threadsPath = '/api/v1/threads'
const contextPath = '/api/v1/discussions/context'

function useRead<T>(path: string, revision = 0, retainWhileChecking = false) {
  const [state, set] = useState<{ data?: T; error?: string; checking?: boolean }>({})
  useEffect(() => {
    const controller = new AbortController()
    set(previous => ({ data: retainWhileChecking ? previous.data : undefined, checking: true }))
    discussionRequest<T>(path, 'GET', undefined, controller.signal).then(data => {
      if (!controller.signal.aborted) set({ data })
    }).catch(cause => { if (!controller.signal.aborted) set({ error: errorKey(cause) }) })
    return () => controller.abort()
  }, [path, revision, retainWhileChecking])
  return state
}

function useWrite() {
  const [pending, setPending] = useState(false)
  const [error, setError] = useState('')
  const controller = useRef<AbortController | null>(null)
  useEffect(() => () => controller.current?.abort(), [])
  async function write<T>(path: string, method: string, body: unknown, done: (data: T) => void) {
    if (controller.current) return
    const request = new AbortController()
    controller.current = request
    setPending(true)
    setError('')
    try {
      const result = await discussionRequest<T>(path, method, body, request.signal)
      if (!request.signal.aborted) done(result)
    } catch (cause) {
      if (!request.signal.aborted) setError(errorKey(cause))
    } finally {
      controller.current = null
      if (!request.signal.aborted) setPending(false)
    }
  }
  return { write, pending, error }
}

function Feedback({ t, locale, error, retry }: Props & { error: string; retry?: () => void }) {
  return <div className="discussion-feedback" role="alert">
    <p>{t[error]}</p>
    {(error === 'orgLogin' || error === 'signInRequired') && <a href={pageHref(locale, 'account')}>{t.account}</a>}
    {retry && <button type="button" className="secondary-button" onClick={retry}>{t.retry}</button>}
  </div>
}

function Stamp({ value, locale }: { value: string; locale: Locale }) {
  const date = new Date(value)
  return Number.isNaN(date.getTime()) ? null : <time dateTime={value}>{new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeStyle: 'short' }).format(date)}</time>
}

function ThreadForm({ thread, feed, t, locale, allowPublic, back, saved, reloadThread }: Props & {
  thread?: Thread; feed: Feed; allowPublic: boolean; back: () => void; saved: (result: Thread) => void; reloadThread?: () => void
}) {
  const [title, setTitle] = useState(thread?.title ?? '')
  const [body, setBody] = useState(thread?.body ?? '')
  const ownerType = thread?.ownerType ?? (feed.space === 'organization' ? 'organization' : 'personal')
  const privateMode = ownerType === 'organization' ? 'internal' : 'private'
  const [visibility, setVisibility] = useState<Visibility>(thread?.visibility ?? (feed.space === 'public' ? 'public' : privateMode))
  const { write, pending, error } = useWrite()
  const tooLong = overLimit(title, limits.title) || overLimit(body, limits.body)
  function submit(event: FormEvent) {
    event.preventDefault()
    if (tooLong || error === 'visibilityConflict') return
    const values: Record<string, string> = {}
    if (thread) values.expectedVisibility = thread.visibility
    if (!thread || thread.permissions.edit) { values.title = title.trim(); values.body = body.trim() }
    if (!thread || thread.permissions.changeVisibility) values.visibility = visibility
    if (!thread) {
      values.ownerType = ownerType
      if (feed.space === 'organization' && feed.orgId) values.orgId = feed.orgId
    }
    void write<{thread: Thread}>(thread ? threadsPath + '/' + encodeURIComponent(thread.id) : threadsPath,
      thread ? 'PATCH' : 'POST', values, result => saved(result.thread))
  }
  return <form className="discussion-form" onSubmit={submit}>
    <h2>{thread ? t.editThread : t.newThread}</h2>
    {(!thread || thread.permissions.edit) && <>
      <label>{t.title}<input required value={title} onChange={e => setTitle(e.target.value)} /></label>
      <label>{t.body}<textarea required rows={6} value={body} onChange={e => setBody(e.target.value)} /></label>
    </>}
    {(!thread || thread.permissions.changeVisibility) && <label>{t.visibility}
      <select value={visibility} onChange={e => setVisibility(e.target.value as Visibility)}>
        {[privateMode, 'public'].map(key => <option key={key} value={key} disabled={key === 'public' && !allowPublic}>{t[key]}</option>)}
      </select></label>}
    {tooLong && <p className="discussion-muted" role="status">{t.threadLimits}</p>}
    {error === 'visibilityConflict' && reloadThread ? <div className="discussion-feedback" role="alert"><p>{t.reloadThreadEdit}</p>
      <button type="button" className="secondary-button" onClick={reloadThread}>{t.reloadThread}</button></div>
      : error && <Feedback locale={locale} t={t} error={error} />}
    <div className="discussion-actions">
      <button className="primary-button" disabled={pending || error === 'visibilityConflict' || tooLong || !title.trim() || !body.trim()}>{pending ? t.saving : thread ? t.save : t.publish}</button>
      <button className="secondary-button" type="button" disabled={pending} onClick={back}>{t.cancel}</button>
    </div>
  </form>
}

function ReplyForm({ t, locale, id, visibility, reloadThread, comment, cancel, saved }: Props & {
  id: string; visibility: Visibility; reloadThread: () => void; comment?: Reply; cancel?: () => void; saved: () => void
}) {
  const [body, setBody] = useState(comment?.body ?? '')
  const { write, pending, error } = useWrite()
  const visibilityChanged = error === 'visibilityConflict'
  const path = threadsPath + '/' + encodeURIComponent(id) + '/comments' + (comment ? '/' + encodeURIComponent(comment.id) : '')
  const tooLong = overLimit(body, limits.comment)
  function submit(event: FormEvent) {
    event.preventDefault()
    if (tooLong || visibilityChanged) return
    void write(path, comment ? 'PATCH' : 'POST', { body: body.trim(), expectedVisibility: visibility }, () => { setBody(''); saved() })
  }
  return <form className="discussion-form reply-form" onSubmit={submit}>
    <label>{comment ? t.editComment : t.reply}<textarea rows={3} required value={body} onChange={e => setBody(e.target.value)} /></label>
    {tooLong && <p className="discussion-muted" role="status">{t.commentLimit}</p>}
    {visibilityChanged ? <div className="discussion-feedback" role="alert"><p>{t.reloadVisibility}</p>
      <button type="button" className="secondary-button" onClick={reloadThread}>{t.reloadThread}</button></div>
      : error && <Feedback locale={locale} t={t} error={error} />}
    <div className="discussion-actions">
      <button className="primary-button" disabled={pending || tooLong || visibilityChanged || !body.trim()}>{pending ? t.saving : comment ? t.save : t.postComment}</button>
      {cancel && <button type="button" className="secondary-button" disabled={pending} onClick={cancel}>{t.cancel}</button>}
    </div>
  </form>
}

function DeleteAction({ t, locale, path, kind, done }: Props & { path: string; kind: 'thread'|'comment'; done: () => void }) {
  const [confirming, setConfirming] = useState(false)
  const { write, pending, error } = useWrite()
  if (!confirming) return <button className="action-link danger" onClick={() => setConfirming(true)}>{kind === 'thread' ? t.deleteThread : t.deleteComment}</button>
  return <div className="delete-confirm">
    <span>{kind === 'thread' ? t.confirmThread : t.confirmComment}</span>
    <button className="secondary-button danger" disabled={pending} onClick={() => void write(path, 'DELETE', undefined, done)}>{pending ? t.saving : t.remove}</button>
    <button className="action-link" disabled={pending} onClick={() => setConfirming(false)}>{t.cancel}</button>
    {error && <Feedback locale={locale} t={t} error={error} />}
  </div>
}

function Comments({ id, visibility, reloadThread, permitted, guest, locale, t }: Props & { id: string; visibility: Visibility; reloadThread: () => void; permitted: boolean; guest: boolean }) {
  const path = threadsPath + '/' + encodeURIComponent(id) + '/comments'
  const [revision, setRevision] = useState(0)
  const [editing, setEditing] = useState('')
  const list = usePages<Reply>(path, 'comments', revision)
  function reload() { setEditing(''); setRevision(n => n + 1) }
  return <section className="discussion-comments" aria-label={t.comments}>
    <h2>{t.comments}</h2>
    {permitted && <ReplyForm locale={locale} id={id} visibility={visibility} reloadThread={reloadThread} t={t} saved={reload} />}
    {!permitted && guest && <a className="account-link" href={pageHref(locale, 'account')}>{t.loginReply}</a>}
    <div className="comment-list">
      {list.items?.map(comment => <article key={comment.id} className="comment-card">
        <div className="discussion-meta"><strong>{comment.author.name || comment.author.subject}</strong><Stamp locale={locale} value={comment.createdAt} /></div>
        {editing === comment.id ? <ReplyForm locale={locale} id={id} visibility={visibility} reloadThread={reloadThread} comment={comment} t={t} cancel={() => setEditing('')} saved={reload} /> : <>
          <p className="discussion-text">{comment.body}</p><div className="discussion-actions">
            {comment.permissions.edit && <button className="action-link" onClick={() => setEditing(comment.id)}>{t.editComment}</button>}
            {comment.permissions.delete && <DeleteAction locale={locale} kind="comment" t={t} path={path + '/' + encodeURIComponent(comment.id)} done={reload} />}
          </div></>}
      </article>)}
    </div>
    {!list.items?.length && list.items && <p className="discussion-muted">{t.noComments}</p>}
    <ListStatus locale={locale} t={t} list={list} />
  </section>
}

function usePages<T extends {id: string}>(path: string, field: 'threads'|'comments', revision = 0) {
  const [items, setItems] = useState<T[] | null>(null)
  const [nextCursor, setNextCursor] = useState<string | null>(null)
  const [cursor, setCursor] = useState('')
  const [attempt, setAttempt] = useState(0)
  const [pending, setPending] = useState(true)
  const [error, setError] = useState('')
  // The parent keys the list by tenant/actor; reloading after a write starts again on the first page.
  useEffect(() => { setCursor(''); setItems(null); setNextCursor(null) }, [path, revision])
  useEffect(() => {
    const request = new AbortController()
    setPending(true)
    setError('')
    const url = new URL(path, location.origin)
    if (cursor) url.searchParams.set('before', cursor)
    discussionRequest<{threads?: T[]; comments?: T[]; nextCursor:string|null}>(url.pathname + url.search, 'GET', undefined, request.signal)
      .then(data => {
        if (request.signal.aborted) return
        const incoming = data[field]
        if (!Array.isArray(incoming)) throw new Error('Invalid list')
        setItems(prior => cursor ? appendPage(prior ?? [], incoming) : incoming)
        setNextCursor(data.nextCursor)
      })
      .catch(cause => { if (!request.signal.aborted) setError(errorKey(cause)) })
      .finally(() => { if (!request.signal.aborted) setPending(false) })
    return () => request.abort()
  }, [path, field, cursor, revision, attempt])
  return { items, pending, error, next: nextCursor, more: () => setCursor(nextCursor ?? ''), retry: () => setAttempt(n => n + 1) }
}

type ListState = { pending:boolean; error:string; next: string|null; more:()=>void; retry:()=>void }
function ListStatus({ t, locale, list }: Props & { list: ListState }) {
  if (list.pending) return <p className="discussion-muted" role="status">{t.loading}</p>
  if (list.error) return <Feedback locale={locale} t={t} error={list.error} retry={list.retry} />
  return list.next ? <button className="secondary-button" onClick={list.more}>{t.more}</button> : null
}

function ThreadView({ id, guest, t, locale }: Props & { id:string; guest:boolean }) {
  const path = threadsPath + '/' + encodeURIComponent(id)
  const [revision, setRevision] = useState(0)
  const result = useRead<{thread: Thread}>(path, revision)
  const [editing, setEditing] = useState(false)
  if (result.error) return <Feedback locale={locale} t={t} error={result.error} retry={() => setRevision(n => n + 1)} />
  if (!result.data) return <p className="discussion-muted" role="status">{t.loading}</p>
  const { thread } = result.data
  const feed: Feed = thread.visibility === 'public' ? { space: 'public' } :
    thread.ownerType === 'organization' ? { space:'organization', orgId:thread.ownerId } : { space:'personal' }
  function updated() { setEditing(false); setRevision(n => n + 1) }
  return <div className="discussion-reading">
    <a className="back-link" href={feedHref(locale, feed)}><ArrowLeft size={14} />{t.back}</a>
    {editing ? <ThreadForm locale={locale} thread={thread} feed={feed} t={t} allowPublic={thread.permissions.changeVisibility && !(thread.visibility !== 'public' && thread.commentCount > 0)} back={() => setEditing(false)} reloadThread={updated} saved={updated} /> : <article className="thread-article">
      <div className="discussion-meta"><span className="visibility">{t[thread.visibility]}</span><span>{thread.author.name || thread.author.subject}</span><Stamp value={thread.createdAt} locale={locale} /></div>
      <h2>{thread.title}</h2><p className="discussion-text">{thread.body}</p>
      <div className="discussion-actions">
        {(thread.permissions.edit || thread.permissions.changeVisibility) && <button className="action-link" onClick={() => setEditing(true)}>{t.editThread}</button>}
        {thread.permissions.delete && <DeleteAction locale={locale} t={t} kind="thread" path={path} done={() => navigateTo(feedHref(locale, feed))} />}
      </div>
    </article>}
    <Comments id={thread.id} visibility={thread.visibility} reloadThread={updated} permitted={thread.permissions.comment} guest={guest} t={t} locale={locale} />
  </div>
}

function FeedView({ feed, context, t, locale }: Props & { feed: Feed; context: DiscussionContext|null }) {
  const [creating, setCreating] = useState(false)
  const list = usePages<ThreadSummary>(feedPath(feed), 'threads')
  return <section className="discussion-feed">
    <header className="discussion-heading"><h2>{feed.space === 'organization' ? context?.organizations.find(org => org.id === feed.orgId)?.name : t[feed.space + 'Feed']}</h2>
      {canPost(context, feed) && !creating && <button className="primary-button" onClick={() => setCreating(true)}><Plus size={16} />{t.newThread}</button>}
    </header>
    {creating && <ThreadForm locale={locale} feed={feed} t={t} allowPublic={canPublish(context,feed)} back={() => setCreating(false)} saved={thread => navigateTo(threadHref(locale, thread.id))} />}
    <div className="thread-list">{list.items?.map(thread => <a className="thread-row" href={threadHref(locale, thread.id)} key={thread.id}>
      <span className="thread-marker"><MessageSquare size={19} /></span><span className="thread-summary"><strong>{thread.title}</strong>
        <span className="discussion-meta"><span>{thread.author.name || thread.author.subject}</span><Stamp locale={locale} value={thread.createdAt} /><span>{t[thread.visibility]}</span><span>{t.commentCount.replace('{count}', String(thread.commentCount))}</span></span></span>
      <ChevronRight size={16} />
    </a>)}</div>
    {!list.items?.length && list.items && <p className="discussion-muted">{t.noThreads}</p>}
    <ListStatus locale={locale} t={t} list={list} />
  </section>
}

export function Discussions({ locale, pathname }: { locale: Locale; pathname: string }) {
  const t = messages(locale, 'discussions')
  const [revision, setRevision] = useState(0)
  const { data, error, checking } = useRead<DiscussionContext>(contextPath, revision, true)
  const [contentRevision, setContentRevision] = useState(0)
  const [updatesWaiting, setUpdatesWaiting] = useState(false)
  const page = useRef<HTMLElement>(null)
  useEffect(() => {
    const restore = (event: PageTransitionEvent) => { if (event.persisted) setRevision(n => n + 1) }
    const changed = () => { if (document.visibilityState === 'visible') setRevision(n => n + 1) }
    const refresh = () => {
      if (page.current?.querySelector('form[data-draft]')) setUpdatesWaiting(true)
      else { setUpdatesWaiting(false); setContentRevision(n => n + 1) }
    }
    window.addEventListener('pageshow', restore)
    window.addEventListener(discussionsChanged, refresh)
    document.addEventListener('visibilitychange', changed)
    return () => {
      window.removeEventListener('pageshow', restore)
      window.removeEventListener(discussionsChanged, refresh)
      document.removeEventListener('visibilitychange', changed)
    }
  }, [])
  const route = destination(pathname, locale)
  const wanted = 'space' in route ? route.space : undefined
  const orgs = data?.organizations ?? []
  const org = 'orgId' in route && route.orgId ? orgs.find(item => item.id === route.orgId) : orgs[0]
  const feed = 'space' in route ? { ...route, orgId: org?.id } : null
  const actorKey = JSON.stringify([data?.actor?.kind, data?.actor?.subject,
    orgs.map(org => [org.id, org.role]).sort(([a], [b]) => a.localeCompare(b)), data?.organizationsError])
  return <main className="shell discussion-page" ref={page} onChange={event => {
    const form = (event.target as HTMLElement).closest('form')
    if (form) form.dataset.draft = 'true'
  }}>
    <header className="discussion-title"><div><h1>{t.heading}</h1><p>{t.intro}</p></div>
      {!data?.actor && data && <a className="secondary-button" href={pageHref(locale, 'account')}>{t.signIn}</a>}
    </header>
    <nav className="discussion-tabs" aria-label={t.spaces}>
      {([{ space:'public', icon:Globe2 }, { space:'personal', icon:LockKeyhole }, { space:'organization', icon:UsersRound }] as const).map(({ space, icon: Icon }) =>
        <a key={space} href={feedHref(locale, {space})} aria-current={wanted === space ? 'page' : undefined}><Icon size={16} />{t[space + 'Tab']}</a>)}
    </nav>
    {error && <Feedback locale={locale} t={t} error={error} retry={() => setRevision(n => n + 1)} />}
    {updatesWaiting && <div className="discussion-feedback" role="status">
      <span>{t.updatesWaiting}</span><button className="secondary-button" onClick={() => {
        setUpdatesWaiting(false); setContentRevision(n => n + 1)
      }}>{t.reloadDiscussions}</button>
    </div>}
    {checking && data && <p role="status" className="discussion-muted">{t.loading}</p>}
    <div key={contentRevision} hidden={Boolean(checking && data)}>
    {wanted === 'organization' && data?.actor && <>
      {data.organizationsUnavailable && <Feedback locale={locale} t={t} error={data.organizationsError === 'organization_sign_in_required' ? 'orgLogin' : 'orgUnavailable'} retry={() => setRevision(n => n + 1)} />}
      {orgs.length > 0 && <label className="org-select">{t.pickOrganization}
        <select value={org?.id ?? ''} onChange={e => navigateTo(feedHref(locale, {space:'organization',orgId:e.target.value}))}>
          {!org && <option value="">{t.choose}</option>}
          {orgs.map(item => <option key={item.id} value={item.id}>{item.name}</option>)}
        </select></label>}
    </>}
    {'invalid' in route ? <Feedback locale={locale} t={t} error="notFound" /> :
      !data && !error ? <p role="status" className="discussion-muted">{t.loading}</p> :
      'threadId' in route ? <ThreadView key={actorKey + '/' + route.threadId} id={route.threadId} guest={!data?.actor} t={t} locale={locale} /> :
      wanted !== 'public' && !data?.actor ? <p className="discussion-muted">{t.loginSpace} <a href={pageHref(locale, 'account')}>{t.account}</a></p> :
      wanted === 'organization' && !org ? !data?.organizationsUnavailable && <p className="discussion-muted">{t.noOrganizations}</p> :
      feed ? <FeedView key={actorKey + feedHref(locale, feed)} context={data ?? null} feed={feed} t={t} locale={locale} /> : null}
    </div>
  </main>
}
