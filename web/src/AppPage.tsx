import {
  ArrowRight, ArrowUpRight, BookOpen, Braces, ChevronRight, FileJson2,
  Layers3, LayoutTemplate, Palette, Rocket,
} from 'lucide-react'
import type { AppConfig } from './config'
import { resourceLinks, messages } from './messages'
import { pageHref } from './locale'
import type { Locale } from './locale'
import { Orbit } from './Orbit'

export function AppPage({ config, locale, preview = false }: { config: AppConfig; locale: Locale; preview?: boolean }) {
  const { name, layout, theme } = config
  const t = messages(locale, 'app')
  const Heading = preview ? 'h2' : 'h1'
  const links = resourceLinks(locale)
  const resources = [
    { key: 'studio', icon: LayoutTemplate, href: preview ? '#settings' : pageHref(locale, 'studio'), tone: 'violet' },
    { key: 'developers', icon: BookOpen, href: pageHref(locale, 'developers'), tone: 'blue' },
    { key: 'api', icon: Braces, href: links.openapi, tone: 'blue', newTab: true },
    { key: 'deploy', icon: Rocket, href: links.deployment, tone: 'amber' },
  ]
  return <div className={'app-page layout-' + layout}>
    <section className="app-hero">
      <div className="hero-art" aria-hidden="true"><Orbit theme={theme} /></div>
      <div className="hero-content">
        <span className="hero-context"><span className="context-line" />{t.context}</span>
        <Heading>{name}</Heading>
        <p>{t.description}</p>
        <a className="primary-button" href={links.create} target="_blank" rel="noreferrer">{t.create}<ArrowRight size={15} /></a>
      </div>
    </section>
    <div className="workspace-content">
      <section className="resources">
        <header className="section-heading"><h2>{t.resources}</h2></header>
        <div className="resource-list">
          {resources.map(({ key, icon: Icon, href, tone, newTab }) =>
            <a className="resource-link" key={key} href={href}
              target={newTab ? '_blank' : undefined} rel={newTab ? 'noreferrer' : undefined}>
              <span className={'resource-icon tone-' + tone}><Icon size={20} strokeWidth={1.65} /></span>
              <span className="resource-copy"><strong>{t[key]}</strong><small>{t[key + 'Detail']}</small></span>
              {newTab ? <ArrowUpRight className="resource-arrow" size={16} /> : <ChevronRight className="resource-arrow" size={16} />}
            </a>)}
        </div>
      </section>
      <section className="settings-summary">
        <header className="section-heading"><h2>{t.settings}</h2></header>
        <div className="summary-card">
          <dl>
            <div><dt><Layers3 size={15} />{t.layout}</dt><dd>{t[layout]}</dd></div>
            <div><dt><Palette size={15} />{t.palette}</dt><dd><i className="color-dot" />{t[theme]}</dd></div>
          </dl>
          <div className="config-source"><FileJson2 size={15} /><code>app.config.json</code></div>
        </div>
      </section>
    </div>
  </div>
}
