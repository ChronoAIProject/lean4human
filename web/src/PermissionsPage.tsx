import { PermissionGuide } from './PermissionGuide'
import { useCallback, useEffect, useRef, useState } from 'react'
import { ArrowLeft, RefreshCw } from 'lucide-react'
import { pageHref } from './locale'
import type { Locale } from './locale'
import { messages } from './messages'
import { claimFields, requestClaimOptions, requestPermissions, siteClaimValues } from './permissions'
import type { ClaimField, ClaimOptions, PermissionAction, PermissionChange, PermissionPolicy } from './permissions'
import type { BrowserAccount } from './useBrowserAccount'
import './permissions.css'

type Copy = Record<string, string>

function label(copy: Copy, kind: 'action' | 'role', id: string) {
  return copy[kind + '.' + id] ?? id
}

function roleNames(copy: Copy, roles: string[], locale: Locale) {
  return roles.length ? new Intl.ListFormat(locale).format(roles.map(role => label(copy, 'role', role))) : copy.none
}

function RuleEditor({ action, policy, copy, locale, saving, save, cancel }: {
  action: PermissionAction; policy: PermissionPolicy; copy: Copy; locale: Locale
  saving: boolean; save: (change: PermissionChange) => void; cancel: () => void
}) {
  const [custom, setCustom] = useState(action.overridden)
  const [selected, setSelected] = useState(action.roles)
  const original = action.proxyCondition
  const [claim, setClaim] = useState<ClaimField | ''>(original?.claim ?? '')
  const [claimValue, setClaimValue] = useState(original?.value ?? '')
  const [options, setOptions] = useState<ClaimOptions | null>(null)
  const [optionsError, setOptionsError] = useState('')
  const [attempt, setAttempt] = useState(0)
  const needsOptions = !!claim
  useEffect(() => {
    if (!needsOptions) return
    const controller = new AbortController()
    setOptions(null)
    setOptionsError('')
    requestClaimOptions(policy.subject, policy.organizationId, controller.signal).then(result => {
      if (!controller.signal.aborted) setOptions(result)
    }).catch(failure => {
      if (controller.signal.aborted) return
      const code = failure instanceof Error ? failure.message : ''
      setOptionsError(['signInRequired', 'denied', 'accountChanged', 'unconfigured'].includes(code) ? code : 'optionsUnavailable')
    })
    return () => controller.abort()
  }, [needsOptions, policy.subject, policy.organizationId, attempt])

  const available = claim ? options?.[claim] ?? [] : []
  const configured = claim ? siteClaimValues(policy.actions, claim, available) : []
  const conditionChanged = claim !== (original?.claim ?? '') || (claim !== '' && claimValue !== original?.value)
  const valid = !claim || available.includes(claimValue) || configured.includes(claimValue)
  const changed = conditionChanged || custom !== action.overridden || (custom && policy.roles.some(role => selected.includes(role) !== action.roles.includes(role)))
  return <form className="permission-editor" onSubmit={event => {
    event.preventDefault()
    if (!valid) return
    save({ organizationId: policy.organizationId, revision: policy.revision, action: action.id,
      roles: custom ? selected : null,
      ...(conditionChanged && { proxyCondition: claim ? { claim, value: claimValue } : null }) })
  }}>
    <fieldset disabled={saving}>
      <legend>{copy.editFor.replace('{action}', label(copy, 'action', action.id))}</legend>
      <label><input type="radio" name="source" checked={!custom} onChange={() => setCustom(false)} />
        {copy.useDefault.replace('{roles}', roleNames(copy, action.defaultRoles, locale))}</label>
      <label><input type="radio" name="source" checked={custom} onChange={() => setCustom(true)} />{copy.useCustom}</label>
      {custom && <div className="permission-choices">{policy.roles.map(role => <label key={role}>
        <input type="checkbox" checked={selected.includes(role)} onChange={event => {
          const checked = event.currentTarget.checked
          setSelected(previous => checked ? [...previous, role] : previous.filter(item => item !== role))
        }} />{label(copy, 'role', role)}</label>)}</div>}
    </fieldset>
    {action.supportsProxyCondition && <fieldset className="proxy-condition" disabled={saving}>
      <legend>{copy.proxyCondition}</legend>
      <p id="proxy-condition-help">{copy.proxyHelp}</p>
      <label>{copy.proxyField}
        <select value={claim} aria-describedby="proxy-condition-help" onChange={event => {
          const field = claimFields.find(item => item === event.target.value) ?? ''
          setClaim(field)
          setClaimValue(field === original?.claim ? original.value : '')
        }}>
          <option value="">{copy.noCondition}</option>
          {claimFields.map(field => <option key={field} value={field}>{copy['claim.' + field]}</option>)}
        </select>
      </label>
      {claim && <>
        <label>{copy.claimValue}
          <select value={claimValue} required onChange={event => setClaimValue(event.target.value)}>
            <option value="">{copy.chooseValue}</option>
            {available.length > 0 && <optgroup label={copy.nyxidValues}>
              {available.map(value => <option key={value} value={value}>{value}</option>)}
            </optgroup>}
            {configured.length > 0 && <optgroup label={copy.siteValues}>
              {configured.map(value => <option key={value} value={value}>{value}</option>)}
            </optgroup>}
          </select>
        </label>
        <small>{copy.optionsScope}</small>
        {optionsError ? <div><p role="alert">{copy[optionsError]}</p>
          <button className="secondary-button" type="button" onClick={() => setAttempt(v => v + 1)}>{copy.retryOptions}</button>
        </div> : !options ? <p role="status">{copy.loadingOptions}</p>
          : available.length === 0 && <p role="status">{copy.noValues}</p>}
      </>}
    </fieldset>}
    <div className="permission-controls">
      <button className="primary-button" disabled={!valid || !changed || saving}>{saving ? copy.saving : copy.save}</button>
      <button type="button" className="secondary-button" disabled={saving} onClick={cancel}>{copy.cancel}</button>
    </div>
  </form>
}

