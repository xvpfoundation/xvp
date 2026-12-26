/*
 * A demuxer that plays Standard MIDI files as PCM.
 * Copyright (c) 2026 Omar Albeik
 *
 * This library is free software; you can redistribute it and/or modify it under the terms of the
 * GNU Lesser General Public License as published by the Free Software Foundation; either version
 * 2.1 of the License, or (at your option) any later version.
 *
 * MIDI holds notes, not sound. TinySoundFont plays them with the instruments of a SoundFont that
 * the host supplies. Without one, the small set generated here still plays every part.
 */
#include <emscripten.h>
#include <libavformat/avformat.h>
#include <libavformat/demux.h>
#include <libavformat/internal.h>
#include <libavutil/channel_layout.h>
#include <libavutil/intreadwrite.h>
#include <libavutil/mem.h>
#include <math.h>
#include <string.h>
#define TSF_IMPLEMENTATION
#define TSF_STATIC
#define TSF_NO_STDIO
#define TML_IMPLEMENTATION
#define TML_STATIC
#define TML_NO_STDIO
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wunused-function"
#include "tml.h"
#include "tsf.h"
#pragma clang diagnostic pop

#define RATE 44100
#define BLOCK 1024
#define PACKET 2048
#define TAIL 2000
#define MAX_MIDI (4 * 1024 * 1024)
#define MAX_FONT (96 * 1024 * 1024)
#define DRUMS 9

EM_JS(int, soundfont_size, (), { return Module['soundfont'] ? Module['soundfont'].size : 0; });

EM_JS(int, soundfont_read, (void *out, int offset, int size), {
    const part = Module['soundfont'].slice(offset, offset + size);
    const bytes = new Uint8Array(new FileReaderSync().readAsArrayBuffer(part));
    HEAPU8.set(bytes, out);
    return bytes.length;
});

typedef struct Font {
    int offset, size;
} Font;

static int font_read(void *opaque, void *out, unsigned size) {
    Font *font = opaque;
    if (size > (unsigned)(font->size - font->offset))
        size = font->size - font->offset;
    const int read = size ? soundfont_read(out, font->offset, size) : 0;
    font->offset += read;
    return read;
}

static int font_skip(void *opaque, unsigned count) {
    Font *font = opaque;
    if (count > (unsigned)(font->size - font->offset))
        return 0;
    font->offset += count;
    return 1;
}

/* One generated instrument. A period of its waveform holds the listed partials. */
typedef struct Voice {
    float partials[8];
    float slope; /* Partials after the list fall by this power. Zero ends the series. */
    float attack, decay, sustain, release;
    int cutoff, sweep; /* The filter in cents, and how far its envelope opens it. */
    float vibrato, level;
} Voice;

enum {
    PIANO,
    BELL,
    ORGAN,
    PLUCK,
    DRIVE,
    BASS,
    STRINGS,
    BRASS,
    REED,
    PIPE,
    SQUARE,
    SAW,
    PAD,
    VOICES
};

static const Voice voices[VOICES] = {
    [PIANO] = {{1, .55, .3, .25, .12, .1, .05, .06}, 2.4, .002, 9, 0, .35, 9300, 2200, 0, 0},
    [BELL] = {{1, .05, .02, .35, .02, .12, 0, .06}, 0, .001, 4, 0, .8, 13500, 0, 0, 1},
    [ORGAN] = {{1, .8, .5, .5, 0, .25, 0, .3}, 0, .008, 0, 1, .06, 13500, 0, 6, 7},
    [PLUCK] = {{1, .6, .45, .2, .22, .12, .08, .04}, 1.8, .002, 6, 0, .2, 9600, 1900, 0, 1},
    [DRIVE] = {{1, .7, .6, .5, .45, .4, .35, .3}, 1.0, .004, 14, .5, .15, 10700, 0, 4, 9},
    [BASS] = {{1, .7, .35, .2, .12, .08, .05, .03}, 2.0, .003, 8, .1, .12, 8300, 1600, 0, 0},
    [STRINGS] = {{1, .5, .4, .25, .22, .16, .12, .1}, 1.4, .09, 0, 1, .35, 10300, 0, 9, 7},
    [BRASS] = {{1, .8, .7, .55, .4, .3, .2, .15}, 1.5, .035, 5, .7, .15, 8700, 2100, 5, 6},
    [REED] = {{1, .12, .6, .1, .35, .08, .2, .05}, 1.6, .03, 0, 1, .1, 10700, 0, 6, 7},
    [PIPE] = {{1, .18, .08, .03, .01, 0, 0, 0}, 0, .05, 0, 1, .14, 13500, 0, 11, 4},
    [SQUARE] = {{1, 0, .333, 0, .2, 0, .143, 0}, 0, .004, 0, 1, .08, 11600, 0, 4, 10},
    [SAW] = {{1, .5, .333, .25, .2, .167, .143, .125}, 1.0, .004, 0, 1, .1, 11300, 0, 4, 9},
    [PAD] = {{1, .4, .3, .15, .15, .08, .06, .04}, 1.6, .5, 0, 1, .9, 9300, 900, 7, 8},
};

