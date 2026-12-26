// The API reference of each SDK, a page for each type. See lib/reference.mjs.
import { reference } from '../lib/reference.mjs'

export default { ...reference('web'), ...reference('apple'), ...reference('android') }
