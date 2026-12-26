// The local Worker the tests talk to. Set SITE_ORIGIN to test a preview on another port.
export const local = (process.env.SITE_ORIGIN ?? 'http://127.0.0.1:8787').replace(/\/$/, '')