/* The sixteen General MIDI families of eight programs, and the exceptions. */
static const uint8_t families[16] = {PIANO, BELL, ORGAN, PLUCK, BASS, STRINGS, STRINGS, BRASS,
                                     REED,  PIPE, SAW,   PAD,   PAD,  PLUCK,   BELL,    PAD};

static int family(int program) {
    if (program == 29 || program == 30)
        return DRIVE;
    if (program == 45 || program == 46)
        return PLUCK;
    if (program == 47 || program == 55)
        return BASS;
    if (program == 80)
        return SQUARE;
    return families[program / 8];
}

/* Percussion: a tone that falls in pitch, mixed with noise, both dying away. */
typedef struct Drum {
    uint8_t from, to;
    float tone, drop, noise, bright, seconds, level;
} Drum;

static const Drum drums[] = {
    {0, 36, 55, 2.6, .12, .1, .45, -2}, {37, 37, 900, 0, .3, .8, .05, 6},
    {38, 40, 185, .5, .8, .75, .28, 3}, {41, 41, 82, .7, .1, .2, .55, 3},
    {42, 42, 0, 0, 1, .98, .06, 11},    {43, 43, 98, .7, .1, .2, .5, 3},
    {44, 44, 0, 0, 1, .95, .08, 12},    {45, 45, 116, .7, .1, .2, .45, 3},
    {46, 46, 0, 0, 1, .97, .4, 11},     {47, 47, 138, .7, .1, .2, .42, 3},
    {48, 48, 164, .7, .1, .2, .4, 3},   {49, 49, 0, 0, 1, .9, 1.4, 9},
    {50, 50, 196, .7, .1, .2, .36, 3},  {51, 51, 520, 0, .7, .96, .9, 14},
    {52, 52, 0, 0, 1, .85, 1.1, 9},     {53, 53, 780, 0, .3, .96, .8, 13},
    {54, 55, 0, 0, 1, .98, .35, 12},    {56, 56, 560, 0, .1, .5, .22, 9},
    {57, 58, 0, 0, 1, .88, 1.3, 9},     {59, 59, 470, 0, .7, .96, .9, 14},
    {60, 68, 330, .3, .15, .4, .2, 7},  {69, 75, 0, 0, 1, .95, .09, 12},
    {76, 77, 820, 0, .1, .5, .09, 8},   {78, 81, 1900, 0, .1, .9, .5, 14},
    {82, 127, 0, 0, 1, .95, .1, 13},
};
#define DRUM_COUNT (sizeof(drums) / sizeof(*drums))

#define CYCLE 2048
/* Waveforms cover the keyboard in bands. Higher notes leave out the partials that would alias. */
#define BANDS 6

