<script setup>
defineProps({ name: String })
const glyphs = {
  arrow: 'M4 12h16m-6-6 6 6-6 6',
  back: 'M20 12H4m6 6-6-6 6-6',
  play: 'M6 4.5 19 12 6 19.5z',
  share: 'M9 15l6-6M7.5 10.5l-3 3a4.24 4.24 0 0 0 6 6l3-3M16.5 13.5l3-3a4.24 4.24 0 0 0-6-6l-3 3',
  download: 'M12 3v12l-4-4m4 4 4-4M4 16v4h16v-4',
  expand: 'M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5',
  close: 'M5 5l14 14M19 5 5 19',
  done: 'm4 12 5 5L20 6',
  left: 'm15 5-7 7 7 7',
  right: 'm9 5 7 7-7 7',
  compass: 'M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0ZM16.6 7.4l-2.7 6.5-6.5 2.7 2.7-6.5z',
  map: 'M3 5l6-2 6 3 6-2v15l-6 2-6-3-6 2zM9 3v15M15 6v15',
  photo: 'M3 4h18v16H3zM3 16l5-5 4 4 4-4 5 5M14 8a1 1 0 1 1-2 0 1 1 0 0 1 2 0',
}
</script>

<template>
  <svg width="20" height="20" viewBox="0 0 24 24" aria-hidden="true" stroke="currentColor"
    stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none">
    <path :d="glyphs[name]" :fill="name === 'play' ? 'currentColor' : 'none'"/>
  </svg>
</template>
