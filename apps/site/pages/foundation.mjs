// The foundation: what it is for, who pays for it and who does the work.
import { contributors, lead, sponsors } from '../data/people.mjs'
import { github } from '../lib/layout.mjs'
import { escape, list, note, number } from '../lib/ui.mjs'
import { backdrop } from '../lib/visuals.mjs'
import { platforms } from '../platforms.mjs'

const mail = 'hello@xvpfoundation.com'
const write = (subject) => `mailto:${mail}?subject=${encodeURIComponent(subject)}`
const styles = ['/pages/foundation.css']
const planned = platforms.filter(({ sdk }) => !sdk).map(({ name }) => name)

/** A heading on the left and what it means on the right, one row for each. */
const pairs = (rows) =>
  `<ul class="rows pairs">${rows.map(([name, detail]) => `<li><h3>${name}</h3><div>${detail}</div></li>`).join('')}</ul>`

/** Rows that are links as a whole. */
const doors = (rows) =>
  `<ul class="rows">${rows.map(([name, detail, url]) => `<li><a href="${url}"><strong>${name}</strong><span>${detail}</span></a></li>`).join('')}</ul>`

const sponsorList = (all, { ties = false } = {}) =>
  `<ul class="who">${all
    .map(
      ({ name, url, image, about, tie }) =>
        `<li><a href="${url}" rel="sponsored noopener">${image ? `<img src="${image}" width="96" height="96" alt="">` : ''}<strong>${escape(name)}</strong></a><div>${about ? `<p>${[about, ties && tie].filter(Boolean).join(' ')}</p>` : ''}</div></li>`,
    )
    .join('')}</ul>`

const portrait = ({ name, url, image, role, about }) =>
  `<li><a href="${url}">${image ? `<img class="face" src="${image}" width="192" height="192" alt="">` : ''}<span><strong>${escape(name)}</strong>${role}</span></a><div><p>${about}</p></div></li>`

const about = {
  title: 'About',
  description:
    'XVP Foundation looks after the XVP video engine and players. Why it exists, what it promises, who runs it and how to take part.',
  styles,
  body: `<div class="page-top wrap">
  <h1>XVP Foundation</h1>
  <p>We look after a video engine, the players built on it and the tools that bring it into other apps.</p>
</div>

<section class="chapter wrap story" id="why" aria-labelledby="why-title">
  <h2 id="why-title">Why we do this</h2>
  <div>
    <p>A family video can outlast the phone that recorded it. Years later you see the candles go out, and nobody sings. The sound is still in the file. The new device just has nothing that can play it.</p>
    <p>We want you to hear the singing. When the phone, the company and the format are gone, someone still has to be able to see how the player works, repair it and pass it on.</p>
  </div>
</section>

<section class="band lights-down" aria-label="Mission and vision">
  ${backdrop()}
  <div class="wrap"><dl class="brand-purpose" id="purpose">
    <div id="vision"><dt>Our vision</dt><dd>A video you save today should still play years from now, on a device no one has designed yet.</dd></div>
    <div id="mission"><dt>Our mission</dt><dd>Make playback reliable for local files and live streams, and share the engine behind our players with developers.</dd></div>
  </dl></div>
</section>

<section class="chapter wrap" id="difference" aria-labelledby="promises-title">
  <div class="chapter-head"><h2 id="promises-title">What we promise</h2></div>
  ${pairs([
    [
      'The code is open',
      `<p>The engine, the players and the SDKs are on GitHub under the MIT license. Use them in a free app or in one you sell.${note('license', 'About the license', 'Parts made by others keep their own licenses. On the web, the module that contains FFmpeg is under the LGPL 2.1 or later. An app can leave it out. On Android, FFmpeg is an add-on under the same license.')}</p><a class="go" href="${github}">See the code</a>`,
    ],
    [
      'Results, good and bad',
      '<p>The benchmarks show where XVP is ahead and where it is behind. The method and the numbers of every run are there to download.</p>',
    ],
    [
      'Nobody watches you watch',
      `<p>This site sets no cookies and has no analytics. The players have no accounts and no ads, and a file that you open stays on your device.${note('privacy', 'About apps that use the SDK', 'Apps made by others with our SDK have their own rules. The SDKs can add playback details to the requests for a stream, for the company that runs it. They do so only if the app turns that on.')}</p>`,
    ],
  ])}
</section>

<div class="chapter wrap halves">
  <section id="team" aria-labelledby="team-title">
    <h2 id="team-title">Who runs it</h2>
    <p class="lead">The roadmap sets the order of the work. Problems, ideas and changes are discussed on GitHub, where anyone can read them and join in.</p>
    <ul class="who">${portrait(lead)}</ul>
  </section>
  <section id="sponsors" aria-labelledby="sponsors-title">
    <h2 id="sponsors-title">Who pays for it</h2>
    <p class="lead">Sponsors carry the cost, so that nobody has to pay for a player or see an ad in one.</p>
    ${sponsorList(sponsors)}
  </section>
</div>

<section class="chapter wrap" id="contact" aria-labelledby="contact-title">
  <div class="chapter-head"><h2 id="contact-title">Take part</h2></div>
  ${doors([
    [
      'Contribute',
      'Code, a file that fails, a test on your device, a translation',
      '/contributors/',
    ],
    ['Sponsor', 'What the money is for, and how to start', '/sponsors/'],
    [
      'Join the team',
      'Tell us what you would like to work on',
      write('Joining the XVP Foundation team'),
    ],
    ['Follow the news', 'Releases and how they were made', '/news/'],
    ['Write to us', mail, 'mailto:' + mail],
  ])}
</section>`,
}

