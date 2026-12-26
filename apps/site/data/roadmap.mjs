// The goals of XVP, in the order we work on them. `today` is measured. `done` says
// how we will know that a goal is reached, without a number or a date: those are for
// the foundation to set. Pages add the drawings.

/**
 * What plays with FFmpeg left out. Web: packages/xvp-web/docs/files.md, "Play without FFmpeg".
 * Apple: the format test of bench/README.md, with `XVP without FFmpeg` as the player.
 */
export const withoutFFmpeg = [
  { name: 'Web', whole: 12, silent: 3, none: 9 },
  { name: 'Mac', whole: 12, silent: 0, none: 12 },
]

export const goals = [
  {
    id: 'reliability',
    title: 'Reliability',
    why: 'A movie lasts two hours. Trains go through tunnels, and headphones run out of battery. Playback has to survive all of it.',
    done: 'Long sessions, a changing network and a changing audio route pass our test lab on all five platforms.',
  },
  {
    id: 'light',
    title: 'Less that needs FFmpeg',
    why: 'Most people open a few common formats. Without FFmpeg, an app that plays those is a smaller download. For everything else, FFmpeg stays available.',
    done: 'The common formats play in full without FFmpeg, on the web and in the apps.',
  },
  {
    id: 'android',
    title: 'Android, level with the rest',
    why: 'If you build for iPhone and Android, you should not have to plan two different apps.',
    done: 'What works on iOS works on Android too.',
  },
  {
    id: 'ports',
    title: 'Windows and Linux',
    why: 'Both can use the web player today. A native player can talk to the display, the sound and the graphics hardware directly.',
    done: 'One local file plays on both, with picture and sound in step. The rest follows from there.',
  },
]
