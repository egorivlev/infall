import { useRef } from 'react'
import type { FocusEvent, KeyboardEvent } from 'react'

/**
 * For a field that can say what is wrong with it: `check` is called when Tab leaves it with something in it. Not when
 * a press elsewhere takes the focus: an error coming or going then would move what is being pressed, and the press
 * would miss it. The same rule as shell/Field.tsx; finishing the form checks everything.
 */
export function useTabOut(check: (value: string) => void) {
  const tab = useRef(false)
  return {
    onKeyDown: (e: KeyboardEvent<HTMLInputElement>) => {
      tab.current = e.key === 'Tab'
    },
    onBlur: (e: FocusEvent<HTMLInputElement>) => {
      const value = e.currentTarget.value.trim()
      if (tab.current && value !== '') check(value)
      tab.current = false
    },
  }
}
