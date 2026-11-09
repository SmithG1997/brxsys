/**
 * Colour only carries status: blue = working, peach = your turn, green = healthy, rose = needs a look.
 * Accent is for selection and identity, neutral for everything else.
 */
export type Tone = 'neutral' | 'accent' | 'blue' | 'peach' | 'green' | 'rose'

export const toneClass = (tone: Tone) => `bx-tone-${tone}`
