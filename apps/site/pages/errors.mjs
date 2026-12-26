// The two pages nobody wants to see. The second one has to work alone: when the
// server fails, no picture, font or script can be fetched. The build puts its styles inside.
import { past } from '../lib/visuals.mjs'

const styles = ['/pages/errors.css']

export default {
  404: {
    title: 'Page not found',
    description: 'This page may have moved, or the address has a typo.',
    className: 'error',
    styles,
    body: `<div class="page-top wrap">
  <h1>Page not found</h1>
  <p>We went one second past the end. The page may have moved, or the address has a typo.</p>
  <div class="error-actions"><a class="button quiet" href="/">Go to the home page</a><a class="go" href="/docs/">Read the docs</a></div>
</div>
<div class="wrap">${past}</div>`,
  },
  500: {
    title: 'Server error',
    description: 'Something went wrong on our side. Please try again in a moment.',
    className: 'error',
    styles,
    body: `<div class="page-top wrap">
  <h1>Server error</h1>
  <p>Something went wrong on our side. Your address is fine. Please try again in a moment.</p>
  <div class="error-actions"><a class="button quiet" href="">Try again</a><a class="go" href="/">Go to the home page</a></div>
</div>`,
  },
}
