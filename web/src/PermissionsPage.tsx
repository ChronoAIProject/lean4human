import { PermissionGuide } from './PermissionGuide'
import { useCallback, useEffect, useRef, useState } from 'react'
import { ArrowLeft, RefreshCw } from 'lucide-react'
import { pageHref } from './locale'
import type { Locale } from './locale'
import { messages } from './messages'
import { claimFields, conditionFields, requestClaimOptions, requestPermissions, siteClaimValues, validClaimValue } from './permissions'
import type { ClaimField, ClaimOptions, FieldConditions, PermissionAction, PermissionChange, PermissionPolicy } from './permissions'
import type { BrowserAccount } from './useBrowserAccount'
import './permissions.css'

type Copy = Record<string, string>

function label(copy: Copy, kind: 'action' | 'role', id: string) {
  return copy[kind + '.' + id] ?? id
}

function roleNames(copy: Copy, roles: string[], locale: Locale) {
  return roles.length ? new Intl.ListFormat(locale, { type: 'disjunction' }).format(roles.map(role => label(copy, 'role', role))) : copy.none
}

function ConditionSummary({ fields, copy, locale }: { fields: FieldConditions; copy: Copy; locale: Locale }) {
  const active = claimFields.filter(field => fields[field] !== undefined)
  if (active.length === 0) return <>{copy.noCondition}</>
  const alternatives = new Intl.ListFormat(locale, { type: 'disjunction' })
  return <ul className="condition-summary">{active.map(field => <li key={field}>
    {copy['claim.' + field]} · {fields[field]!.length === 0 ? copy.chooseValue :
      alternatives.formatToParts(fields[field]!).map((part, index) => part.type === 'element'
        ? <code key={index}><bdi>{part.value}</bdi></code> : part.value)}
  </li>)}</ul>
}

