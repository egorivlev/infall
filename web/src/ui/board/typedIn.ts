// Whether a Member typed anything into a field: it is compared with what the field held when it was opened, never
// with what the Board holds by now. Otherwise a field opened and left alone would put an old value back over what
// another Member wrote meanwhile (ui/DESIGN.md, "Board", Interactions).

/** A text as a text area holds it: every line end is \n there, whatever it was. */
export const inTextArea = (text: string): string => text.replace(/\r\n?/g, '\n')

/** A text as a one-line field holds it: without line ends. */
export const inOneLine = (text: string): string => text.replace(/[\r\n]/g, '')

/** True when the words differ from those the field was opened with; spaces around them are not words. */
export const typedIn = (now: string, opened: string): boolean => inTextArea(now).trim() !== inTextArea(opened).trim()