function PolicyEditor({ subject, locale, refreshAccount }: { subject: string; locale: Locale; refreshAccount: () => Promise<void> }) {
  const copy = messages(locale, 'permissions')
  const [policy, setPolicy] = useState<PermissionPolicy | null>(null)
  const [editing, setEditing] = useState<string | null>(null)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState('')
  const [saved, setSaved] = useState('')
  const current = useRef<AbortController | null>(null)
  const synchronize = useCallback(async (change?: PermissionChange) => {
    current.current?.abort()
    const request = new AbortController()
    current.current = request
    setError('')
    setSaved('')
    setSaving(Boolean(change))
    if (!change) { setPolicy(null); setEditing(null) }
    try {
      const confirmed = await requestPermissions(subject, request.signal, change)
      if (request.signal.aborted) return
      setPolicy(confirmed)
      setEditing(null)
      if (change) setSaved(change.action)
    } catch (failure) {
      if (request.signal.aborted) return
      const code = failure instanceof Error ? failure.message : ''
      setError(['accountChanged', 'denied', 'signInRequired', 'conflict', 'unconfigured'].includes(code) ? code : change ? 'saveFailed' : 'unavailable')
      setPolicy(null)
      setEditing(null)
    } finally {
      if (!request.signal.aborted) setSaving(false)
    }
  }, [subject])
  useEffect(() => {
    void synchronize()
    return () => current.current?.abort()
  }, [synchronize])

  if (error) return <section className="permission-state">
    <p role="alert">{copy[error]}</p>
    <button type="button" className="secondary-button" onClick={() => error === 'accountChanged' ? void refreshAccount() : void synchronize()}>
      <RefreshCw size={15} aria-hidden="true" />{error === 'accountChanged' ? copy.checkAccount : copy.reload}
    </button>
  </section>
  if (!policy) return <p className="permission-state" role="status">{copy.loading}</p>
  return <>
    <dl className="permission-identity">
      <div><dt>{copy.organization}</dt><dd><code>{policy.organizationId}</code></dd></div>
      <div><dt>{copy.currentRole}</dt><dd>{label(copy, 'role', policy.currentRole)}</dd></div>
    </dl>
    <section aria-labelledby="action-heading" className="permission-panel">
      <header><h2 id="action-heading">{copy.actions}</h2>
        <button type="button" className="secondary-button" disabled={saving} onClick={() => void synchronize()}>
          <RefreshCw size={15} aria-hidden="true" />{copy.reload}</button></header>
      {policy.actions.map(action => <article key={action.id} className="permission-action">
        <div className="permission-row"><div><h3>{label(copy, 'action', action.id)}</h3>
          {copy['action.' + action.id] && <code>{action.id}</code>}</div>
          {editing !== action.id && <button type="button" className="secondary-button" disabled={saving || editing !== null}
            aria-label={copy.editFor.replace('{action}', label(copy, 'action', action.id))}
            onClick={() => { setEditing(action.id); setSaved('') }}>{copy.edit}</button>}</div>
        <dl className="permission-mapping">
          <dt>{copy.allowed}</dt><dd>{roleNames(copy, action.roles, locale)}</dd>
          {action.supportsProxyCondition && <>
            <dt>{copy.proxyCondition}</dt><dd>{action.proxyCondition
              ? <>{copy['claim.' + action.proxyCondition.claim]} · <code><bdi>{action.proxyCondition.value}</bdi></code></>
              : copy.noCondition}</dd>
          </>}
          <dt>{copy.source}</dt><dd>{action.overridden ? copy.database : copy.code}</dd>
          {action.overridden && <><dt>{copy.code}</dt><dd>{roleNames(copy, action.defaultRoles, locale)}</dd></>}
        </dl>
        {editing === action.id && <RuleEditor action={action} policy={policy} copy={copy} locale={locale}
          saving={saving} save={change => void synchronize(change)} cancel={() => setEditing(null)} />}
      </article>)}
      {saved && <p className="permission-saved" role="status">{copy.saved.replace('{action}', label(copy, 'action', saved))}</p>}
    </section>
  </>
}

export function PermissionsPage({ locale, account, guideFirst }: { locale: Locale; account: BrowserAccount; guideFirst: boolean }) {
  const copy = messages(locale, 'permissions')
  const session = messages(locale, 'account')
  const subject = account.session?.user?.subject
  return <main className="shell permissions">
    <a className="back-link" href={pageHref(locale, 'account')}><ArrowLeft size={15} aria-hidden="true" />{session.title}</a>
    <h1 id="permissions-heading" tabIndex={-1}>{copy.title}</h1>
    {guideFirst ? <PermissionGuide locale={locale} />
      : <a className="guide-jump" href="#permission-guide">{messages(locale, 'permissionGuide').jump}</a>}
    {account.error ? <div className="permission-state"><p role="alert">{session[account.error]}</p>
      <button type="button" className="secondary-button" onClick={account.refresh}>{session.check}</button></div>
      : !account.session || account.leaving ? <p role="status">{account.leaving ? session.signingOut : session.checking}</p>
      : subject ? <PolicyEditor key={subject} locale={locale} subject={subject} refreshAccount={account.refresh} />
      : <p className="permission-state">{copy.signInRequired} <a href={pageHref(locale, 'account')}>{session.title}</a></p>}
    {!guideFirst && <PermissionGuide locale={locale} />}
  </main>
}
