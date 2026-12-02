import type { AssistantHost, Json, ToolResult, z as schema } from '@chronoai/nyx-assistant-sdk'
import { destination, discussionRequest, discussionsChanged, DiscussionError, feedHref, feedPath, limits, overLimit, threadHref } from './discussions.ts'
import { navigateTo } from './locale.ts'
import type { DiscussionContext, Visibility } from './discussions.ts'

const threads = '/api/v1/threads'
const session = '/api/auth/nyxid/session'
const success = (value: Json): ToolResult => ({ ok: true, value })
const failure = (code: string, message: string): ToolResult => ({ ok: false, code, message })

type Change = {
  action: string; subject: string; method: string; path: string
  ids?: { threadId: string; commentId?: string }
  body?: Record<string, string>; visibility: Visibility
}
type Removal = { action: string; subject: string; title: string; threadId: string; commentId?: string; visibility: Visibility }
type Options = {
  request?: typeof fetch
  confirm?: (change: Removal, locale: string, signal: AbortSignal) => Promise<boolean>
  changed?: () => void
  navigate?: (href: string) => void
  currentPath?: () => string
}

async function confirmDeletion(change: Removal, locale: string, signal: AbortSignal): Promise<boolean> {
  const { messages } = await import('./messages')
  signal.throwIfAborted()
  const t = messages(locale, 'discussions')
  const dialog = document.createElement('dialog')
  dialog.className = 'discussion-confirmation'
  dialog.setAttribute('aria-label', t[change.action])
  const heading = document.createElement('h2')
  heading.textContent = t[change.action]
  const fields = document.createElement('dl')
  const row = (label: string, value: string | undefined) => {
    if (!value) return
    const term = document.createElement('dt')
    const detail = document.createElement('dd')
    term.textContent = label
    detail.textContent = value
    fields.append(term, detail)
  }
  row(t.assistantAccount, change.subject)
  row(t.title, change.title)
  row(t.assistantThread, change.threadId)
  row(t.assistantComment, change.commentId)
  row(t.visibility, t[change.visibility])
  const form = document.createElement('form')
  form.method = 'dialog'
  form.className = 'discussion-actions'
  for (const [value, label, style] of [['cancel', t.cancel, 'secondary-button'], ['allow', t.remove, 'primary-button']]) {
    const button = document.createElement('button')
    button.value = value
    button.textContent = label
    button.className = style
    form.append(button)
  }
  const consequence = document.createElement('p')
  consequence.textContent = change.commentId ? t.confirmComment : t.confirmThread
  dialog.append(heading, fields, consequence, form)
  const parent = document.querySelector('.site') ?? document.body
  parent.append(dialog)
  try {
    dialog.showModal()
    return await new Promise<boolean>(resolve => {
      const abort = () => { dialog.close('cancel') }
      signal.addEventListener('abort', abort, { once: true })
      dialog.addEventListener('close', () => {
        signal.removeEventListener('abort', abort)
        resolve(dialog.returnValue === 'allow' && !signal.aborted)
      }, { once: true })
    })
  } finally { dialog.remove() }
}

