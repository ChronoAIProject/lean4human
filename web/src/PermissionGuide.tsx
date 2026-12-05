import type { ReactNode } from 'react'
import type { Locale } from './locale'
import { messages } from './messages'
import './permissionGuide.css'

function Branches({ items }: { items: ReactNode[] }) {
  return <ul className="guide-branches">{items.map((item, index) => <li key={index}>
    <span className="guide-wire" aria-hidden="true">{index === items.length - 1 ? '└─' : '├─'}</span>
    <div>{item}</div>
  </li>)}</ul>
}

export function PermissionGuide({ locale }: { locale: Locale }) {
  const copy = messages(locale, 'permissionGuide')
  return <section id="permission-guide" className="permission-guide" aria-labelledby="guide-heading">
    <header><h2 id="guide-heading" tabIndex={-1}>{copy.title}</h2>
      <p>{copy.example} · <strong>{copy.exampleAction}</strong></p></header>
    <div className="guide-paths">
      <section><h3>{copy.configure}</h3>
        <ol className="guide-steps">
          <li>{copy.login}</li>
          <li>{copy.adminCheck}
            <Branches items={[copy.notAdmin, <>{copy.admin}
              <p>{copy.condition}</p><Branches items={[copy.none, copy.set]} /></>]} />
          </li>
        </ol>
      </section>
      <section><h3>{copy.invoke}</h3>
        <ol className="guide-steps">
          <li>{copy.call}</li>
          <li>{copy.gateway}
            <Branches items={[copy.gatewayDeny, <>{copy.signed}
              <dl className="guide-claims">
                <dt><code>sub</code></dt><dd>{copy.sub}</dd>
                <dt><code>nyx_service_id</code></dt><dd>{copy.service}</dd>
                <dt><code>roles / groups / permissions</code></dt><dd>{copy.claims}</dd>
              </dl></>]} />
          </li>
          <li>{copy.checks}
            <ul className="guide-checks">{[copy.orgRole, copy.conditionCheck, copy.resource].map(text => <li key={text}>{text}</li>)}</ul>
            <Branches items={[<strong>{copy.allow}</strong>,copy.deny]} />
          </li>
        </ol>
      </section>
    </div>
    <section className="guide-examples"><h3>{copy.compare}</h3>
      <dl>{['your','colleague','org'].map(kind => <div key={kind}>
        <dt>{copy[kind === 'your' ? 'yourKeys' : kind + 'Key']}</dt>
        <dd><span className="guide-wire" aria-hidden="true">→</span><div><strong>{copy[kind + 'Subject']}</strong><p>{copy[kind + 'Result']}</p></div></dd>
      </div>)}</dl>
      <p className="guide-revoked">{copy.revoked}</p>
    </section>
  </section>
}
