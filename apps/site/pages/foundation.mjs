// The foundation: what it is for, who pays for it and who does the work.
import { faces } from '../contributors.mjs'
import { lead, sponsors } from '../data/people.mjs'
import { github } from '../lib/layout.mjs'
import { escape, note } from '../lib/ui.mjs'
import { backdrop } from '../lib/visuals.mjs'

const mail = 'hello@xvpfoundation.com'
const write = (subject) => `mailto:${mail}?subject=${encodeURIComponent(subject)}`
const styles = ['/pages/foundation.css']

/** A heading on the left and what it means on the right, one row for each. */
const pairs = (rows) =>
  `<ul class="rows pairs">${rows.map(([name, detail]) => `<li><h3>${name}</h3><div>${detail}</div></li>`).join('')}</ul>`

const logos = sponsors
  .map(
    ({ name, url, image }) =>
      `<li><a href="${url}" rel="sponsored noopener"><img draggable="false" src="${image}" width="96" height="96" alt="">${escape(name)}</a></li>`,
  )
  .join('')

const portrait = ({ name, url, image, role, about }) =>
  `<li><a href="${url}">${image ? `<img draggable="false" src="${image}" width="192" height="192" alt="">` : ''}<span><strong>${escape(name)}</strong>${role}</span></a><div><p>${about}</p></div></li>`

const about = {
  title: 'About',
  description:
    'XVP Foundation looks after the XVP video engine and players. Why it exists, what it promises, who runs it, who pays for it and who contributes.',
  styles,
  body: ({ contributors }) => `<div class="page-top wrap">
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
      `<p>Use it under the MIT license, also in an app you sell.${note('license', 'About the license', 'Parts made by others keep their own licenses. On the web, the module that contains FFmpeg is under the LGPL 2.1 or later. An app can leave it out. On Android, FFmpeg is an add-on under the same license.')}</p>`,
    ],
    ['Results, good and bad', '<p>The benchmarks also show where XVP is behind.</p>'],
    [
      'Nobody watches you watch',
      `<p>No cookies, no analytics, no accounts and no ads.${note('privacy', 'About apps that use the SDK', 'Apps made by others with our SDK have their own rules. The SDKs can add playback details to the requests for a stream, for the company that runs it. They do so only if the app turns that on.')}</p>`,
    ],
  ])}
</section>

<section class="chapter wrap" id="contributors" aria-labelledby="contributors-title">
  <div class="chapter-head split">
    <h2 id="contributors-title">Contributors</h2>
    <p id="help">Join them with code, a file that does not play, a test on your device or a translation.</p>
  </div>
  <ul class="people" data-contributors>${faces(contributors)}</ul>
  <div class="actions"><a class="go" href="${github}/blob/main/CONTRIBUTING.md">Guide for contributors</a><a class="go" href="${github}/issues/new">Open an issue</a></div>
</section>

<div class="chapter wrap" id="contact">
  <section id="team" aria-labelledby="team-title">
    <div class="chapter-head"><h2 id="team-title">Who runs it</h2></div>
    <ul class="who">${portrait(lead)}</ul>
  </section>
  <section id="sponsors" aria-labelledby="sponsors-title">
    <h3 id="sponsors-title">Sponsors</h3>
    <ul class="people logos">${logos}</ul>
  </section>
  <div class="actions"><a class="go" href="${write('Sponsoring the XVP Foundation')}">Become a sponsor</a><a class="go" href="${write('Joining the XVP Foundation team')}">Join the team</a></div>
</div>`,
}

export default { about }
