import { useEffect, useRef, useState } from 'react'
import { KeyRound } from 'lucide-react'
import { keyIntersection, requestAgentKeys } from './agentKeys'
import type { AgentKey, KeyPage, KeyScope } from './agentKeys'
import type { Locale } from './locale'
import { messages } from './messages'
import './permissions.css'

type Copy = Record<string, string>
const personal: KeyScope = { scope: 'personal', organizationId: null }
const errors = ['accountChanged', 'signInRequired', 'denied', 'missing', 'conflict', 'unavailable', 'saveFailed']

function KeyEditor({ row, actions, site, copy, label, saving, save }: {
  row: AgentKey; actions: string[]; site: boolean; copy: Copy; label: (id: string) => string
  saving: boolean; save: (selection: string[] | null) => void
}) {
  const original = site ? row.siteActions : row.ownerActions
  const [draft, setDraft] = useState(original)
  const other = site ? row.ownerActions : row.siteActions
  const chosen = keyIntersection(actions, { ownerActions: draft, siteActions: other })
  const changed = draft === null || original === null ? draft !== original :
    draft.length !== original.length || !original.every(id => draft.includes(id))
  return <form className="permission-editor" onSubmit={e => { e.preventDefault(); save(draft) }}>
    <fieldset disabled={saving}>
      <legend>{site ? copy.siteLimit : copy.ownerLimit}</legend>
      <label><input type="radio" name="key-limit" checked={draft === null}
        onChange={() => setDraft(null)} />{copy.inherit}</label>
      <label><input type="radio" name="key-limit" checked={draft !== null}
        onChange={() => setDraft(original ?? [...actions])} />{copy.choose}</label>
      {draft !== null && <div className="key-actions">{actions.map(id => <label key={id}>
        <input type="checkbox" checked={draft.includes(id)} onChange={e => setDraft(e.target.checked
          ? [...draft, id] : draft.filter(item => item !== id))} />{label(id)}
      </label>)}</div>}
    </fieldset>
    <dl className="permission-mapping">
      <dt>{site ? copy.ownerLimit : copy.siteLimit}</dt><dd>{other === null ? copy.inherit : other.map(label).join(copy.separator) || copy.none}</dd>
      <dt>{copy.combined}</dt><dd>{chosen.map(label).join(copy.separator) || copy.none}</dd>
    </dl>
    <p>{copy.roleNote}</p>
    <button className="primary-button" disabled={saving || !changed}>{saving ? copy.saving : copy.save}</button>
  </form>
}

