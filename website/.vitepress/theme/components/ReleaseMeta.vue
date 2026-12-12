<script setup lang="ts">
// The line under the heading of a release page: its date and the link to the
// GitHub release. The tag is the file name, for example releases/v0.2.0.md.
import { computed } from 'vue'
import { useData } from 'vitepress'
import { formatDate, releaseUrl } from '../releases'

const { frontmatter, page } = useData()
const tag = computed(() => page.value.relativePath.split('/').pop()!.replace(/\.md$/, ''))
</script>

<template>
  <p class="release-meta">
    <time v-if="frontmatter.date" :datetime="String(frontmatter.date).slice(0, 10)">
      {{ formatDate(frontmatter.date) }}
    </time>
    <a :href="releaseUrl(tag)" target="_blank" rel="noreferrer">Downloads on GitHub</a>
  </p>
</template>
