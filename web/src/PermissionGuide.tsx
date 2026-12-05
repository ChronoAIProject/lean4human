import type { Locale } from './locale'
import { messages } from './messages'
import './permissionGuide.css'

export function PermissionGuide({ locale }: { locale: Locale }) {
  const copy = messages(locale, 'permissionGuide')
  return <section className="permission-guide" aria-labelledby="permission-guide">
    <header><h2 id="permission-guide" tabIndex={-1}>{copy.title}</h2>
      <p>{copy.example} · <strong>{copy.exampleAction}</strong></p></header>
    <div className="guide-paths">
      <section><h3>{copy.configure}</h3>
        <pre aria-hidden="true">{`Browser session
  |
  +-- org admin --> edit policy
  \`-- other role -> deny edit

Personal Key --> user subject
Org Key -------> org subject`}</pre>
        <p>{copy.configureText}</p>
        <p>{copy.set}</p>
      </section>
      <section><h3>{copy.invoke}</h3>
        <pre aria-hidden="true">{`Agent Key
   |
   v
 NyxID -- deny scope --> stop
   |
   v
 signed identity    session
          |            |
          +-----+------+
                v
               App
                |
                +-- org role
                +-- claims *
                \`-- resource
                       |
                       v
                  allow / deny`}</pre>
        <p>{copy.gateway}</p><p>{copy.checks}</p><p>{copy.identity}</p>
      </section>
    </div>
    <section className="guide-alternatives">
      <h3>{copy.paths}</h3>
      <p>{copy.pathsIntro}</p>
      <pre aria-hidden="true">{`Agent claim alternatives
  |
  +-- editors AND draft.write
  |
  OR
  |
  \`-- on-call AND release.approve`}</pre>
      <p>{copy.pathsAccessible}</p>
      <dl className="guide-results">
        <div><dt>{copy.pairPass}</dt><dd>{copy.pairPassResult}</dd></div>
        <div><dt>{copy.pairDeny}</dt><dd>{copy.pairDenyResult}</dd></div>
        <div><dt>{copy.webCase}</dt><dd>{copy.webResult}</dd></div>
      </dl>
    </section>
    <section className="guide-examples"><h3>{copy.automation}</h3>
      <pre aria-hidden="true">{`Public index -> public GET
Draft QA -----> problem.read
Translation --> problem.edit
Publish job --> problem.publish
Proof replay -> proof.review
Site deploy --> chrono-cd`}</pre>
      <dl className="guide-results">{['indexer','qa','translation','scheduled','replay','deployment'].map(task => <div key={task}>
        <dt>{copy[task + 'Task']}</dt><dd>{copy[task + 'Access']}</dd>
      </div>)}</dl>
      <p>{copy.scopeAndDelegation}</p>
    </section>
    <section className="guide-examples"><h3>{copy.compare}</h3>
      <dl className="guide-results">{['your','colleague','org','foreign','revoked'].map(kind => <div key={kind}>
        <dt>{copy[kind + 'Key']}</dt><dd>{copy[kind + 'Result']}</dd>
      </div>)}</dl>
    </section>
  </section>
}
