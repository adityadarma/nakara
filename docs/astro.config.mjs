// @ts-check
import { defineConfig } from 'astro/config'
import starlight from '@astrojs/starlight'
import { unified } from '@astrojs/markdown-remark'

const base = process.env.GITHUB_ACTIONS ? '/nakara' : '/'

// Markdown links are written as `/section/page/`. Astro does not add `base` to
// them, so prefix it here; otherwise they 404 below /nakara on GitHub Pages.
function rehypeBaseLinks() {
  const prefix = base.replace(/\/$/, '')
  return (tree) => {
    const visit = (node) => {
      const href = node.type === 'element' && node.tagName === 'a' ? node.properties?.href : undefined
      if (prefix && typeof href === 'string' && href.startsWith('/') && !href.startsWith('//')) {
        node.properties.href = prefix + href
      }
      node.children?.forEach(visit)
    }
    visit(tree)
  }
}

// https://astro.build/config
export default defineConfig({
  site: 'https://adityadarma.github.io',
  // GitHub Pages serves this project below /nakara; local development uses
  // the root path so navigation works at http://localhost:4321/.
  base,
  markdown: { processor: unified({ rehypePlugins: [rehypeBaseLinks] }) },
  integrations: [
    starlight({
      title: 'Nakara',
      description: 'A modular web and background-job framework for Rust.',
      favicon: '/favicon.svg',
      social: [{ icon: 'github', label: 'GitHub', href: 'https://github.com/adityadarma/nakara' }],
      editLink: { baseUrl: 'https://github.com/adityadarma/nakara/edit/main/docs/' },
      sidebar: [
        {
          label: 'Getting Started',
          items: [
            { label: 'Introduction', slug: 'getting-started/introduction' },
            { label: 'Installation', slug: 'getting-started/installation' },
            { label: 'Your First Project', slug: 'getting-started/first-project' },
            { label: 'Directory Structure', slug: 'getting-started/directory-structure' },
            { label: 'Configuration', slug: 'getting-started/configuration' },
            { label: 'The nakara CLI', slug: 'getting-started/cli' },
          ],
        },
        {
          label: 'The Basics',
          items: [
            { label: 'Application and Providers', slug: 'basics/application' },
            { label: 'Modules', slug: 'basics/modules' },
            { label: 'Routing and Controllers', slug: 'basics/routing' },
            { label: 'Middleware', slug: 'basics/middleware' },
            { label: 'Requests and Responses', slug: 'basics/requests-responses' },
            { label: 'Error Responses', slug: 'basics/errors' },
            { label: 'Validation', slug: 'basics/validation' },
            { label: 'Views', slug: 'basics/views' },
            { label: 'Logging', slug: 'basics/logging' },
            { label: 'Console Commands', slug: 'basics/console' },
          ],
        },
        {
          label: 'Database',
          items: [
            { label: 'Getting Started', slug: 'database/getting-started' },
            { label: 'Query Builder', slug: 'database/query-builder' },
            { label: 'Models', slug: 'database/models' },
            { label: 'Relationships', slug: 'database/relationships' },
            { label: 'Migrations and Seeders', slug: 'database/migrations' },
          ],
        },
        {
          label: 'Security',
          items: [
            { label: 'Authentication', slug: 'security/authentication' },
            { label: 'Authorization', slug: 'security/authorization' },
            { label: 'Sessions and CSRF', slug: 'security/sessions' },
            { label: 'Hashing', slug: 'security/hashing' },
            { label: 'Encryption', slug: 'security/encryption' },
          ],
        },
        {
          label: 'Digging Deeper',
          items: [
            { label: 'Cache', slug: 'digging-deeper/cache' },
            { label: 'Queues', slug: 'digging-deeper/queues' },
            { label: 'Task Scheduling', slug: 'digging-deeper/scheduling' },
            { label: 'File Storage', slug: 'digging-deeper/storage' },
            { label: 'Mail', slug: 'digging-deeper/mail' },
            { label: 'Events', slug: 'digging-deeper/events' },
            { label: 'Redis', slug: 'digging-deeper/redis' },
          ],
        },
        {
          label: 'Reference',
          items: [
            { label: 'Environment Variables', slug: 'reference/environment' },
            { label: 'Cargo Features', slug: 'reference/features' },
            { label: 'Testing', slug: 'reference/testing' },
            { label: 'Writing Packages', slug: 'reference/packages' },
            { label: 'Architecture', slug: 'reference/architecture' },
          ],
        },
      ],
    }),
  ],
})