static float *waveform(float *out, const Voice *voice, int band) {
    const int limit = FFMIN(64, 200 >> band);
    float peak = 0;
    for (int n = 0; n < CYCLE; n++) {
        float sum = 0;
        for (int h = 1; h <= limit; h++) {
            const float gain = h <= 8         ? voice->partials[h - 1]
                               : voice->slope ? voice->partials[7] * powf(8.f / h, voice->slope)
                                              : 0;
            /* Spread the phases, so that the partials do not all peak together. */
            if (gain)
                sum +=
                    gain * sinf(2 * (float)M_PI * ((float)(h * n % CYCLE) / CYCLE + h * h * .11f));
        }
        out[n] = sum;
        peak = fmaxf(peak, fabsf(sum));
    }
    for (int n = 0; n < CYCLE; n++)
        out[n] *= .7f / peak;
    /* Interpolation reads one sample past the loop. */
    out[CYCLE] = out[0];
    return out + CYCLE + 1;
}

static float *percussion(float *out, const Drum *drum) {
    const int length = drum->seconds * RATE;
    uint32_t seed = 0x9e3779b9 + drum->from;
    float phase = 0, low = 0;
    for (int n = 0; n < length; n++) {
        const float at = (float)n / length, fade = expf(-6 * at) * (1 - at);
        seed = seed * 1664525 + 1013904223;
        const float white = (int32_t)seed / 2147483648.f;
        /* A one pole filter splits the noise. Brighter drums keep its upper part. */
        low += .25f * (white - low);
        const float noise = drum->bright * (white - low) + (1 - drum->bright) * low * 2;
        phase += drum->tone * (1 + drum->drop * expf(-30 * at)) / RATE;
        out[n] =
            fade * (drum->noise * noise + (drum->tone ? .8f : 0) * sinf(2 * (float)M_PI * phase));
    }
    out[length] = 0;
    return out + length + 1;
}

static void region_defaults(struct tsf_region *region) {
    memset(region, 0, sizeof(*region));
    region->hikey = region->hivel = 127;
    region->sample_rate = RATE;
    region->pitch_keycenter = 60;
    region->pitch_keytrack = 100;
    region->initialFilterFc = 13500;
    region->modenv.sustain = 1;
}

/* Fill in the structures that TinySoundFont otherwise reads from a file. */
static tsf *instruments(void) {
    size_t samples = VOICES * BANDS * (CYCLE + 1);
    for (size_t i = 0; i < DRUM_COUNT; i++)
        samples += (size_t)(drums[i].seconds * RATE) + 1;
    tsf *font = calloc(1, sizeof(*font));
    if (!font)
        return NULL;
    font->outSampleRate = RATE;
    font->fontSamples = malloc(samples * sizeof(float));
    font->presets = calloc(129, sizeof(*font->presets));
    if (!font->fontSamples || !font->presets)
        goto fail;
    font->presetNum = 129;
    float *next = font->fontSamples;
    unsigned waves[VOICES][BANDS];
    for (int v = 0; v < VOICES; v++)
        for (int b = 0; b < BANDS; b++) {
            waves[v][b] = next - font->fontSamples;
            next = waveform(next, &voices[v], b);
        }
    for (int program = 0; program < 128; program++) {
        struct tsf_preset *preset = &font->presets[program];
        const int kind = family(program);
        const Voice *voice = &voices[kind];
        preset->preset = program;
        preset->regions = malloc(BANDS * sizeof(*preset->regions));
        if (!preset->regions)
            goto fail;
        preset->regionNum = BANDS;
        for (int b = 0; b < BANDS; b++) {
            struct tsf_region *region = &preset->regions[b];
            region_defaults(region);
            region->lokey = b ? 36 + b * 12 : 0;
            region->hikey = b == BANDS - 1 ? 127 : 47 + b * 12;
            region->offset = region->loop_start = waves[kind][b];
            region->loop_end = region->offset + CYCLE - 1;
            region->end = region->offset + CYCLE;
            region->loop_mode = TSF_LOOPMODE_CONTINUOUS;
            /* One waveform is one period of middle C at this rate. */
            region->sample_rate = lrint(261.625565 * CYCLE);
            region->attenuation = voice->level + 6;
            region->ampenv = (struct tsf_envelope){.attack = voice->attack,
                                                   .decay = voice->decay,
                                                   .sustain = voice->sustain,
                                                   .release = voice->release};
            region->modenv =
                (struct tsf_envelope){.decay = voice->decay / 4, .release = voice->release};
            region->initialFilterFc = voice->cutoff;
            region->modEnvToFilterFc = voice->sweep;
            region->delayVibLFO = .25f;
            region->freqVibLFO = -686;
            region->vibLfoToPitch = voice->vibrato;
        }
    }
    struct tsf_preset *kit = &font->presets[128];
    kit->bank = 128;
    kit->regions = malloc(DRUM_COUNT * sizeof(*kit->regions));
    if (!kit->regions)
        goto fail;
    kit->regionNum = DRUM_COUNT;
    for (size_t i = 0; i < DRUM_COUNT; i++) {
        struct tsf_region *region = &kit->regions[i];
        region_defaults(region);
        region->lokey = drums[i].from;
        region->hikey = drums[i].to;
        region->pitch_keycenter = drums[i].from ? drums[i].from : 36;
        region->pitch_keytrack = drums[i].from ? 30 : 0;
        /* A closed hat silences an open one. */
        region->group = drums[i].from == 42 || drums[i].from == 44 || drums[i].from == 46;
        region->attenuation = drums[i].level;
        region->ampenv = (struct tsf_envelope){.sustain = 1, .release = drums[i].seconds};
        region->offset = next - font->fontSamples;
        next = percussion(next, &drums[i]);
        region->end = next - font->fontSamples - 1;
    }
    return font;
fail:
    tsf_close(font);
    return NULL;
}

