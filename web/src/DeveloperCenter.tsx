import { ArrowLeft, ArrowRight, ArrowUpRight, Braces, ChevronRight, FileJson2, Fingerprint, Layers3, LayoutTemplate, MessagesSquare, Rocket, Terminal, UserRound } from 'lucide-react'
import type { MouseEvent } from 'react'
import { defaultLocale, developerTopics, docPath, locales, localized, isPortalPath, pageHref } from './locale'
import type { DeveloperTopic, Locale } from './locale'
import { docsUrl, messages, resourceLinks } from './messages'
import './developers.css'

const guides = import.meta.glob<string>([
  '../../docs/{quickstart,identity,architecture,deployment}.md',
  '../../docs/{quickstart,identity,architecture,deployment}.*.md',
], { eager: true, query: '?guide', import: 'default' })

const topicIcons = { quickstart: Terminal, identity: Fingerprint, architecture: Layers3, deployment: Rocket }
const topicTones = { identity: 'blue', architecture: 'violet', deployment: 'amber' }
const [, ...overviewTopics] = developerTopics

function actionLinks(locale: Locale) {
  const t = messages(locale, 'developers')
  const links = resourceLinks(locale)
  return {
    create: { label: t.create, href: links.create, icon: ArrowUpRight },
    studio: { label: t.studio, href: pageHref(locale, 'studio'), icon: LayoutTemplate },
    config: { label: 'app.config.json', href: links.config, icon: FileJson2 },
    liveConfig: { label: t.liveConfig, href: '/api/app', icon: FileJson2 },
    openapi: { label: t.openapi, href: links.openapi, icon: Braces },
    account: { label: t.account, href: pageHref(locale, 'account'), icon: UserRound },
    discussions: { label: t.discussions, href: pageHref(locale, 'discussions'), icon: MessagesSquare },
    deployment: { label: t.deployment, href: pageHref(locale, 'deployment'), icon: Rocket },
    deployDocs: { label: t.deployDocs, href: docsUrl('infra/chrono-cd/README.md', locale), icon: ArrowUpRight },
  }
}

function Action({ href, label, icon: Icon, primary = false }: ReturnType<typeof actionLinks>[keyof ReturnType<typeof actionLinks>] & { primary?: boolean }) {
  const external = !isPortalPath(href)
  return <a className={primary ? 'primary-button' : 'secondary-button'} href={href}
    target={external ? '_blank' : undefined} rel={external ? 'noreferrer' : undefined}>
    <Icon size={16} aria-hidden="true" />{label}
  </a>
}

const articleActions = {
  quickstart: ['create', 'liveConfig', 'studio', 'deployment'],
  identity: ['account', 'discussions', 'openapi'],
  architecture: ['config', 'openapi', 'deployment'],
  deployment: ['deployDocs', 'openapi'],
} as const

export function DeveloperCenter({ locale, topic, onLanguage }: { locale: Locale; topic?: DeveloperTopic; onLanguage: (next: Locale) => void }) {
  const t = messages(locale, 'developers')
  const links = actionLinks(locale)

  if (!topic) return <main className="shell developer-center" tabIndex={-1}>
    <header className="developer-hero">
      <div className="developer-intro">
        <h1>{t.title}</h1>
        <p>{t.intro}</p>
      </div>
      <section className="developer-feature" aria-labelledby="quickstart-heading">
        <span className="resource-icon tone-violet"><Terminal size={20} aria-hidden="true" /></span>
        <h2 id="quickstart-heading">{t.quickstart}</h2>
        <p>{t.quickstartDetail}</p>
        <a className="primary-button" href={pageHref(locale, 'quickstart')}>{t.start}<ArrowRight size={16} aria-hidden="true" /></a>
      </section>
    </header>
    <section className="developer-section" aria-labelledby="developer-guides-heading">
      <h2 id="developer-guides-heading">{t.guides}</h2>
      <div className="developer-topics">
        {overviewTopics.map(id => {
          const Icon = topicIcons[id]
          return <a className="developer-topic" href={pageHref(locale, id)} key={id}>
            <span className={'resource-icon tone-' + topicTones[id]}><Icon size={20} aria-hidden="true" /></span>
            <ChevronRight className="developer-topic-arrow" size={17} aria-hidden="true" />
            <h3>{t[id]}</h3>
            <p>{t[id + 'Detail']}</p>
          </a>
        })}
      </div>
    </section>
    <section className="developer-section developer-project" aria-labelledby="developer-project-heading">
      <h2 id="developer-project-heading">{t.projectLinks}</h2>
      <div className="developer-actions"><Action {...links.create} /><Action {...links.studio} /><Action {...links.config} /><Action {...links.openapi} /></div>
    </section>
  </main>

  const path = 'docs/' + topic + '.md'
  const editions = Object.fromEntries(locales.map(({ code }) => [code, guides['../../' + docPath(path, code)]]))
  const content = localized(editions, locale)

  function switchGuideLanguage(event: MouseEvent<HTMLElement>) {
    if (event.button !== 0 || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey || !(event.target instanceof Element)) return
    const href = event.target.closest('a')?.getAttribute('href')
    const language = topic && locales.find(({ code }) => href === pageHref(code, topic))
    if (!language) return
    event.preventDefault()
    onLanguage(language.code)
  }

  return <main className="shell developer-center developer-reading" tabIndex={-1}>
    <nav className="developer-index" aria-label={t.guides}>
      <a className="developer-back" href={pageHref(locale, 'developers')}><ArrowLeft size={16} aria-hidden="true" />{t.title}</a>
      <ul>
        {developerTopics.map(id => {
          const Icon = topicIcons[id]
          return <li key={id}><a href={pageHref(locale, id)} aria-current={topic === id ? 'page' : undefined}>
            <Icon size={16} aria-hidden="true" />{t[id]}
          </a></li>
        })}
      </ul>
    </nav>
    <div className="developer-article" data-topic={topic}>
      <div className="developer-actions">
        {articleActions[topic].map((id, index) => <Action key={id} {...links[id]} primary={index === 0} />)}
      </div>
      {content ? <article key={topic + '/' + locale} lang={editions[locale] ? locale : defaultLocale} onClick={switchGuideLanguage}
        dangerouslySetInnerHTML={{ __html: content }} />
        : <section className="developer-missing">
          <h1>{t[topic]}</h1>
          <p>{t.unavailable}</p>
          <a href={docsUrl(path, defaultLocale)} target="_blank" rel="noreferrer">{t.readSource} <ArrowUpRight size={15} aria-hidden="true" /></a>
        </section>}
    </div>
  </main>
}