const sponsorsPage = {
  title: 'Sponsors',
  description:
    'XVP is free to use because sponsors pay for the work. Who they are, what the money is for and how to become one.',
  styles,
  body: `<div class="page-top wrap">
  <div class="trail"><a href="/about/">Foundation</a></div>
  <h1>Sponsors</h1>
  <p>XVP shows no ads and sells no data.</p>
</div>

<section class="wrap" aria-labelledby="now-title">
  <h2 class="visually-hidden" id="now-title">Sponsors today</h2>
  ${sponsorList(sponsors, { ties: true })}
</section>

<section class="chapter wrap" aria-labelledby="pays-title">
  <div class="chapter-head"><h2 id="pays-title">What sponsors pay for</h2></div>
  ${pairs([
    [
      'Engineering',
      `<p>The work goes into fewer interruptions, smaller apps and what Android still lacks. ${list(planned)} players come after that.</p><a class="go" href="/platforms/roadmap/">See the roadmap</a>`,
    ],
    [
      'Real devices',
      '<p>Our tests for iOS, tvOS and Android ran in simulators and emulators. Phones and televisions of every age belong on the desk next to them.</p>',
    ],
    [
      'Time on quiet machines',
      '<p>A fair comparison of streaming players takes hours on a computer that does nothing else. Random tests of the engine find more the longer they run.</p>',
    ],
    [
      'Decoders of our own',
      '<p>When a system drops a format, its files go silent or dark. XVP already decodes AC-3, E-&NoBreak;AC-3 and MPEG-4 video by itself. Each new decoder saves more files.</p>',
    ],
  ])}
</section>

<section class="chapter wrap" id="start" aria-labelledby="start-title">
  <div class="chapter-head split">
    <h2 id="start-title">Become a sponsor</h2>
    <p>There are no tiers and no price list. Tell us who you are, what you use XVP for and what you want to see happen.</p>
  </div>
  <a class="address" href="${write('Sponsoring the XVP Foundation')}">${mail.replace('@', '<wbr>@')}</a>
</section>`,
}

