#!/usr/bin/env python3
"""Plays every title of the lab with the Android SDK, on one or more devices at once, and shows what does not play.

Start the media server first, with `node lab/shared/server.mjs --media-only`, and build the tests with
`gradle -p packages/xvp-android :core:assembleDebugAndroidTest`. Then:

    lab/android/catalogue.py emulator-5554 emulator-5556

Without FFmpeg some titles cannot play, and the player has to say so. If the folder that `-PxvpLibraries` names also has
the library of the add-on, pass `--ffmpeg`, and all of them have to play. `--titles` names some of them, `--group` one
group.
`--without hevc10` is for a device that has no decoder for HEVC with ten bits, as the emulator with Android 11. The
results go to .lab/proof/catalogue-android.json.
"""

import argparse
import json
import pathlib
import queue
import re
import subprocess
import sys
import threading
import time
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parents[2]
APK = ROOT / 'packages/xvp-android/core/build/outputs/apk/androidTest/debug/core-debug-androidTest.apk'
PACKAGE = 'com.xvpfoundation.xvp.test'
SERVER = 'http://127.0.0.1:5185'
BUSY = 75  # what a wrapper says if somebody else still has the device

# What needs FFmpeg. Everything else has to play on every device that does not lack a decoder.
CONTAINERS = {'asf', 'wmv', 'mxf', 'gxf', 'wtv', 'nut', 'y4m', 'rm', 'dv', 'ivf', 'w64', 'wv', 'tta', 'au', 'caf'}
VIDEO = set('''avrp cfhd cinepak dnxhd dvvideo ffv1 ffvhuff flv1 h261 huffyuv magicyuv msmpeg4v2 msmpeg4v3 msvideo1 prores
qtrle r10k r210 rawvideo rpza rv10 rv20 smc svq1 utvideo v210 wmv1 wmv2'''.split())
AUDIO = set('''adpcm_g722 adpcm_ima_qt adpcm_swf dts nellymoser pcm_bluray pcm_dvd truehd tta wavpack wmav1 wmav2'''.split())
ODD = {'custom-h263p'}  # H.263 in a size that only its second version has


def kind(title):
    """The codec of the pictures, with what not every decoder of it can do."""
    streams = [stream for stream in title.get('streams', []) if stream['codec_type'] == 'video']
    pixels = streams[0].get('pix_fmt', '') if streams else ''
    more = '10' if '10' in pixels else '444' if '444' in pixels else ''
    return title['video'] + more


def expected(title, lacks=(), has_ffmpeg=False):
    """What the player makes of a title, on a device without some decoders."""
    if title.get('expect') == 'reject':
        return 'rejected'
    if title.get('expect') in ('freeze', 'mute'):
        return 'control'
    if has_ffmpeg:
        return 'plays'
    if title['container'] in CONTAINERS or title['video'] in VIDEO or title['id'] in ODD:
        return 'unsupported'
    if kind(title) == 'h264444' or kind(title) in lacks:
        return 'unsupported'
    if title['audio'] in AUDIO:
        return 'unsupported' if title['video'] == 'none' else 'silent'
    return 'plays'


class Device:
    def __init__(self, serial, options):
        self.serial, self.software, self.wrapper, self.apk = serial, options.software, options.wrapper, options.apk

    def shell(self, command, seconds):
        """Runs a command in which `adb` talks to this device."""
        if self.wrapper:  # takes turns with others who use the same emulator
            arguments = [self.wrapper, '=' + self.serial.rpartition('-')[2], command]
        else:
            arguments = ['sh', '-c', command.replace('adb ', f'adb -s {self.serial} ')]
        while True:
            done = subprocess.run(arguments, capture_output=True, text=True, errors='replace', timeout=seconds + 900)
            if done.returncode != BUSY:
                return done.stdout + done.stderr

    def play(self, titles):
        """Plays some titles and gives a row for each of them."""
        runner = f'{PACKAGE}/androidx.test.runner.AndroidJUnitRunner'
        # Another build of the tests can have come there meanwhile, so it is installed each time.
        command = (
            f"adb install -r -t '{self.apk}' >/dev/null; adb reverse tcp:5185 tcp:5185 >/dev/null; "
            f'adb shell am instrument -w -e class com.xvpfoundation.xvp.CatalogueTest '
            f"-e titles {','.join(titles)} -e software {'true' if self.software else 'false'} {runner}"
        )
        output = self.shell(command, 420 + 60 * len(titles))
        rows = {}
        for line in output.splitlines():
            if line.startswith('XvpTitle '):
                row = json.loads(line[9:])
                rows[row['id']] = row
        missing = [title for title in titles if title not in rows]
        if missing:  # the app has crashed with the first of them
            errors = [line for line in output.splitlines() if re.search(r'(Error|Exception|crash)', line)]
            why = ' '.join(errors[:2]) or output.strip()[-300:]
            rows[missing[0]] = {'id': missing[0], 'verdict': 'FAILS', 'step': 'crash', 'why': why}
        return rows


