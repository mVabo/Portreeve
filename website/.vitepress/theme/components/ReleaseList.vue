<script setup lang="ts">
// The list on /releases/, newest first. Built from the files in releases/ by
// releases/releases.data.ts.
import { withBase } from 'vitepress'
import { data as releases } from '../../../releases/releases.data'
import { formatDate, releaseUrl } from '../releases'
</script>

<template>
  <ul class="release-list">
    <li v-for="release in releases" :key="release.version">
      <div class="release-heading">
        <a class="release-version" :href="withBase(release.url)">{{ release.version }}</a>
        <time :datetime="release.date">{{ formatDate(release.date) }}</time>
      </div>
      <p v-if="release.summary">{{ release.summary }}</p>
      <p class="release-links">
        <a :href="withBase(release.url)">Release notes</a>
        <a :href="releaseUrl(release.version)" target="_blank" rel="noreferrer">Downloads on GitHub</a>
      </p>
    </li>
  </ul>
</template>