function KeyPermissions({ subject, locale, refresh }: { subject: string; locale: Locale; refresh: () => void }) {
  const copy = messages(locale, 'agentKeys')
  const actionCopy = messages(locale, 'permissions')
  const [scope, setScope] = useState<KeyScope>(personal)
  const [history, setHistory] = useState<(string | null)[]>([null])
  const [page, setPage] = useState<KeyPage | null>(null)
  const [selected, setSelected] = useState('')
  const [error, setError] = useState('')
  const [saved, setSaved] = useState('')
  const [saving, setSaving] = useState(false)
  const [reload, setReload] = useState(0)
  const current = useRef<AbortController | null>(null)
  const after = history.at(-1) ?? null

  useEffect(() => {
    const controller = new AbortController()
    current.current = controller
    setError('')
    setPage(null)
    requestAgentKeys(subject, scope, controller.signal, after).then(result => {
      if (!controller.signal.aborted) setPage(result)
    }).catch(cause => {
      if (!controller.signal.aborted) setError(errors.includes(cause.message) ? cause.message : 'unavailable')
    })
    return () => { controller.abort(); current.current?.abort() }
  }, [subject, scope, after, reload])

  function reset() {
    current.current?.abort()
    setPage(null)
    setSelected('')
    setSaved('')
    setError('')
  }

  async function save(key: AgentKey, actions: string[] | null) {
    const controller = new AbortController()
    current.current?.abort()
    current.current = controller
    setSaving(true)
    setSaved('')
    try {
      await requestAgentKeys(subject, scope, controller.signal, null, { keyId: key.id, revision: key.revision, actions })
      const updated = await requestAgentKeys(subject, scope, controller.signal, after)
      if (!controller.signal.aborted) {
        setPage(updated)
        setSaved(key.id)
      }
    } catch (cause) {
      if (!controller.signal.aborted) {
        const message = cause instanceof Error ? cause.message : ''
        setError(errors.includes(message) ? message : 'saveFailed')
        setPage(null)
      }
    } finally {
      if (!controller.signal.aborted) setSaving(false)
    }
  }

  if (error) return <div className="permission-state"><p role="alert">{copy[error]}</p>
    <button type="button" className="secondary-button" onClick={() => {
      if (error === 'accountChanged' || error === 'signInRequired') refresh()
      reset(); setScope(personal); setHistory([null]); setReload(v => v + 1)
    }}>{copy.retry}</button></div>
  if (!page) return <p role="status">{copy.loading}</p>
  const key = page.keys.find(row => row.id === selected) ?? page.keys[0]
  return <>
    <div className="key-selectors"><label>{copy.scope}
      <select disabled={saving} value={scope.organizationId ?? scope.scope} onChange={event => {
        const value = event.target.value
        reset(); setHistory([null])
        setScope(value === 'site' ? { scope: 'site', organizationId: null } : value === 'personal'
          ? personal : { scope: 'organization', organizationId: value })
      }}>
        <option value="personal">{copy.personal}</option>
        {page.organizations.map(org => <option key={org.id} value={org.id}>{copy.organization} · {org.name}</option>)}
        {page.canManageSite && <option value="site">{copy.site}</option>}
      </select>
    </label>
    {key && <label>{copy.key}<select disabled={saving} value={key.id} onChange={e => { setSaved(''); setSelected(e.target.value) }}>
      {page.keys.map(row => <option key={row.id} value={row.id}>{row.name === row.id ? row.id : row.name + ' · ' + row.id}</option>)}
    </select></label>}</div>
    {page.organizationsUnavailable && <p role="status">{copy.organizationsUnavailable}</p>}
    {!key && <p>{copy.empty}</p>}
    {key && <>
      <p>{copy.parentNote}</p>
      <dl className="permission-mapping"><dt>{copy.owner}</dt><dd>{copy[key.ownerType]} · <bdi>{key.ownerId}</bdi></dd></dl>
      <KeyEditor key={[scope.scope, key.id, key.revision].join('/')} row={key} actions={page.actions}
        site={scope.scope === 'site'} copy={copy} label={id => actionCopy['action.' + id] ?? id}
        saving={saving} save={actions => { void save(key, actions) }} />
    </>}
    {saved && <p role="status">{copy.saved.replace('{key}', saved)}</p>}
    <div className="permission-controls">
      {history.length > 1 && <button type="button" disabled={saving} onClick={() => { reset(); setHistory(history.slice(0, -1)) }}>{copy.previous}</button>}
      {page.nextCursor && <button type="button" disabled={saving} onClick={() => { reset(); setHistory([...history, page.nextCursor]) }}>{copy.next}</button>}
      <button className="secondary-button" type="button" disabled={saving} onClick={() => { reset(); setReload(v => v + 1) }}>{copy.refresh}</button>
    </div>
  </>
}

export function AgentKeyPermissions(props: { subject: string; locale: Locale; refresh: () => void }) {
  const [open, setOpen] = useState(false)
  const copy = messages(props.locale, 'agentKeys')
  return <section className="account-card key-permissions" aria-labelledby="key-permissions-heading">
    <h2 id="key-permissions-heading"><KeyRound size={20} aria-hidden="true" />{copy.title}</h2>
    <details onToggle={e => setOpen(e.currentTarget.open)}><summary>{copy.manage}</summary>
      {open && <KeyPermissions {...props} />}
    </details>
  </section>
}
