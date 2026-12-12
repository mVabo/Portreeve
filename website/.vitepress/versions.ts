// Orders version names such as "v0.2.0" and "v0.10.1" by their numbers, so
// that v0.10.0 comes after v0.9.0.
export function compareVersions(a: string, b: string): number {
  const parts = (version: string) => version.replace(/^v/, '').split('.').map(Number)
  const [x, y] = [parts(a), parts(b)]
  for (let i = 0; i < Math.max(x.length, y.length); i++) {
    const difference = (x[i] || 0) - (y[i] || 0)
    if (difference !== 0) return difference
  }
  return 0
}