export function registerDiscussionTools(
  host: Pick<AssistantHost, 'registerTool'>, z: typeof schema, getLocale: () => string, getOwner: () => string | null,
  { request = fetch, confirm = confirmDeletion, changed = () => window.dispatchEvent(new Event(discussionsChanged)),
    navigate = navigateTo, currentPath = () => window.location.pathname }: Options = {},
) {
  const lifecycle = new AbortController()
  const remove: (() => void)[] = []
  const id = z.string().regex(/^[a-f0-9]{24}$/)
  const org = z.string().regex(/^[a-zA-Z0-9][a-zA-Z0-9_-]{0,127}$/)
  const audience = z.enum(['public', 'private', 'internal'])
  const access = z.enum(['public', 'account']).default('public')
  const text = (max: number) => z.string().trim().min(1).refine(value => !overLimit(value, max))
  const title = text(limits.title), body = text(limits.body), reply = text(limits.comment)
  const location = { threadId: id, expectedVisibility: audience }
  function register<T extends schema.ZodObject>(name: string, description: string, parameters: T,
    run: (args: schema.output<T>, signal: AbortSignal) => Promise<ToolResult>) {
    remove.push(host.registerTool({ name, description, parameters, async execute(args, turn) {
      const signal = AbortSignal.any([turn, lifecycle.signal])
      try {
        signal.throwIfAborted()
        return await run(args, signal)
      } catch (error) {
        if (signal.aborted) return failure('cancelled', 'The discussion tool was cancelled.')
        if (error instanceof DiscussionError) return failure(error.code, 'Discussion API returned HTTP ' + error.status + '.')
        return failure('request_failed', 'The discussion request could not be completed. Check the current thread before repeating a change.')
      }
    } }))
  }
  function owner() {
    const value = getOwner()
    if (!value) throw new DiscussionError(409, 'account_changed')
    return value
  }
  async function check(subject: string, signal: AbortSignal) {
    if (owner() !== subject) throw new DiscussionError(409, 'account_changed')
    await discussionRequest(session, 'GET', undefined, signal, request, subject)
    signal.throwIfAborted()
    if (owner() !== subject) throw new DiscussionError(409, 'account_changed')
  }
  async function read(path: string, subject: string | null, signal: AbortSignal) {
    const result = await discussionRequest<Json>(path, 'GET', undefined, signal, request, subject)
    if (subject !== null) await check(subject, signal)
    signal.throwIfAborted()
    return success(result)
  }
  async function write(change: Omit<Change, 'subject'>, signal: AbortSignal) {
    const subject = owner()
    if (change.method === 'DELETE' && change.ids) {
      const target = await discussionRequest<{ thread: { title: string; visibility: Visibility } }>(threads + '/' + change.ids.threadId, 'GET', undefined, signal, request, subject)
      await check(subject, signal)
      if (target.thread.visibility !== change.visibility) throw new DiscussionError(409, 'visibility_conflict')
      if (!await confirm({ ...change.ids, action: change.action, visibility: change.visibility, title: target.thread.title, subject }, getLocale(), signal)) {
        return failure('cancelled', 'The browser user cancelled deletion.')
      }
    }
    signal.throwIfAborted()
    if (owner() !== subject) throw new DiscussionError(409, 'account_changed')
    const result = await discussionRequest<{thread?: {id: string}; comment?: {id: string}}>(
      change.path, change.method, change.body, signal, request, subject)
    changed()
    // The write is committed. If the account changed, keep the receipt free of resource IDs.
    try { await check(subject, signal) } catch { return success({ saved: true }) }
    return success({ saved: true, threadId: result?.thread?.id ?? change.ids?.threadId ?? null,
      commentId: result?.comment?.id ?? change.ids?.commentId ?? null })
  }
  function paginate(path: string, before?: string) {
    return before ? path + (path.includes('?') ? '&' : '?') + 'before=' + before : path
  }
  register('list_discussion_spaces', 'List available discussion spaces. Use account access to list your organizations and roles.', z.object({ access }), async (args, signal) => {
    if (args.access === 'public') return success({ spaces: ['public'] })
    const subject = owner()
    const context = await discussionRequest<DiscussionContext>('/api/v1/discussions/context', 'GET', undefined, signal, request, subject)
    await check(subject, signal)
    return success({ spaces: ['public', 'personal', 'organization'], organizations: context.organizations, organizationsError: context.organizationsError ?? null })
  })
  register('list_threads', 'List a page of public, personal or organization threads. Pass the returned nextCursor as before.', z.object({
    space: z.enum(['public','personal','organization']), orgId: org.optional(), before: id.optional(),
  }), async ({space, orgId, before}, signal) => {
    if ((space === 'organization') !== Boolean(orgId)) return failure('invalid_space', 'Specify an orgId only for an organization feed.')
    return read(paginate(feedPath({space, orgId}), before), space === 'public' ? null : owner(), signal)
  })
  register('read_thread', 'Read a thread and its current visibility. Omit threadId for the thread open on this page. Use account access for private content and your permissions.',
    z.object({ threadId: id.optional(), access }), async ({threadId, access}, signal) => {
      if (!threadId) {
        const route = destination(currentPath(), getLocale())
        if (!('threadId' in route) || !id.safeParse(route.threadId).success) return failure('no_current_thread', 'Open a discussion thread or supply its ID.')
        threadId = route.threadId
      }
      return read(threads + '/' + threadId, access === 'public' ? null : owner(), signal)
    })
  register('list_comments', 'List a thread’s comments with a cursor. Use account access for restricted threads and your comment permissions.',
    z.object({ threadId: id, access, before: id.optional() }), ({threadId, access, before}, signal) =>
      read(paginate(threads + '/' + threadId + '/comments', before), access === 'public' ? null : owner(), signal))
  register('show_discussion', 'Open a public, personal or organization feed or a specific thread in the visible page. For a restricted thread use account access.',
    z.object({ space: z.enum(['public','personal','organization']).optional(), orgId: org.optional(), threadId: id.optional(), access }),
    async ({space, orgId, threadId, access}, signal) => {
      if (Boolean(threadId) === Boolean(space) || (space === 'organization') !== Boolean(orgId)) {
        return failure('invalid_target', 'Choose one thread or one feed. Organization feeds require an orgId.')
      }
      let href: string
      if (threadId) {
        await read(threads + '/' + threadId, access === 'public' ? null : owner(), signal)
        href = threadHref(getLocale(), threadId)
      } else {
        const feed = { space: space!, orgId }
        if (space !== 'public') await read(feedPath(feed), owner(), signal)
        href = feedHref(getLocale(), feed)
      }
      signal.throwIfAborted()
      navigate(href)
      return success({ opened: href })
    })
  register('create_thread', 'Create a personal or organization thread with the requested audience and text.', z.object({
    ownerType: z.enum(['personal','organization']), orgId: org.optional(), visibility: audience, title, body,
  }), async ({ownerType, orgId, visibility, title, body}, signal) => {
    const organization = ownerType === 'organization'
    if (organization !== Boolean(orgId) || visibility === (organization ? 'private' : 'internal')) return failure('invalid_owner', 'Check ownerType, orgId and visibility.')
    const input: Record<string,string> = { ownerType, visibility, title, body }
    if (orgId) input.orgId = orgId
    return write({ action: 'newThread', method: 'POST', path: threads, body: input, visibility }, signal)
  })
  register('edit_thread', 'Edit a thread or publish/change its audience. Use the visibility returned by read_thread.', z.object({
    ...location, title: title.optional(), body: body.optional(), visibility: audience.optional(),
  }), async ({threadId, expectedVisibility, title, body, visibility}, signal) => {
    if (!title && !body && !visibility) return failure('invalid_input', 'Supply a title, body or new visibility.')
    const input: Record<string, string> = { expectedVisibility }
    if (title) input.title = title
    if (body) input.body = body
    if (visibility) input.visibility = visibility
    return write({ action: 'editThread', ids: { threadId }, method: 'PATCH', path: threads + '/' + threadId, body: input, visibility: expectedVisibility }, signal)
  })
  register('delete_thread', 'Delete a thread and all its comments after browser confirmation, when permitted.',
    z.object(location), ({threadId, expectedVisibility}, signal) => write({ action: 'deleteThread', ids: { threadId },
      method: 'DELETE', path: threads + '/' + threadId + '?expectedVisibility=' + expectedVisibility, visibility: expectedVisibility }, signal))
  register('create_comment', 'Post a comment. Use the current thread visibility.', z.object({ ...location, body: reply }),
    ({threadId, expectedVisibility, body}, signal) => write({ action: 'postComment', ids: { threadId }, method: 'POST',
      path: threads + '/' + threadId + '/comments', body: { body, expectedVisibility }, visibility: expectedVisibility }, signal))
  register('edit_comment', 'Edit your comment. Use the current thread visibility.', z.object({ ...location, commentId: id, body: reply }),
    ({threadId, commentId, expectedVisibility, body}, signal) => write({ action: 'editComment', ids: { threadId, commentId }, method: 'PATCH',
      path: threads + '/' + threadId + '/comments/' + commentId, body: { body, expectedVisibility }, visibility: expectedVisibility }, signal))
  register('delete_comment', 'Delete your comment or moderate another comment when permitted, after browser confirmation.',
    z.object({ ...location, commentId: id }), ({threadId, commentId, expectedVisibility}, signal) => write({ action: 'deleteComment', ids: { threadId, commentId },
      method: 'DELETE', path: threads + '/' + threadId + '/comments/' + commentId + '?expectedVisibility=' + expectedVisibility, visibility: expectedVisibility }, signal))
  return () => { lifecycle.abort(); for (const unregister of remove) unregister() }
}
