<script setup lang="ts">
// A screenshot of the app that follows the site theme. Both variants are in
// the page and custom.css shows the one that matches; they load lazily, so
// the hidden one is not fetched.
//
//   <Screenshot name="topology" alt="Topology" />
//   <Screenshot name="dashboard" glass alt="Dashboard with liquid glass" />
//
// The files come from docs/screenshots in the repository (see
// scripts/copy-assets.mjs).
import { withBase } from 'vitepress'

const props = defineProps<{
  name: string
  alt: string
  glass?: boolean
  caption?: string
}>()

const src = (theme: 'light' | 'dark') =>
  withBase(`/screenshots/${theme}${props.glass ? '-glass' : ''}/${props.name}.jpg`)
</script>

<template>
  <figure class="screenshot">
    <img class="only-light" :src="src('light')" :alt="alt" width="1520" height="980" loading="lazy" />
    <img class="only-dark" :src="src('dark')" :alt="alt" width="1520" height="980" loading="lazy" />
    <figcaption v-if="caption">{{ caption }}</figcaption>
  </figure>
</template>
