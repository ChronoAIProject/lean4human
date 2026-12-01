import { readFile } from 'node:fs/promises'
import { relative } from 'node:path'
import { fileURLToPath } from 'node:url'
import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import { compileGuide, guideEdition } from './src/guideMarkdown.ts'

const root = (path: string) => fileURLToPath(new URL(path, import.meta.url))
const repo = process.env.SOURCE_REPOSITORY || 'ChronoAIProject/chrono-app-template'
const sourceUrl = 'https://github.com/' + repo

export default defineConfig({
  define: { 'import.meta.env.VITE_SOURCE_URL': JSON.stringify(sourceUrl) },
  plugins: [react(), {
    name: 'repository-developer-guides',
    enforce: 'pre',
    async load(id) {
      const [path, query] = id.split('?')
      if (query !== 'guide') return
      const file = relative(root('../docs/'), path)
      if (!guideEdition(file)) return
      this.addWatchFile(path)
      const html = compileGuide(await readFile(path, 'utf8'), file, sourceUrl)
      return 'export default ' + JSON.stringify(html)
    },
  }],
  server: {
    fs: { allow: [root('./'), root('../locales.json'), root('../docs/')] },
    proxy: { '/api': 'http://127.0.0.1:3001' },
  },
})
