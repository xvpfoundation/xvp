# XVP with a framework

`<xvp-player>` is an element like `<video>`. A framework that can draw HTML can draw it, and needs no wrapper. Import `xvp-web/player` once, in the code that a browser loads. A server can run the same import and does nothing with it. It sends the tag, and the browser turns that into a player. Until then the tag has no height, so [keep room for it](xvp-player.md#keep-room-for-it).

What the element takes and tells is in [its guide](xvp-player.md). Addresses, numbers and switches also work as attributes. Objects such as `options`, and functions such as `prepare`, are properties. A property that becomes `null` or `undefined` is as if it was never there.

## React

React 19 sets the properties of an element and listens to its events. The event has the name behind `on`, letter for letter, so it is `onstatechange` and not `onStateChange`.

```tsx
'use client'
import 'xvp-web/player'
import type {} from 'xvp-web/react'

export function Film({ src, title }: { src: string; title: string }) {
  return (
    <xvp-player
      src={src}
      heading={title}
      options={{ adaptive: { audioLanguage: 'en' } }}
      onended={() => console.log('The end')}
      onerror={({ detail }) => console.error(detail.message)}
    >
      <track kind="subtitles" src="/film.en.vtt" srcLang="en" label="English" />
    </xvp-player>
  )
}
```

The second import tells TypeScript about the tag, its properties and the details of its events. It leaves no code behind. With a `ref` you get the element, for `play()`, `open()` and the rest.

Next.js draws the tag on the server. Events need a component of the browser, which is what `'use client'` says.

### The engine alone

`createPlayer` draws into an element of yours. It starts in an effect and ends with it. React runs effects twice while you develop, and this survives that:

```tsx
import { useEffect, useRef } from 'react'
import { createPlayer } from 'xvp-web'

export function Stage({ src }: { src: string }) {
  const place = useRef<HTMLDivElement>(null)
  useEffect(() => {
    let gone = false
    const created = createPlayer(place.current!)
    created.then((player) => (gone ? undefined : player.open(src))).catch(console.error)
    return () => {
      gone = true
      created.then((player) => player.destroy()).catch(() => {})
    }
  }, [src])
  return <div ref={place} />
}
```

Keep the playhead out of the state of a component. `timeupdate` comes four times a second, and each time React would draw everything again. Write it into the text or the slider yourself.

## Vue

Say in the configuration of Vite that the tag is not a component:

```js
vue({ template: { compilerOptions: { isCustomElement: (tag) => tag === 'xvp-player' } } })
```

```vue
<script setup>
import 'xvp-web/player'
defineProps(['src', 'options'])
</script>

<template>
  <xvp-player
    :src="src"
    :options="options"
    @statechange="({ detail }) => console.log(detail.state)"
  />
</template>
```

## Svelte

```svelte
<script>
  import 'xvp-web/player'
  let { src, options } = $props()
</script>

<xvp-player {src} {options} onstatechange={({ detail }) => console.log(detail.state)}></xvp-player>
```

## Angular

Add `CUSTOM_ELEMENTS_SCHEMA` to the `schemas` of the component. Then bind properties and events as usual:

```html
<xvp-player
  [src]="src"
  [options]="options"
  (statechange)="changed($event.detail.state)"
></xvp-player>
```

## Bundlers

A bundler has to copy the WebAssembly files and the workers. Vite does so by itself. The [SDK guide](hosting.md#hosting) says what a server has to send with them.
