// A Card's title as plain text; `TitleText` is the same title as visible text, with its formulas drawn.

/** What an empty title is called. */
export const UNTITLED = 'Untitled'

/** True for a title with nothing in it but spaces: the Card shows as "Untitled", in the quiet colour. */
export const isUntitled = (title: string): boolean => title.trim() === ''

/**
 * A Card's title as plain text: trimmed, "Untitled" when it is empty or only spaces. For tooltips, aria-labels,
 * file names and sentences, where a formula cannot be drawn.
 */
export const cardTitleText = (title: string): string => title.trim() || UNTITLED
