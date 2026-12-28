// Goals first, then what each platform still lacks. The gaps come from features.json,
// so a feature leaves this page when the feature list says that it works.
import { checked, coverage, featureCount, roadmapCount } from '../features.mjs'
import { formatTest } from '../formats.mjs'
import { goals, withoutFFmpeg } from '../data/roadmap.mjs'
import { note } from '../lib/ui.mjs'
import { areas, ids, platformChoices } from './features.mjs'

const count = (id) => coverage[ids.indexOf(id)]
const total = formatTest.files.length
// The SDK for Android comes without FFmpeg, so the format test shows how far it gets.
const android = formatTest.results
  .find(({ id }) => id === 'android')
  ?.players.find(({ name }) => name === 'XVP')
const bare = [...withoutFFmpeg]
if (android) {
  const silent = android.outcomes.filter((one) => one === 'Picture only').length
  const none = total - android.played - silent
  bare.push({ name: 'Android', whole: android.played, silent, none })
}
if (bare.some(({ whole, silent, none }) => whole + silent + none !== total))
  throw new Error('The test without FFmpeg covers another set of files')

const bar = (id) => {
  const { name, full, some } = count(id)
  return `<div class="level"><span>${name}</span><span class="share" aria-hidden="true"><i style="--share:${full / featureCount}"></i><i class="some" style="--share:${some / featureCount}"></i></span><b>${full + some}<span class="visually-hidden"> of ${featureCount} features</span></b></div>`
}

const today = {
  reliability: `<p>Our storm test breaks the network at random while XVP plays, and reads every picture from the screen. It runs in three browser engines, on Android and on the Mac, and not yet on iOS and tvOS. <a href="/benchmarks/#lab">See the last run in browsers</a>.</p>`,
  light: `${bare
    .map(
      ({ name, whole, silent, none }) =>
        `<div class="marks ours"><span>${name}</span><span class="dots" aria-hidden="true">${[
          ...Array(whole).fill('on'),
          ...Array(silent).fill('on half'),
          ...Array(none).fill(''),
        ]
          .map((state) => `<i${state ? ` class="${state}"` : ''}></i>`)
          .join('')}</span><b>${whole}</b></div>`,
    )
    .join('')}
    <p>Each mark is one of our test files, played without FFmpeg. Half a mark played without sound.${android ? '' : ' On Android, the SDK comes without FFmpeg, and we have not counted there yet.'}${note('light', 'How we tested without FFmpeg', `On the web in Chrome on a Mac, with the FFmpeg files left out of the page. On the Mac with the FFmpeg reader turned off for the player. That Mac decodes AV1 in hardware.${android ? ' On Android in an emulator, without the FFmpeg add-on.' : ''}`)}</p>`,
  android: `${bar('ios')}${bar('android')}
    <p class="share-key"><span><i></i>Without limits</span> <span><i class="some"></i>With limits</span></p>
    <p>Features that work, of ${featureCount}.</p>`,
  ports: `<p>XVP’s core already makes the same decisions on Windows and Linux as on a Mac, in 1,500 random test sessions. Display and sound are still to come.</p>
    <p class="actions"><a class="go" href="/platforms/windows/">Windows</a><a class="go" href="/platforms/linux/">Linux</a></p>`,
}

const goal = ({ id, title, why, done }) => `<li class="goal" id="${id}">
  <div><h3${id === 'ports' ? ' id="ports-title"' : ''}>${title}</h3><p>${why}</p></div>
  <dl><div><dt>Today</dt><dd>${today[id]}</dd></div><div><dt>Done when</dt><dd><p>${done}</p></dd></div></dl>
</li>`

const gaps = areas
  .map((area) => ({
    ...area,
    items: area.items
      .map(({ feature, also, cells }) => ({
        feature,
        also,
        missing: cells.filter(({ state }) => state === 'planned'),
      }))
      .filter(({ missing }) => missing.length),
  }))
  .filter(({ items }) => items.length)

