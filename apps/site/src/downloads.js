// Offer the player for the device in the visitor's hands. Every other one stays
// in the list below, so a wrong guess costs nothing.
const agent = navigator.userAgent + ' ' + (navigator.userAgentData?.platform ?? '')

function device() {
  if (/android/i.test(agent)) return 'android'
  if (/iPhone|iPad|iPod/.test(agent)) return 'ios'
  // An iPad says that it is a Mac. No Mac has a touchscreen.
  if (/Macintosh/.test(agent)) return navigator.maxTouchPoints > 1 ? 'ios' : 'macos'
  if (/Windows/.test(agent)) return 'windows'
  if (/Linux/.test(agent)) return 'linux'
  return 'web'
}

const yours = document.querySelector('.yours')
const found = device()
for (const one of yours.querySelectorAll('[data-device]')) one.hidden = one.dataset.device !== found
yours.classList.add('found')

// The top of the page already is this row, unless a link leads right to it.
document.getElementById(found).hidden = location.hash !== '#' + found
