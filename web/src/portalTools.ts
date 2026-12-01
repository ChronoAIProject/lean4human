import type { AssistantHost, Json, ToolResult, z as schemas } from '@chronoai/nyx-assistant-sdk'
import { layouts, themes } from './config.ts'
import type { AppConfig, Layout, Theme } from './config.ts'
import { developerTopics, locales, portalPages } from './locale.ts'
import type { DeveloperTopic, Locale, Page } from './locale.ts'
import type { BrowserSession } from './account.ts'

export const resources = ['create', 'source', 'docs', 'config', 'openapi', 'deployment', 'oauth'] as const
export type Resource = typeof resources[number]
export type Device = 'desktop' | 'mobile'
export type Preview = { layout?: Layout; theme?: Theme; device?: Device }
export type Portal = {
  page: Page
  locale: Locale
  base: AppConfig
  draft: AppConfig
  device: Device
  navigate: (page: Page) => void
  language: (locale: Locale) => void
  preview: (selection: Preview) => void
  reset: () => void
  download: () => void
  resource: (resource: Resource) => string
  guide: (topic: DeveloperTopic) => string | null
  account: (signal: AbortSignal, expected?: string) => Promise<BrowserSession>
  signIn: () => boolean
  logout: (subject: string, signal: AbortSignal) => Promise<BrowserSession>
}

export function portalContext({ page, locale, base, draft, device }: Portal) {
  return { page, locale, app: base.name, published: { layout: base.layout, theme: base.theme },
    studio: { layout: draft.layout, theme: draft.theme, device }, languages: locales.map(({ code }) => code) }
}

const success = (value: Json): ToolResult => ({ ok: true, value })
const denied = (): ToolResult => ({ ok: false, code: 'account_mismatch',
  message: 'Open Account and connect a personal NyxID key belonging to the current browser account.' })

export function registerPortalTools(host: AssistantHost, z: typeof schemas, portal: () => Portal, owner: () => string | null) {
  const empty = z.object({})
  function readGuide(topic: DeveloperTopic): ToolResult {
    const content = portal().guide(topic)
    return content ? success(content) : { ok: false, code: 'guide_unavailable', message: 'This guide is missing from the current build.' }
  }
  const bindings = [
    host.registerTool({ name: 'portal_state', description: 'Read the active page, language, published appearance and Studio draft.', parameters: empty,
      execute: () => success(portalContext(portal())) }),
    host.registerTool({ name: 'navigate_page', description: 'Show a page in this developer portal.',
      parameters: z.object({ page: z.enum(portalPages) }),
      execute: ({ page }) => { portal().navigate(page); return success({ page }) } }),
    host.registerTool({ name: 'set_language', description: 'Switch the portal language in the current URL and remember the preference.',
      parameters: z.object({ locale: z.enum(locales.map(({ code }) => code)) }),
      execute: ({ locale }) => { portal().language(locale); return success({ locale }) } }),
    host.registerTool({ name: 'studio_preview', description: 'Open Studio and change the draft layout, palette or preview device.',
      parameters: z.object({ layout: z.enum(layouts).optional(), theme: z.enum(themes).optional(), device: z.enum(['desktop', 'mobile']).optional() }),
      execute: selection => { portal().preview(selection); return success(portalContext(portal()).studio) } }),
    host.registerTool({ name: 'studio_reset', description: 'Restore the Studio draft to the deployed app configuration.',
      parameters: empty, execute: () => { portal().reset(); return success(portalContext(portal()).studio) } }),
    host.registerTool({ name: 'studio_export', description: 'Request a browser download of the current Studio draft as app.config.json.',
      parameters: empty, execute: () => { portal().download(); return success({ requested: 'app.config.json' }) } }),
    host.registerTool({ name: 'portal_resource', description: 'Locate a developer link for creating an app, source, documentation, app configuration, OpenAPI, deployment or OAuth setup.',
      parameters: z.object({ resource: z.enum(resources) }), execute: ({ resource }) => success({ url: portal().resource(resource) }) }),
    host.registerTool({ name: 'read_developer_guide', description: 'Open and read the requested Developer Center topic in the selected language, including collapsed reference sections.',
      parameters: z.object({ topic: z.enum(developerTopics) }), execute: ({ topic }) => readGuide(topic) }),
    host.registerTool({ name: 'read_identity_guide', description: 'Open and read the identity guide in the selected language.',
      parameters: empty, execute: () => readGuide('identity') }),
    host.registerTool({ name: 'account_status', description: 'Check browser sign-in. Account details require a matching personal assistant grant.',
      parameters: empty, execute: async (_, signal) => {
        const subject = owner()
        const state = await portal().account(signal, subject ?? undefined)
        signal.throwIfAborted()
        if (subject && (owner() !== subject || state.user?.subject !== subject)) return denied()
        return success({ enabled: state.enabled, signedIn: Boolean(state.user), user: subject ? state.user : null })
      } }),
    host.registerTool({ name: 'account_action', description: 'Show NyxID sign-in for the visitor to continue, or sign the matching browser account out on request.',
      parameters: z.object({ action: z.enum(['sign_in', 'sign_out']) }), execute: async ({ action }, signal) => {
        if (action === 'sign_in') {
          return success({ page: 'account', signInLinkAvailable: portal().signIn() })
        }
        const subject = owner()
        if (!subject) return denied()
        await portal().logout(subject, signal)
        return success({ signedOut: true })
      } }),
  ]
  return () => { for (const remove of bindings) remove() }
}