const lacking = (items, id) =>
  items.filter(({ missing }) => missing.some(({ platform }) => platform === id)).length
const area = ({ id, title, items }) => `<details class="area" id="${id}">
  <summary><strong class="name" id="${id}-title">${title}</strong>${ids
    .map((one, at) => {
      const size = lacking(items, one)
      return `<span class="size${size ? '' : ' zero'}" data-size="${one}"><span class="visually-hidden">${coverage[at].name}: </span><span>${size}</span></span>`
    })
    .join('')}</summary>
  <ul>${items
    .map(
      ({ feature, also, missing }) =>
        `<li data-row${also ? ` data-also="${also}"` : ''}><span class="name">${feature}</span>${missing
          .map(
            ({ platform, name }) =>
              `<span data-on="${platform}" data-state="planned"><span class="state planned"><span class="visually-hidden">Planned for </span><span class="where">${name}</span></span></span>`,
          )
          .join('')}</li>`,
    )
    .join('')}</ul>
</details>`

const page = {
  title: 'Roadmap',
  description: `Where XVP goes next: four goals in order, and the ${roadmapCount} features that at least one platform still lacks.`,
  styles: ['/pages/features.css', '/pages/roadmap.css'],
  scripts: ['/matrix.js'],
  className: 'features roadmap',
  body: `<div class="page-top wrap">
  <p class="trail"><a href="/platforms/">Platforms</a></p>
  <h1>Roadmap</h1>
  <p>Every platform should be as good as the best one. This is the order we work in. We give no dates, because a goal is done when the tests say so.</p>
</div>

<section class="wrap" aria-labelledby="first-title">
  <h2 class="visually-hidden" id="first-title">Four goals, in order</h2>
  <ol class="goals">${goals.map(goal).join('\n')}</ol>
</section>

<section class="chapter wrap" aria-labelledby="gaps-title">
  <div class="chapter-head split">
    <h2 id="gaps-title">Missing features</h2>
    <p>What at least one platform lacks today. Open an area to see its features<span class="scripted">, or choose a platform</span>.${note('gaps', 'About these numbers', `From the feature list, checked against the code on ${checked}.`)}</p>
  </div>
  <div class="gaps" data-gaps>
    <form class="tools" role="search" aria-label="Planned features">
      <p class="found"><span role="status">${roadmapCount} features planned</span> <button type="reset" class="clear" hidden>Clear</button></p>
      <div class="bar">
        <input class="field" type="search" name="q" aria-label="Search planned features" placeholder="Search planned features" autocomplete="off" spellcheck="false" enterkeyhint="search">
        ${platformChoices()}
      </div>
    </form>
    <div class="columns" aria-hidden="true"><span></span>${coverage.map(({ name }, at) => `<span data-size="${ids[at]}">${name}</span>`).join('')}</div>
    <div class="areas">
      ${gaps.map(area).join('\n')}
      <p class="sum"><span>All areas</span>${coverage.map(({ name, planned }, at) => `<span class="size" data-size="${ids[at]}"><span class="visually-hidden">${name}: </span><span>${planned}</span></span>`).join('')}</p>
    </div>
    <p class="nothing lead" hidden>Nothing planned matches. <button type="button" class="clear">Clear the filters</button></p>
  </div>
</section>

<section class="chapter wrap" aria-labelledby="more-title">
  <div class="chapter-head split">
    <h2 id="more-title">Tell us what is missing</h2>
    <p>XVP is open source. You can ask for a feature, or build it with us.</p>
  </div>
  <ul class="rows">
    <li><a href="https://github.com/xvpfoundation/xvp/issues"><strong>Ask on GitHub</strong><span>Every request is public</span></a></li>
    <li><a href="/platforms/features/"><strong>Features</strong><span>What works today, and its exact limits</span></a></li>
    <li><a href="/formats/"><strong>Formats</strong><span>Every container and codec, and what decodes it</span></a></li>
  </ul>
</section>`,
}

export default { 'platforms/roadmap': page }
