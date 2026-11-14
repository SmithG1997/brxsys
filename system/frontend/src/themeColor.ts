import { useEffect } from 'react'
import { useTheme } from '@brxsys/ui-kit'

/**
 * Keeps the browser's bar colour (`<meta name="theme-color">`, also the status bar of the
 * installed app on Android) on the page background of the active theme. index.html has one per
 * system colour scheme; a theme picked in the app can differ from it, so both get its colour.
 */
export function useThemeColor() {
  const [theme] = useTheme()
  useEffect(() => {
    const color = getComputedStyle(document.documentElement).getPropertyValue('--bx-bg').trim()
    if (!color) return
    document
      .querySelectorAll<HTMLMetaElement>('meta[name="theme-color"]')
      .forEach((meta) => (meta.content = color))
  }, [theme])
}
