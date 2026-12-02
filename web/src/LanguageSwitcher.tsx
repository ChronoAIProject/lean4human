import { useEffect, useRef } from 'react'
import type { KeyboardEvent } from 'react'
import { Check, ChevronDown, Globe2 } from 'lucide-react'
import { languageLocation, locales, navigationEvent } from './locale'
import type { Locale } from './locale'

export function LanguageSwitcher({ locale, label, onSelect }: {
  locale: Locale
  label: string
  onSelect: (code: Locale) => void
}) {
  const disclosure = useRef<HTMLDetailsElement>(null)
  const trigger = useRef<HTMLElement>(null)
  const selected = locales.find(item => item.code === locale)
  const currentUrl = new URL(location.href)

  useEffect(() => {
    const menu = disclosure.current!
    function close() { menu.open = false }
    function outside(event: PointerEvent) {
      if (!event.composedPath().includes(menu)) close()
    }
    document.addEventListener('pointerdown', outside)
    window.addEventListener('popstate', close)
    window.addEventListener('hashchange', close)
    window.addEventListener(navigationEvent, close)
    return () => {
      document.removeEventListener('pointerdown', outside)
      window.removeEventListener('popstate', close)
      window.removeEventListener('hashchange', close)
      window.removeEventListener(navigationEvent, close)
    }
  }, [])

  function navigate(event: KeyboardEvent<HTMLDetailsElement>) {
    const menu = event.currentTarget
    if (menu.open && event.key === 'Escape') {
      event.preventDefault()
      menu.open = false
      trigger.current?.focus()
      return
    }
    if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) return
    if (!menu.open && (event.key === 'Home' || event.key === 'End')) return
    event.preventDefault()
    menu.open = true
    const links = Array.from(menu.querySelectorAll('a'))
    const index = links.findIndex(link => link === document.activeElement)
    let next = event.key === 'End' ? links.length - 1 : 0
    if (event.key === 'ArrowDown') next = (index + 1) % links.length
    if (event.key === 'ArrowUp') next = index <= 0 ? links.length - 1 : index - 1
    links[next]?.focus()
  }

  return <details className="language-selector" ref={disclosure} onKeyDown={navigate}
    onBlur={event => {
      if (!event.currentTarget.contains(event.relatedTarget)) event.currentTarget.open = false
    }}>
    <summary ref={trigger} aria-label={[label, selected?.label].join(', ')}>
      <Globe2 size={16} aria-hidden="true" />
      <span className="language-name" lang={locale}>{selected?.label}</span>
      <ChevronDown className="language-chevron" size={13} aria-hidden="true" />
    </summary>
    <nav className="language-menu" aria-label={label}>
      <div className="language-heading" aria-hidden="true">{label}</div>
      {locales.map(({ code, label: nativeName }) =>
        <a key={code} href={languageLocation(currentUrl, code)} hrefLang={code} lang={code}
          aria-current={code === locale ? 'true' : undefined}
          onClick={event => {
            if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey || event.button !== 0) return
            event.preventDefault()
            disclosure.current!.open = false
            trigger.current?.focus()
            onSelect(code)
          }}>
          <span>{nativeName}</span>
          {code === locale && <Check size={16} strokeWidth={2} aria-hidden="true" />}
        </a>)}
    </nav>
  </details>
}
