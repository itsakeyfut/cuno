// The public site: docs/ rendered with VitePress, English at the root and
// Japanese under /ja/. The pages are the repository's own Markdown; nothing
// here restates them. See docs/en/guides/README.md for the reading order the
// sidebar follows.
import { defineConfig, type DefaultTheme } from 'vitepress'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import toc from '../toc.json' with { type: 'json' }

const REPOSITORY = 'https://github.com/itsakeyfut/cuno'
// Where Pages serves the site; head tags are not given it, so they use it.
const BASE = '/cuno/'
const SITE = fileURLToPath(new URL('../', import.meta.url)).replaceAll(path.sep, '/')
const DOCS = fileURLToPath(new URL('../../docs/', import.meta.url))

type TocSection = { text: string; items: { text: string; link: string }[] }

// The sidebar for one language. toc.json names pages by their path under
// docs/<lang>/, so both languages share one list of paths and the test in
// tests/site_toc.rs can compare them. The news posts have none: they are a
// dated list in news/README.md, not part of the documentation's reading
// order (tests/site_news.rs holds the list).
function sidebar(sections: TocSection[], prefix: string): DefaultTheme.Sidebar {
  return {
    [`${prefix}news/`]: [],
    [prefix]: sections.map((section) => ({
      text: section.text,
      items: section.items.map((item) => ({
        text: item.text,
        link: prefix + item.link.replace(/\.md$/, ''),
      })),
    })),
  }
}

// GitHub's heading anchors, so that a link like specs/manifest.md#2-階層の設定
// lands on the same heading here as it does on GitHub, where code and specs
// cite them. GitHub lowercases, drops everything but letters, marks, numbers,
// `_`, `-` and spaces, and turns each space into `-` without collapsing runs:
// `cuno build` / `cuno check` becomes cuno-build--cuno-check. VitePress's own
// slug collapses that run and prefixes a leading digit with `_`.
function githubSlug(text: string): string {
  return text
    .trim()
    .toLowerCase()
    .replace(/[^\p{L}\p{M}\p{N}\p{Pc}\- ]/gu, '')
    .replace(/ /g, '-')
}

export default defineConfig({
  title: 'cuno',
  description: 'Build, run, test, format and lint C/C++ from one Cuno.toml',
  base: BASE,
  srcDir: '../docs',
  // Research notes are working material, not documentation (#624).
  srcExclude: ['research/**'],
  // docs/en/ is served at the root and docs/ja/ under /ja/.
  rewrites: { 'en/:rest*': ':rest*' },
  lastUpdated: false,
  // The logo and the terminal recording live in the repository's assets/,
  // beside the README that also shows them, and are served from there.
  // The query changes when the icon does: browsers cache a favicon apart from
  // the page and keep it across visits.
  head: [['link', { rel: 'icon', type: 'image/svg+xml', href: `${BASE}logo.svg?v=2` }]],
  vite: {
    publicDir: fileURLToPath(new URL('../../assets/', import.meta.url)),
    resolve: {
      // The pages live in docs/, outside this directory, so the `vue` their
      // compiled output imports would be looked for in docs/node_modules.
      // Resolve it from here, where npm installed it.
      alias: [
        { find: /^vue(\/.*)?$/, replacement: `${SITE}node_modules/vue$1` },
        // The outline's entries fold under their `##` (#1102). VitePress's
        // own outline item cannot fold, so the theme's takes its place
        // wherever the default theme imports it.
        {
          find: /^.*\/VPDocOutlineItem\.vue$/,
          replacement: `${SITE}.vitepress/theme/OutlineItem.vue`,
        },
      ],
    },
  },
  markdown: {
    anchor: { slugify: githubSlug },
    // Each page is compiled as a Vue template, where `{{` starts an
    // expression. The docs mean it literally (custom rules escape a brace
    // as `{{`, docs/en/specs/build.md), so braces in prose and inline code
    // are written as entities. Fenced code is already left alone.
    config(md) {
      // docs/research/ is not published, so a link into it goes to the file
      // on GitHub instead of to a page that does not exist.
      const linkOpen = md.renderer.rules.link_open
      md.renderer.rules.link_open = (tokens, idx, options, env, self) => {
        const href = tokens[idx].attrGet('href')
        if (href && !/^[a-z]+:/i.test(href) && !href.startsWith('#')) {
          // env.relativePath is the page's path after the rewrite; realPath
          // is where the file is, which is what a relative link starts from.
          // The search index renders without realPath, where either will do.
          const file = env.realPath ?? path.join(DOCS, env.relativePath)
          const target = path
            .relative(DOCS, path.resolve(path.dirname(file), href))
            .replaceAll(path.sep, '/')
          if (target.startsWith('research/')) {
            tokens[idx].attrSet('href', `${REPOSITORY}/blob/main/docs/${target}`)
          }
        }
        return linkOpen
          ? linkOpen(tokens, idx, options, env, self)
          : self.renderToken(tokens, idx, options)
      }
      for (const rule of ['text', 'code_inline'] as const) {
        const render = md.renderer.rules[rule]!
        md.renderer.rules[rule] = (...args) =>
          render(...args).replace(/[{}]/g, (c) => (c === '{' ? '&#123;' : '&#125;'))
      }
    },
  },
  themeConfig: {
    // The wordmark already spells the name, so the title text beside it is off.
    logo: { light: '/logo-wordmark.svg', dark: '/logo-wordmark-dark.svg' },
    siteTitle: false,
    // `###` headings too, folded under their `##` by the theme's outline
    // item (theme/OutlineItem.vue).
    outline: { level: [2, 3] },
    search: { provider: 'local' },
    socialLinks: [{ icon: 'github', link: REPOSITORY }],
  },
  locales: {
    root: {
      label: 'English',
      lang: 'en',
      themeConfig: {
        nav: [
          { text: 'Docs', link: '/guides/README' },
          { text: 'News', link: '/news/README' },
        ],
        sidebar: sidebar(toc.en, '/'),
      },
    },
    ja: {
      label: '日本語',
      lang: 'ja',
      description: '1 つの Cuno.toml で C/C++ のビルド・実行・テスト・整形・静的解析',
      themeConfig: {
        nav: [
          { text: 'ドキュメント', link: '/ja/guides/README' },
          { text: 'ニュース', link: '/ja/news/README' },
        ],
        sidebar: sidebar(toc.ja, '/ja/'),
      },
    },
  },
})