typedef struct Midi {
    tsf *font;
    tml_message *first, *next;
    int64_t position, length; /* In samples. */
} Midi;

static int midi_probe(const AVProbeData *p) {
    if (p->buf_size < 14)
        return 0;
    if (!memcmp(p->buf, "RIFF", 4) && !memcmp(p->buf + 8, "RMID", 4))
        return AVPROBE_SCORE_MAX;
    return !memcmp(p->buf, "MThd", 4) && AV_RB32(p->buf + 4) >= 6 ? AVPROBE_SCORE_MAX : 0;
}

static int midi_close(AVFormatContext *s) {
    Midi *midi = s->priv_data;
    tsf_close(midi->font);
    tml_free(midi->first);
    midi->font = NULL;
    midi->first = NULL;
    return 0;
}

/* Every channel needs a program before its first note, since many files omit one. */
static void reset(Midi *midi) {
    tsf_reset(midi->font);
    for (int channel = 0; channel < 16; channel++) {
        tsf_channel_set_bank_preset(midi->font, channel, channel == DRUMS ? 128 : 0, 0);
        tsf_channel_set_presetnumber(midi->font, channel, 0, channel == DRUMS);
    }
    midi->next = midi->first;
    midi->position = 0;
}

static int midi_header(AVFormatContext *s) {
    Midi *midi = s->priv_data;
    const int64_t size = avio_size(s->pb);
    if (size < 14 || size > MAX_MIDI)
        return AVERROR_INVALIDDATA;
    uint8_t *data = av_malloc(size);
    if (!data)
        return AVERROR(ENOMEM);
    const int ret = avio_read(s->pb, data, size);
    if (ret != size) {
        av_free(data);
        return ret < 0 ? ret : AVERROR_INVALIDDATA;
    }
    /* A RIFF file wraps the same data in a chunk. */
    int64_t start = 0;
    if (!memcmp(data, "RIFF", 4))
        for (start = 12; start + 8 <= size && memcmp(data + start, "data", 4);)
            start += 8 + ((int64_t)AV_RL32(data + start + 4) + 1 & ~1);
    if (start)
        start += 8;
    if (start < size)
        midi->first = tml_load_memory(data + start, size - start);
    av_free(data);
    unsigned length = 0;
    if (!midi->first || !tml_get_info(midi->first, NULL, NULL, NULL, NULL, &length) || !length)
        return AVERROR_INVALIDDATA;

    Font font = {.size = soundfont_size()};
    if (font.size > 0 && font.size <= MAX_FONT) {
        struct tsf_stream stream = {&font, font_read, font_skip};
        midi->font = tsf_load(&stream);
    }
    if (!midi->font)
        midi->font = instruments();
    if (!midi->font || !tsf_set_max_voices(midi->font, 192))
        return AVERROR(ENOMEM);
    tsf_set_output(midi->font, TSF_STEREO_INTERLEAVED, RATE, -6);
    reset(midi);

    AVStream *st = avformat_new_stream(s, NULL);
    if (!st)
        return AVERROR(ENOMEM);
    midi->length = ((int64_t)length + TAIL) * RATE / 1000;
    avpriv_set_pts_info(st, 64, 1, RATE);
    st->duration = midi->length;
    st->start_time = 0;
    st->codecpar->codec_type = AVMEDIA_TYPE_AUDIO;
    st->codecpar->codec_id = AV_CODEC_ID_PCM_F32LE;
    st->codecpar->sample_rate = RATE;
    st->codecpar->ch_layout = (AVChannelLayout)AV_CHANNEL_LAYOUT_STEREO;
    return 0;
}

