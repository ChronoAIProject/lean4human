import { useEffect } from 'react'
import type { Device } from './portalTools'
import {
  ArrowLeft, Check, Download, Monitor, RotateCcw, Smartphone, SquareDashed,
} from 'lucide-react'
import { AppPage } from './AppPage'
import { layouts, themes } from './config'
import type { AppConfig } from './config'
import { pageHref } from './locale'
import type { Locale } from './locale'
import { messages } from './messages'

export function Studio({ draft, update, reset, locale, device, setDevice, notice, download }: {
  locale: Locale; draft: AppConfig; update: (value: AppConfig) => void; reset: () => void
  device: Device; setDevice: (device: Device) => void; notice: string; download: () => void
}) {
  const t = messages(locale, 'studio')
  const app = messages(locale, 'app')
  useEffect(() => {
    if (location.hash === '#settings') document.getElementById('settings')?.scrollIntoView()
  }, [locale])
  return <main className="shell studio">
    <div className="page-heading">
      <div><a className="back-link" href={pageHref(locale, 'overview')}><ArrowLeft size={13} /> {t.overview}</a><h1>{t.title}</h1></div>
      <button className="primary-button" onClick={download}><Download size={16} /> {t.export}</button>
    </div>
    <p className="studio-intro">{t.intro}</p>
    <div className="studio-grid">
      <section className="canvas-panel">
        <header className="panel-bar">
          <span className="panel-label"><SquareDashed size={16} />{t.preview}</span>
          <div className="device-switch" aria-label={t.size} role="group">
            <button aria-label={t.desktop} aria-pressed={device === 'desktop'} onClick={() => setDevice('desktop')}><Monitor size={16} /></button>
            <button aria-label={t.mobile} aria-pressed={device === 'mobile'} onClick={() => setDevice('mobile')}><Smartphone size={15} /></button>
          </div>
        </header>
        <div className={'canvas-bed device-' + device}><div className="canvas-frame"><AppPage locale={locale} config={draft} preview /></div></div>
      </section>
      <section id="settings" className="inspector" aria-label={t.settings} tabIndex={-1}>
        <fieldset>
          <legend>{app.layout}</legend>
          {layouts.map(id => <label className="choice" key={id}>
            <input type="radio" name="layout" value={id} checked={draft.layout === id} onChange={() => update({ ...draft, layout: id })} />
            <span aria-hidden="true" className={'wireframe wire-' + id}><i /><b /><em /></span>
            <span className="choice-copy"><strong>{app[id]}</strong><small>{t[id]}</small></span>
            <span className="radio-mark" aria-hidden="true">{draft.layout === id && <Check size={11} />}</span>
          </label>)}
        </fieldset>
        <fieldset>
          <legend>{app.palette}</legend>
          {themes.map(id => <label className="choice" key={id}>
            <input type="radio" name="theme" value={id} checked={draft.theme === id} onChange={() => update({ ...draft, theme: id })} />
            <span aria-hidden="true" className={'swatches swatch-' + id}><i /><i /><i /></span>
            <span className="choice-copy"><strong>{app[id]}</strong><small>{t[id]}</small></span>
            <span className="radio-mark" aria-hidden="true">{draft.theme === id && <Check size={11} />}</span>
          </label>)}
        </fieldset>
        <button className="reset-button" onClick={reset}><RotateCcw size={14} /> {t.reset}</button>
      </section>
    </div>
    <p className="notice" role="status">{t[notice]}</p>
  </main>
}
