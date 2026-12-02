export const layouts = ['workspace', 'gallery', 'focus', 'corporate'] as const
export const themes = ['nyx', 'cma', 'chronoai'] as const

export type Layout = typeof layouts[number]
export type Theme = typeof themes[number]
export type AgentService = { id: string; catalogSlug?: string }
export type AppConfig = { name: string; layout: Layout; theme: Theme; assistant?: boolean; agentService?: AgentService }

export function isAppConfig(value: unknown): value is AppConfig {
  if (!value || typeof value !== 'object') return false
  const record = value as Record<string, unknown>
  const service = record.agentService as Partial<AgentService> | null | undefined
  if (service !== undefined && (!service || typeof service.id !== 'string' || !service.id ||
      (service.catalogSlug !== undefined && (typeof service.catalogSlug !== 'string' || !/^[a-z0-9][a-z0-9-]{0,127}$/.test(service.catalogSlug))))) return false
  return (record.assistant === undefined || typeof record.assistant === 'boolean') &&
    typeof record.name === 'string' && record.name.trim().length > 0 &&
    record.name === record.name.trim() && [...record.name].length <= 80 &&
    !/\p{Cc}/u.test(record.name) &&
    typeof record.layout === 'string' && layouts.some(id => id === record.layout) &&
    typeof record.theme === 'string' && themes.some(id => id === record.theme)
}

export function storedDraft(raw: string | null, base: AppConfig): AppConfig {
  if (!raw) return base
  try {
    const saved = JSON.parse(raw)
    if (isAppConfig(saved?.base) && isAppConfig(saved?.draft) &&
        saved.base.name === base.name && saved.base.theme === base.theme &&
        saved.base.layout === base.layout) {
      return saved.draft
    }
  } catch { /* Older or incomplete browser data can be discarded. */ }
  return base
}

export function configFile({ name, layout, theme }: AppConfig): string {
  return JSON.stringify({ name, layout, theme }, null, 2) + '\n'
}