static void apply(Midi *midi, const tml_message *m, int notes) {
    tsf *font = midi->font;
    switch (m->type) {
    case TML_PROGRAM_CHANGE:
        tsf_channel_set_presetnumber(font, m->channel, m->program, m->channel == DRUMS);
        break;
    case TML_NOTE_ON:
        if (notes)
            tsf_channel_note_on(font, m->channel, m->key, m->velocity / 127.f);
        break;
    case TML_NOTE_OFF:
        if (notes)
            tsf_channel_note_off(font, m->channel, m->key);
        break;
    case TML_PITCH_BEND:
        tsf_channel_set_pitchwheel(font, m->channel, m->pitch_bend);
        break;
    case TML_CONTROL_CHANGE:
        tsf_channel_midi_control(font, m->channel, m->control, m->control_value);
        break;
    }
}

/* Events take effect within a block of samples, 1.5 ms at most from their time. */
static void render(Midi *midi, float *out, int samples) {
    while (samples > 0) {
        const int block = FFMIN(samples, 64);
        const int64_t until = (midi->position + block) * 1000 / RATE;
        for (; midi->next && midi->next->time < until; midi->next = midi->next->next)
            apply(midi, midi->next, 1);
        tsf_render_float(midi->font, out, block, 0);
        midi->position += block;
        out += block * 2;
        samples -= block;
    }
}

static int midi_packet(AVFormatContext *s, AVPacket *pkt) {
    Midi *midi = s->priv_data;
    const int samples = FFMIN(PACKET, midi->length - midi->position);
    if (samples <= 0)
        return AVERROR_EOF;
    const int ret = av_new_packet(pkt, samples * 2 * sizeof(float));
    if (ret < 0)
        return ret;
    pkt->pts = pkt->dts = midi->position;
    pkt->duration = samples;
    render(midi, (float *)pkt->data, samples);
    return 0;
}

/* Restore every controller, then play the last seconds silently, so that notes still sounding at
 * the target are heard. */
static int midi_seek(AVFormatContext *s, int index, int64_t timestamp, int flags) {
    Midi *midi = s->priv_data;
    const int64_t target = av_clip64(timestamp, 0, midi->length);
    const int64_t warm = FFMAX(0, target - 4 * RATE);
    reset(midi);
    for (; midi->next && (int64_t)midi->next->time * RATE / 1000 < warm;
         midi->next = midi->next->next)
        apply(midi, midi->next, 0);
    midi->position = warm;
    float scratch[BLOCK * 2];
    while (midi->position < target)
        render(midi, scratch, FFMIN(BLOCK, target - midi->position));
    return 0;
}

const FFInputFormat xvp_midi_demuxer = {
    .p.name = "midi",
    .p.long_name = "Standard MIDI File",
    .p.extensions = "mid,midi,kar,rmi",
    .p.flags = AVFMT_NOBINSEARCH | AVFMT_NOGENSEARCH,
    .priv_data_size = sizeof(Midi),
    .flags_internal = FF_INFMT_FLAG_INIT_CLEANUP,
    .read_probe = midi_probe,
    .read_header = midi_header,
    .read_packet = midi_packet,
    .read_close = midi_close,
    .read_seek = midi_seek,
};
