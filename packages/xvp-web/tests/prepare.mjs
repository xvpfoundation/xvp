import { corpus } from '../../../lab/shared/generate.mjs'

// The shared clips take longer to make than a test may take. Later runs find them on the disk.
export default () => void corpus()
