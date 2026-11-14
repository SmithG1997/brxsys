// The keys phone keyboards lack, for the terminal (as the bytes a terminal sends) and the screen
// (as X keysyms and key codes, which VNC sends).

export type ExtraKey = 'Escape' | 'Tab' | 'ArrowLeft' | 'ArrowUp' | 'ArrowDown' | 'ArrowRight' | '|' | '/' | '-'

/** The row's keys, in order; Ctrl sits between Tab and the arrows. */
export const EXTRA_KEYS: { key: ExtraKey; label: string; name: string }[] = [
  { key: 'Escape', label: 'Esc', name: 'Escape' },
  { key: 'Tab', label: 'Tab', name: 'Tab' },
  { key: 'ArrowLeft', label: '←', name: 'Left' },
  { key: 'ArrowUp', label: '↑', name: 'Up' },
  { key: 'ArrowDown', label: '↓', name: 'Down' },
  { key: 'ArrowRight', label: '→', name: 'Right' },
  { key: '|', label: '|', name: 'Pipe' },
  { key: '/', label: '/', name: 'Slash' },
  { key: '-', label: '-', name: 'Dash' },
]

const ARROW_LETTERS: Partial<Record<ExtraKey, string>> = {
  ArrowUp: 'A',
  ArrowDown: 'B',
  ArrowRight: 'C',
  ArrowLeft: 'D',
}

/** What a terminal sends for Ctrl and a character, as xterm does; null when there's no control
 * character for it. */
export function ctrlChar(char: string): string | null {
  if (char.length !== 1) return null
  let code = char.charCodeAt(0)
  // a–z as A–Z. Only ASCII: toUpperCase maps other letters into this range too ('ß' → 'SS',
  // 'ı' → 'I', 'ſ' → 'S'), which would send ^S (XOFF, freezing output) or a Tab.
  if (code >= 97 && code <= 122) code -= 32
  // @, A–Z, [, \, ], ^, _
  if (code >= 64 && code <= 95) return String.fromCharCode(code - 64)
  switch (char) {
    case ' ':
    case '2':
      return '\x00'
    case '3':
      return '\x1b'
    case '4':
    case '|':
      return '\x1c'
    case '5':
      return '\x1d'
    case '6':
      return '\x1e'
    case '7':
    case '/':
    case '-':
      return '\x1f'
    case '8':
    case '?':
      return '\x7f'
    default:
      return null
  }
}

/** What the terminal sends for an extra key, with Ctrl held or not. Arrows follow the
 * application's cursor key mode (`top`, `less` and editors switch it on). */
export function terminalKey(key: ExtraKey, ctrl: boolean, applicationCursor: boolean): string {
  const arrow = ARROW_LETTERS[key]
  if (arrow) {
    if (ctrl) return `\x1b[1;5${arrow}`
    return applicationCursor ? `\x1bO${arrow}` : `\x1b[${arrow}`
  }
  switch (key) {
    case 'Escape':
      return '\x1b'
    case 'Tab':
      return '\t'
    default:
      return (ctrl && ctrlChar(key)) || key
  }
}

/** An X keysym and the key's code (KeyboardEvent.code), which noVNC sends as a scancode when the
 * server (QEMU) takes them. Characters go without a code, as their keysym alone. */
export type KeySym = { keysym: number; code: string | null }

export const CONTROL: KeySym = { keysym: 0xffe3, code: 'ControlLeft' }
export const BACKSPACE: KeySym = { keysym: 0xff08, code: 'Backspace' }
export const ENTER: KeySym = { keysym: 0xff0d, code: 'Enter' }

const SCREEN_KEYS: Partial<Record<ExtraKey, KeySym>> = {
  Escape: { keysym: 0xff1b, code: 'Escape' },
  Tab: { keysym: 0xff09, code: 'Tab' },
  ArrowLeft: { keysym: 0xff51, code: 'ArrowLeft' },
  ArrowUp: { keysym: 0xff52, code: 'ArrowUp' },
  ArrowRight: { keysym: 0xff53, code: 'ArrowRight' },
  ArrowDown: { keysym: 0xff54, code: 'ArrowDown' },
}

/** The keysym of a character: Latin-1 ones are their code point, the rest Unicode keysyms. */
export function charKeysym(char: string): KeySym | null {
  const point = char.codePointAt(0)
  if (point === undefined) return null
  if (point === 10 || point === 13) return ENTER
  if (point === 9) return SCREEN_KEYS.Tab!
  if (point < 0x20 || (point >= 0x7f && point < 0xa0)) return null
  return { keysym: point < 0x100 ? point : 0x01000000 | point, code: null }
}

/** The keysym for an extra key on the screen. */
export function screenKey(key: ExtraKey): KeySym {
  return SCREEN_KEYS[key] ?? charKeysym(key)!
}
