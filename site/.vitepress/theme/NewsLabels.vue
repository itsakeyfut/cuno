<script setup lang="ts">
// Colors each news label by its kind and, on the list, adds buttons that
// show one kind only. The posts stay plain Markdown: a label is the code
// span after a post's date (docs/<lang>/news/README.md, held by
// tests/site_news.rs), and this reads it from the rendered page.
import { useData, useRoute } from 'vitepress'
import { nextTick, onMounted, watch } from 'vue'

const route = useRoute()
const { lang } = useData()

type Kind = 'release' | 'article'
const NAMES: Record<string, { all: string; release: string; article: string; filter: string }> = {
  en: { all: 'All', release: 'Release', article: 'Article', filter: 'Show' },
  ja: { all: 'すべて', release: 'リリース', article: '記事', filter: '表示' },
}

function kindOf(text: string, names: (typeof NAMES)['en']): Kind | undefined {
  if (text === names.release) return 'release'
  if (text === names.article) return 'article'
  return undefined
}

function decorate() {
  if (!/\/news\//.test(route.path)) return
  const names = NAMES[lang.value] ?? NAMES.en
  const labels = document.querySelectorAll<HTMLElement>(
    '.vp-doc ul > li > a + code, .vp-doc h1 + p > em + code',
  )
  for (const code of labels) {
    const kind = kindOf(code.textContent?.trim() ?? '', names)
    if (!kind) continue
    code.classList.add('news-label', `news-label-${kind}`)
    const item = code.closest('li')
    if (item) item.dataset.newsKind = kind
  }
  const list = document.querySelector<HTMLElement>('.vp-doc ul:has(> li[data-news-kind])')
  if (!list || list.previousElementSibling?.classList.contains('news-filter')) return
  const bar = document.createElement('div')
  bar.className = 'news-filter'
  bar.setAttribute('role', 'group')
  bar.setAttribute('aria-label', names.filter)
  const choices: [string, string][] = [
    ['all', names.all],
    ['release', names.release],
    ['article', names.article],
  ]
  const buttons = choices.map(([value, text]) => {
    const button = document.createElement('button')
    button.type = 'button'
    button.textContent = text
    button.dataset.value = value
    button.className = `news-filter-${value}`
    button.addEventListener('click', () => show(value))
    bar.append(button)
    return button
  })
  function show(value: string) {
    for (const button of buttons) {
      button.setAttribute('aria-pressed', String(button.dataset.value === value))
    }
    for (const item of list!.querySelectorAll<HTMLElement>('li[data-news-kind]')) {
      item.hidden = value !== 'all' && item.dataset.newsKind !== value
    }
  }
  list.before(bar)
  show('all')
}

onMounted(decorate)
watch(
  () => route.path,
  () => nextTick(decorate),
)
</script>

<template>
  <span hidden></span>
</template>
