export const releaseUrl = (tag: string) =>
  `https://github.com/mVabo/Portreeve/releases/tag/${tag}`

// "12 December 2026". The time zone is fixed so that the server-rendered page
// and the browser agree on the day.
export const formatDate = (date: string) =>
  new Date(date).toLocaleDateString('en-GB', {
    day: 'numeric',
    month: 'long',
    year: 'numeric',
    timeZone: 'UTC',
  })