def work(device, waiting, rows, lock):
    while True:
        try:
            titles = waiting.get_nowait()
        except queue.Empty:
            return
        found = device.play(titles)
        rest = [title for title in titles if title not in found]
        with lock:
            rows[device.serial].update(found)
        if rest:
            waiting.put(rest)
        verdicts = ', '.join(f"{title} {row['verdict']}" for title, row in found.items())
        print(f'{device.serial}: {verdicts}', file=sys.stderr, flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('devices', nargs='+', help='serial numbers, as `adb devices` lists them')
    parser.add_argument('--titles', help='only these, separated by commas')
    parser.add_argument('--group', help='only one group, such as Matrix')
    parser.add_argument('--each', action='store_true', help='plays every title on every device instead of sharing them')
    parser.add_argument('--software', action='store_true', help='prefers decoders in software')
    parser.add_argument('--without', default='', help='what the devices cannot decode, such as hevc10')
    parser.add_argument('--ffmpeg', action='store_true', help='the tests were built with the add-on')
    parser.add_argument('--chunk', type=int, default=12, help='how many titles one run of the app plays')
    parser.add_argument('--apk', type=pathlib.Path, default=APK, help='another build of the tests')
    parser.add_argument('--wrapper', help='a program that gets a port and a command, and gives us the device for so long')
    parser.add_argument('--out', default=str(ROOT / '.lab/proof/catalogue-android.json'))
    options = parser.parse_args()

    catalogue = json.load(urllib.request.urlopen(f'{SERVER}/api/cases', timeout=10))
    titles = [title for title in catalogue['cases'] if not title['protocol'].endswith('-wasm')]
    titles = {title['id']: title for title in titles + catalogue['demos']}
    names = options.titles.split(',') if options.titles else list(titles)
    if options.group:
        names = [name for name in names if titles[name]['group'] == options.group]
    unknown = [name for name in names if name not in titles]
    if unknown:
        parser.error(f'unknown titles: {unknown}')

    chunks = [names[at:at + options.chunk] for at in range(0, len(names), options.chunk)]
    shared = queue.Queue()
    rows, lock, threads = {serial: {} for serial in options.devices}, threading.Lock(), []
    start = time.time()
    for serial in options.devices:
        waiting = queue.Queue() if options.each else shared
        if options.each or serial == options.devices[0]:
            for chunk in chunks:
                waiting.put(chunk)
        device = Device(serial, options)
        threads.append(threading.Thread(target=work, args=(device, waiting, rows, lock)))
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()

    out = pathlib.Path(options.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps({'key': catalogue['key'], 'software': options.software, 'devices': rows}, indent=1))
    wrong = 0
    for serial, found in rows.items():
        counts = {}
        for name in names:
            row = found.get(name)
            if not row:
                continue
            wanted = expected(titles[name], options.without.split(','), options.ffmpeg)
            counts[row['verdict']] = counts.get(row['verdict'], 0) + 1
            if row['verdict'] == wanted:
                continue
            wrong += 1
            what = row.get('why') or row.get('error') or f"missing {row.get('missing')}"
            decoders = '/'.join(str(row.get(kind) or '-') for kind in ('video', 'audio'))
            print(f"{serial} {name:28} {row['verdict']} instead of {wanted}: {row.get('step', '')} "
                  f"{re.sub(chr(10), ' ', str(what))[:150]} [{decoders}]")
        print(f"{serial}: {counts}")
    print(f'{wrong} of {len(names)} titles are not as they should be, after {time.time() - start:.0f} s')
    sys.exit(1 if wrong else 0)


if __name__ == '__main__':
    main()
