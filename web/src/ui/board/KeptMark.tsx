/** On a Card or Frame that Space keeps selected: a shape of its own beside the ring of the focus. Its name says it in words. */
export function KeptMark() {
  return (
    <span className="qb-kept" aria-hidden="true">
      <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="2.4" strokeLinecap="round" strokeLinejoin="round">
        <path d="M4 8.5 L7 11.5 L12 5" />
      </svg>
    </span>
  )
}
