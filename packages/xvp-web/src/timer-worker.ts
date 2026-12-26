// A page that nobody sees gets a timer once a second at best. A worker keeps its own pace.
let timer: ReturnType<typeof setInterval> | undefined

/** Takes the milliseconds between two messages, or 0 for none. */
addEventListener('message', ({ data }: MessageEvent<number>) => {
  clearInterval(timer)
  timer = data ? setInterval(() => postMessage(0), data) : undefined
})