function RuleEditor({ action, policy, copy, locale, saving, save, cancel }: {
  action: PermissionAction; policy: PermissionPolicy; copy: Copy; locale: Locale
  saving: boolean; save: (change: PermissionChange) => void; cancel: () => void
}) {
  const [custom, setCustom] = useState(action.overridden)
  const [selected, setSelected] = useState(action.roles)
  const original = conditionFields(action.proxyCondition)
  const [fields, setFields] = useState<FieldConditions>(original)
  const [pending, setPending] = useState<Partial<Record<ClaimField, string>>>({})
  const [options, setOptions] = useState<ClaimOptions | null>(null)
  const [optionsError, setOptionsError] = useState('')
  const [attempt, setAttempt] = useState(0)
  const needsOptions = Object.keys(fields).length > 0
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

  function setField(field: ClaimField, values: string[] | undefined) {
    if (values === undefined) setPending(previous => ({ ...previous, [field]: '' }))
    setFields(previous => {
      const next = { ...previous }
      if (values === undefined) delete next[field]
      else next[field] = values
      return next
    })
  }

  const conditionChanged = claimFields.some(field => {
    const values = fields[field]
    const stored = original[field]
    if (!values || !stored) return values !== stored
    return values.length !== stored.length || values.some(value => !stored.includes(value))
  })
  const pendingValue = claimFields.some(field => pending[field])
  const valid = !pendingValue && claimFields.every(field => fields[field]?.length !== 0)
  const effectiveRoles = custom ? selected : action.defaultRoles
  const changed = conditionChanged || custom !== action.overridden || (custom && policy.roles.some(role => selected.includes(role) !== action.roles.includes(role)))
  return <form className="permission-editor" onSubmit={event => {
    event.preventDefault()
    if (!valid) return
    save({ organizationId: policy.organizationId, revision: policy.revision, action: action.id,
      roles: custom ? selected : null,
      ...(conditionChanged && { proxyCondition: needsOptions ? fields : null }) })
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
      <p>{copy.proxyHelp}</p>
      {claimFields.map(field => {
        const values = fields[field]
        const available = options?.[field] ?? []
        const configured = siteClaimValues(policy.actions, field, available)
        const draft = pending[field] ?? ''
        const duplicate = values?.includes(draft) ?? false
        const canAdd = validClaimValue(draft) && !duplicate

        function addIdentifier() {
          if (!values || !canAdd) return
          setField(field, [...values, draft])
          setPending(previous => ({ ...previous, [field]: '' }))
        }
        return <div key={field} className="condition-field">
          <label className="condition-toggle"><input type="checkbox" checked={values !== undefined}
            onChange={event => setField(field, event.target.checked ? [] : undefined)} />
            {copy['claim.' + field]}</label>
          {values !== undefined && <div className="condition-values">
            {values.length > 0 && <ul>{values.map(value => <li key={value}><code><bdi>{value}</bdi></code>
              {!available.includes(value) && !configured.includes(value) && <small>{copy.providedSource}</small>}
              <button type="button" className="secondary-button"
                aria-label={copy.removeValue.replace('{value}', () => value)}
                onClick={() => setField(field, values.filter(item => item !== value))}>{copy.remove}</button>
            </li>)}</ul>}
            <label>{copy.addValue.replace('{field}', copy['claim.' + field])}
              <select value="" onChange={event => setField(field, [...values, event.target.value])}>
                <option value="" disabled>{copy.chooseValue}</option>
                {available.length > 0 && <optgroup label={copy.nyxidValues}>
                  {available.map(value => <option key={value} value={value} disabled={values.includes(value)}>{value}</option>)}
                </optgroup>}
                {configured.length > 0 && <optgroup label={copy.siteValues}>
                  {configured.map(value => <option key={value} value={value} disabled={values.includes(value)}>{value}</option>)}
                </optgroup>}
              </select>
            </label>
            {options && available.length === 0 && <small>{copy.noValues}</small>}
            <label>{copy.provideValue.replace('{field}', copy['claim.' + field])}
              <textarea rows={1} value={draft} spellCheck={false} autoCapitalize="none"
                aria-describedby={'provided-help-' + field} aria-invalid={!!draft && !validClaimValue(draft)}
                onChange={event => {
                  const value = event.currentTarget.value
                  setPending(previous => ({ ...previous, [field]: value }))
                }}
                onKeyDown={event => {
                  if (event.key === 'Enter' && !event.nativeEvent.isComposing) {
                    event.preventDefault()
                    addIdentifier()
                  }
                }} />
            </label>
            <small id={'provided-help-' + field}>{copy.providedHelp}</small>
            {draft && <small role="status">{!validClaimValue(draft) ? copy.invalidValue :
              duplicate ? copy.duplicateValue : copy.pendingValue}</small>}
            <button className="secondary-button" type="button" disabled={!canAdd}
              onClick={addIdentifier}>{copy.useValue}</button>
            {values.length === 0 && !draft && <small>{copy.emptyCondition}</small>}
          </div>}
        </div>
      })}
      {needsOptions && <>
        <small>{copy.optionsScope}</small>
        {optionsError ? <div><p role="alert">{copy[optionsError]}</p>
          <button className="secondary-button" type="button" onClick={() => setAttempt(v => v + 1)}>{copy.retryOptions}</button>
        </div> : !options && <p role="status">{copy.loadingOptions}</p>}
      </>}
    </fieldset>}
    <dl className="permission-preview" aria-live="polite">
      <dt>{copy.webPreview}</dt><dd>{effectiveRoles.length
        ? copy.rolePreview.replace('{roles}', roleNames(copy, effectiveRoles, locale)) : copy.denyAll}</dd>
      <dt>{copy.agentPreview}</dt><dd>{copy['agentPreview.' + action.id] ?? (effectiveRoles.length === 0 ? copy.denyAll : pendingValue ? copy.pendingValue : !valid ? copy.emptyCondition : <>
          {copy.agentRolePreview.replace('{roles}', roleNames(copy, effectiveRoles, locale))}
          {needsOptions && <><p>{copy.requiresAll}</p><ConditionSummary fields={fields} copy={copy} locale={locale} /></>}
        </>)}</dd>
    </dl>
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
            <dt>{copy.proxyCondition}</dt><dd><ConditionSummary fields={conditionFields(action.proxyCondition)}
              copy={copy} locale={locale} /></dd>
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
