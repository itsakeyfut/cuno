<script setup lang="ts">
// Stands in for VitePress's VPDocOutlineItem.vue (see the alias in
// config.mts), so that each `##` entry's `###` entries can be folded. It
// takes the same props and renders the same links, which VitePress's
// useActiveAnchor marks with the `active` class and points its marker at.
//
// Entries start folded and the entry holding the active link unfolds, so a
// long spec's outline stays short and the marker never points at a hidden
// link. A reader's own fold is kept until the active link moves to another
// entry. See #1102.
import type { DefaultTheme } from 'vitepress/theme'
import { useData } from 'vitepress'
import { nextTick, onMounted, onUnmounted, ref, watch } from 'vue'

type Header = DefaultTheme.OutlineItem & { link: string; children?: Header[] }

const props = defineProps<{
  headers: Header[]
  root?: boolean
}>()

const { lang } = useData()
const list = ref<HTMLElement>()
const open = ref<Set<string>>(new Set())
// The root entry that held the active link when the reader last saw it.
let activeEntry: string | null = null
let observer: MutationObserver | undefined

function onClick({ target: el }: Event) {
  const id = (el as HTMLAnchorElement).href!.split('#')[1]
  const heading = document.getElementById(decodeURIComponent(id))
  heading?.focus({ preventScroll: true })
}

function label(title: string, isOpen: boolean): string {
  if (lang.value === 'ja') return `${title} の小見出しを${isOpen ? '隠す' : '表示'}`
  return `${isOpen ? 'Hide' : 'Show'} subsections of ${title}`
}

function toggle(link: string) {
  const next = new Set(open.value)
  if (next.has(link)) next.delete(link)
  else next.add(link)
  open.value = next
  nextTick(placeMarker)
}

// VitePress places the marker when it marks a link active. A link inside a
// folded entry has no position then, so the marker goes on the entry's own
// link instead, and is placed again once the entry unfolds.
function placeMarker() {
  const container = list.value?.closest('.VPDocAsideOutline')
  const marker = container?.querySelector<HTMLElement>('.outline-marker')
  const active = list.value?.querySelector<HTMLElement>('a.outline-link.active')
  if (!marker || !active) return
  const target = active.offsetParent ? active : active.closest('li.entry')?.querySelector('a')
  if (target instanceof HTMLElement) marker.style.top = target.offsetTop + 39 + 'px'
}

function follow() {
  const active = list.value?.querySelector('a.outline-link.active')
  const entry = active?.closest<HTMLElement>('li.entry')?.dataset.link ?? null
  if (entry === activeEntry) return
  activeEntry = entry
  if (entry && !open.value.has(entry)) {
    open.value = new Set(open.value).add(entry)
  }
  nextTick(placeMarker)
}

onMounted(() => {
  if (!props.root || !list.value) return
  observer = new MutationObserver(follow)
  observer.observe(list.value, { subtree: true, attributes: true, attributeFilter: ['class'] })
  follow()
})

onUnmounted(() => observer?.disconnect())

// Another page: start folded again.
watch(
  () => props.headers,
  () => {
    open.value = new Set()
    activeEntry = null
    nextTick(follow)
  },
)
</script>

<template>
  <ul ref="list" class="VPDocOutlineItem" :class="root ? 'root' : 'nested'">
    <li
      v-for="{ children, link, title } in headers"
      :key="link"
      :class="{ entry: root, folding: root && children?.length }"
      :data-link="root ? link : undefined"
    >
      <div class="row">
        <a class="outline-link" :href="link" @click="onClick" :title="title">{{ title }}</a>
        <button
          v-if="root && children?.length"
          type="button"
          class="fold"
          :aria-expanded="open.has(link)"
          :aria-label="label(title, open.has(link))"
          @click="toggle(link)"
        >
          <span class="chevron" aria-hidden="true"></span>
        </button>
      </div>
      <template v-if="children?.length">
        <OutlineItem
          :headers="children"
          :hidden="root && !open.has(link) ? true : undefined"
        />
      </template>
    </li>
  </ul>
</template>

<style scoped>
.root {
  position: relative;
  z-index: 1;
}

.nested {
  padding-right: 16px;
  padding-left: 16px;
}

.nested[hidden] {
  display: none;
}

.row {
  display: flex;
  align-items: center;
}

.outline-link {
  display: block;
  flex: 1;
  min-width: 0;
  line-height: 32px;
  font-size: 14px;
  font-weight: 400;
  color: var(--vp-c-text-2);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  transition: color 0.5s;
}

.outline-link:hover,
.outline-link.active {
  color: var(--vp-c-text-1);
  transition: color 0.25s;
}

.fold {
  display: flex;
  flex-shrink: 0;
  align-items: center;
  justify-content: center;
  width: 24px;
  height: 24px;
  margin-left: 4px;
  border-radius: 4px;
  color: var(--vp-c-text-3);
  transition: color 0.25s, background-color 0.25s;
}

.fold:hover {
  color: var(--vp-c-text-1);
  background-color: var(--vp-c-default-soft);
}

.chevron {
  width: 6px;
  height: 6px;
  border-right: 1.5px solid currentColor;
  border-bottom: 1.5px solid currentColor;
  transform: rotate(-45deg);
  transition: transform 0.25s;
}

.fold[aria-expanded='true'] .chevron {
  transform: rotate(45deg);
}
</style>
