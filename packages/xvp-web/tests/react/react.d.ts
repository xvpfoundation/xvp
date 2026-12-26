// The repository does not depend on React. These are the parts of its types that count here.
export interface Attributes {
  key?: string | null
}
export interface ClassAttributes<T> extends Attributes {
  ref?: { current: T | null }
}
export interface HTMLAttributes<T> {
  children?: unknown
  className?: string
  onClick?: (event: { currentTarget: T }) => void
}
export namespace JSX {
  interface IntrinsicElements {
    track: { kind?: string; src?: string }
  }
}