/** People with a role have a row. All others share a paragraph of names, which holds hundreds. */
const peopleList = (all) => {
  const leads = all.filter(({ role }) => role)
  const others = all.filter(({ role }) => !role)
  return `<ul class="who">${leads.map(portrait).join('')}</ul>${
    others.length
      ? `<ul class="names${others.length > 40 ? ' many' : ''}" aria-label="${number(others.length)} more people">${others
          .map(
            ({ name, url, did }) =>
              `<li>${url ? `<a href="${url}">${escape(name)}</a>` : escape(name)}${did ? ` <span>${escape(did)}</span>` : ''}</li>`,
          )
          .join('')}</ul>`
      : ''
  }`
}

// What is linked into the SDKs. Their licenses are on the page with the notices.
const thanks = [
  ['FFmpeg', 'https://ffmpeg.org/'],
  ['dav1d', 'https://code.videolan.org/videolan/dav1d'],
  ['AndroidX', 'https://github.com/androidx/androidx'],
  ['AndroidX Media3', 'https://github.com/androidx/media'],
  ['Kotlin coroutines', 'https://github.com/Kotlin/kotlinx.coroutines'],
  ['AVM', 'https://github.com/AOMediaCodec/avm'],
  ['libopenmpt', 'https://lib.openmpt.org/'],
  ['libgme', 'https://github.com/libgme/game-music-emu'],
  ['Codec 2', 'https://github.com/drowe67/codec2'],
  ['uavs3d', 'https://github.com/uavs3/uavs3d'],
  ['TinySoundFont', 'https://github.com/schellingb/TinySoundFont'],
  ['wasm-bindgen', 'https://github.com/wasm-bindgen/wasm-bindgen'],
]

const contributorsPage = {
  title: 'Contributors',
  description:
    'The people whose work is in XVP, and four ways to join them: code, a file that does not play, a test on your device or a translation.',
  styles,
  body: () => `<div class="page-top wrap">
  <div class="trail"><a href="/about/">Foundation</a></div>
  <h1>Contributors</h1>
  <p>The names on this page come from the history of the code. The list grows with every change that is accepted.</p>
</div>

<section class="wrap" aria-labelledby="people-title">
  <h2 class="visually-hidden" id="people-title">People</h2>
  ${peopleList(contributors())}
</section>

<section class="chapter wrap" id="help" aria-labelledby="help-title">
  <div class="chapter-head split">
    <h2 id="help-title">How to help</h2>
    <p>You do not have to write code. A file that fails is worth as much as a fix.</p>
  </div>
  ${pairs([
    [
      'Send a file that does not play',
      `<p>Say what you expected and what you saw or heard, on which device. Attach the file if you may share it. A fix comes with a test, so that the file keeps playing.</p>`,
    ],
    [
      'Test on your device',
      `<p>Our test runs for iOS, tvOS and Android used simulators and emulators so far. Results from a real phone or television tell us more.</p>`,
    ],
    [
      'Write code',
      `<p>The engine is Rust. The players and SDKs are TypeScript, Swift and Kotlin. Our guide explains how to build, test and send a change.</p>`,
    ],
    [
      'Translate',
      `<p>The web player speaks English, French and Spanish. The Apple TV app also speaks Arabic, and the controls on Android add Arabic and German. The apps for iPhone, Mac and Android wait for their first translation.</p>`,
    ],
  ])}
  <div class="actions"><a class="button quiet" href="${github}/issues/new">Open an issue</a><a class="go" href="${github}/blob/main/CONTRIBUTING.md">Guide for contributors</a></div>
  <p class="aside">Found a security problem? Please <a href="${github}/security/advisories/new">report it in private</a>.</p>
</section>

<section class="chapter wrap" id="thanks" aria-labelledby="thanks-title">
  <div class="chapter-head split">
    <h2 id="thanks-title">Projects that we build on</h2>
    <p>On the web, half of the files in our format test need FFmpeg to play in full. Thank you to everyone behind these projects.</p>
  </div>
  <ul class="names">${thanks.map(([name, url]) => `<li><a href="${url}">${name}</a></li>`).join('')}</ul>
  <a class="go" href="/docs/web/codecs/">All licenses and notices</a>
</section>`,
}

export default { about, sponsors: sponsorsPage, contributors: contributorsPage }
