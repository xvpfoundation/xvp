// Get XVP: the app for the visitor's device, every other player and the SDKs. The files are on
// GitHub, and data/releases.mjs says where.
import { latest, releases } from '../data/releases.mjs'
import { code } from '../lib/code.mjs'
import { github } from '../lib/layout.mjs'
import { getButton, link, more } from '../lib/ui.mjs'

const web = latest.players.web

// In the order of the home page. A platform without a player of its own offers
// the web player and says what comes next.
const screens = [
  ['macos', 'macOS', 'Mac with '],
  ['ios', 'iOS', 'iPhone or iPad with '],
  ['tvos', 'tvOS', 'Apple TV with '],
  ['android', 'Android', ''],
  ['web', 'Web', ''],
  ['windows', 'Windows'],
  ['linux', 'Linux'],
].map(([id, name, device]) => {
  const player = latest.players[id]
  return {
    id,
    name,
    label: player?.label ?? web.label,
    url: player?.url ?? web.url,
    detail: player ? device + player.detail : 'Planned. Works on the web today.',
    planned: !player,
  }
})

const yours = ({ id, name, detail, planned, ...player }) => {
  const about = planned
    ? `A ${name} app is planned. Until then, XVP runs in your browser.`
    : `${detail}.`
  // Without scripts the page offers the player that runs anywhere.
  return `<div data-device="${id}"${id === 'web' ? '' : ' hidden'}>
      <div class="actions">${getButton(player)}<a class="button quiet" href="#sdks">Get the SDK</a></div>
      <p>${about}</p>
    </div>`
}

const row = ({ id, name, label, url, detail }) => `<li id="${id}">
      <h3><a href="/platforms/${id}/">${name}</a></h3>
      <p id="${id}-availability">${detail}</p>
      <a class="go" ${link({ url })}>${label}</a>
    </li>`

const downloads = {
  title: 'Get XVP',
  description:
    'Get the XVP apps and SDKs for macOS, iOS, tvOS, Android and the web from GitHub, or open the web player. Free and open source.',
  styles: ['/pages/downloads.css'],
  scripts: ['/downloads.js'],
  className: 'downloads',
  body: `<section class="page-top get-top wrap">
  <h1>Get XVP</h1>
  <div class="yours">
    <p class="lead">Free, for every screen you have. No account.</p>
    ${screens.map(yours).join('\n    ')}
  </div>
</section>

<section class="wrap" aria-labelledby="players-title" id="players">
  <h2 id="players-title" class="visually-hidden">All players</h2>
  <ul class="players">
    ${screens.map(row).join('\n    ')}
  </ul>
</section>

<section class="chapter wrap" aria-labelledby="sdks-title" id="sdks">
  <div class="chapter-head split">
    <h2 id="sdks-title">SDKs</h2>
    <p>Our own players are built on them. Every version, with its notes and its source, is on the <a href="${releases}">releases page on GitHub</a>.</p>
  </div>
  <ul class="sdks">
    ${Object.entries(latest.sdks)
      .map(
        ([id, { name, language, file, install, shell }]) => `<li>
      <div>
        <h3>${name}</h3>
        <p>${language}, in <a href="${releases}">${file}</a></p>
        <a class="go" href="/docs/${id}/">Read the ${name.replace(' SDK', '')} guide</a>
      </div>
      ${code(shell, install)}
    </li>`,
      )
      .join('\n    ')}
  </ul>
</section>

<section class="chapter wrap" aria-label="Questions" id="more">
  <div class="details">
    ${more(
      'Build it yourself',
      `<p>The whole project is <a href="${github}">on GitHub</a>. The guides say what to install and which command to run for the <a href="/docs/web/#build">web</a>, <a href="/docs/apple/#build">Apple platforms</a> and <a href="/docs/android/#build">Android</a>.</p>`,
    )}
    ${more(
      'When a file plays without sound',
      `<p>That player probably lacks the decoder for the sound. <a href="/articles/how-video-works/#compare">Play four versions of one clip</a> and find out what your device can do.</p>`,
    )}
  </div>
</section>`,
}

export default { downloads }
