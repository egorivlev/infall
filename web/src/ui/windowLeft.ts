/**
 * Whether `field`, in its blur, loses the keyboard with the whole window (another app, another window, the address bar)
 * and not to something else on the page: it stays the page's active element then, and has the keyboard again when the
 * window does. An editor that was only emptied does not end by it (DESIGN.md, "Leaving the page").
 */
export const windowLeft = (field: Element): boolean => field.ownerDocument.activeElement === field
