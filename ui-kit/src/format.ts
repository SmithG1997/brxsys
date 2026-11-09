const UNITS = ['B', 'KB', 'MB', 'GB', 'TB']

/** A byte count for people: `1.8 MB`, `512 KB`, `12 B`. Uses 1024 steps. */
export function formatBytes(bytes: number): string {
  let value = bytes
  let unit = 0
  while (value >= 1024 && unit < UNITS.length - 1) {
    value /= 1024
    unit++
  }
  const digits = unit === 0 || value >= 10 ? 0 : 1
  return `${value.toFixed(digits)} ${UNITS[unit]}`
}
