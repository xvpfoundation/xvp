// SPDX-License-Identifier: LGPL-2.1-or-later
// Dolby Vision profile 5, and AV1 profile 10.0, store pictures in a color
// space of their own. They show purple and green until each picture's metadata
// is applied. This turns them into ordinary HDR10 pictures, which the page
// then shows or tone maps like any other. Profiles 7 and 8 already hold a
// standard base picture and pass through.
#include <libavutil/dovi_meta.h>
#include <libavutil/frame.h>
#include <libavutil/mem.h>
#include <math.h>
#include <string.h>

// The brightness curve is too slow to evaluate for every sample, so both of its
// directions come from tables. The first has even steps. The second has 256 per
// doubling of light, which its input's own exponent and mantissa select.
enum { TO_LIGHT = 8192, DOUBLINGS = 30, FROM_LIGHT = DOUBLINGS * 256 };
static float to_light[TO_LIGHT + 1], from_light[FROM_LIGHT + 1];

typedef float Vector __attribute__((vector_size(16)));
typedef int32_t Integers __attribute__((vector_size(16)));

typedef struct {
    int pieces, mmr[AV_DOVI_MAX_PIECES];
    float pivots[AV_DOVI_MAX_PIECES + 1], poly[AV_DOVI_MAX_PIECES][3];
    float constant[AV_DOVI_MAX_PIECES];
    Vector coef[AV_DOVI_MAX_PIECES][3][2]; // zero above the order
} Curve;

static struct {
    Curve curves[3];
    float intensity[1024];   // the first curve, for every sample value
    Vector cones[3], rgb[3]; // matrix columns
    float offset[3];
} setup;
static AVFrame *output;
static Vector *lines; // two rows of color

// SMPTE ST 2084, as a fraction of 10,000 cd/m2.
static void fill_tables(void) {
    const double m1 = 2610. / 16384, m2 = 2523. / 32, c1 = 3424. / 4096, c2 = 2413. / 128,
                 c3 = 2392. / 128;
    for (int i = 0; i <= TO_LIGHT; ++i) {
        const double p = pow((double)i / TO_LIGHT, 1 / m2);
        to_light[i] = pow(fmax(p - c1, 0) / (c2 - c3 * p), 1 / m1);
    }
    for (int i = 0; i <= FROM_LIGHT; ++i) {
        const double light = ldexp(1 + (i % 256 + .5) / 256, i / 256 - DOUBLINGS);
        const double p = pow(fmin(light, 1), m1);
        from_light[i] = pow((c1 + c2 * p) / (1 + c3 * p), m2);
    }
    // Everything darker is black.
    from_light[0] = 0;
}

static int load_curve(Curve *out, const AVDOVIReshapingCurve *in, const AVDOVIRpuDataHeader *head) {
    const float unit = 1.f / (float)(1LL << head->coef_log2_denom);
    if (in->num_pivots < 2 || in->num_pivots > AV_DOVI_MAX_PIECES + 1)
        return 0;
    out->pieces = in->num_pivots - 1;
    for (int i = 0; i <= out->pieces; ++i)
        out->pivots[i] = in->pivots[i] / 1023.f;
    for (int i = 0; i < out->pieces; ++i) {
        out->mmr[i] = in->mapping_idc[i] == AV_DOVI_MAPPING_MMR;
        if (out->mmr[i] && (in->mmr_order[i] < 1 || in->mmr_order[i] > 3))
            return 0;
        for (int k = 0; k < 3; ++k)
            out->poly[i][k] = out->mmr[i] ? 0 : in->poly_coef[i][k] * unit;
        out->constant[i] = in->mmr_constant[i] * unit;
        memset(out->coef[i], 0, sizeof(out->coef[i]));
        for (int o = 0; out->mmr[i] && o < in->mmr_order[i]; ++o)
            for (int k = 0; k < 7; ++k)
                out->coef[i][o][k / 4][k % 4] = in->mmr_coef[i][o][k] * unit;
    }
    return 1;
}

static inline float reshape(const Curve *curve, const float in[3], int component) {
    const float s = fminf(fmaxf(in[component], curve->pivots[0]), curve->pivots[curve->pieces]);
    int i = 0;
    while (i + 1 < curve->pieces && s >= curve->pivots[i + 1])
        ++i;
    float out;
    if (curve->mmr[i]) {
        // Each component and product of components has its own cubic.
        const Vector a = {in[0], in[1], in[2], in[0] * in[1]};
        const Vector b = {in[0] * in[2], in[1] * in[2], in[0] * in[1] * in[2], 0};
        const Vector(*c)[2] = curve->coef[i];
        const Vector sum = a * (c[0][0] + a * (c[1][0] + a * c[2][0])) +
                           b * (c[0][1] + b * (c[1][1] + b * c[2][1]));
        out = curve->constant[i] + sum[0] + sum[1] + sum[2] + sum[3];
    } else {
        out = (curve->poly[i][2] * s + curve->poly[i][1]) * s + curve->poly[i][0];
    }
    return fminf(fmaxf(out, 0), 1);
}

// The metadata can change with every picture, and this costs microseconds.
static int prepare(const AVDOVIMetadata *data) {
    const AVDOVIRpuDataHeader *head = av_dovi_get_header(data);
    const AVDOVIDataMapping *mapping = av_dovi_get_mapping(data);
    const AVDOVIColorMetadata *color = av_dovi_get_color(data);
    // Hunt-Pointer-Estevez cone responses at D65 to BT.2020.
    static const float cones[3][3] = {{3.06441879f, -2.16597676f, 0.10155818f},
                                      {-0.65612108f, 1.78554118f, -0.12943749f},
                                      {0.01736321f, -0.04725154f, 1.03004253f}};
    for (int i = 0; i < 3; ++i)
        if (!load_curve(setup.curves + i, mapping->curves + i, head))
            return 0;
    for (int i = 0; i < 3; ++i) {
        setup.offset[i] = av_q2d(color->ycc_to_rgb_offset[i]);
        for (int j = 0; j < 3; ++j) {
            setup.cones[j][i] = av_q2d(color->ycc_to_rgb_matrix[3 * i + j]);
            setup.rgb[j][i] = 0;
            for (int k = 0; k < 3; ++k)
                setup.rgb[j][i] += cones[i][k] * av_q2d(color->rgb_to_lms_matrix[3 * k + j]);
        }
    }
    for (int i = 0; i < 1024; ++i) {
        const float in[3] = {i / 1023.f};
        setup.intensity[i] = reshape(setup.curves, in, 0) - setup.offset[0];
    }
    if (!to_light[TO_LIGHT])
        fill_tables();
    return 1;
}

static inline Integers limit(Integers v, int high) {
    const Integers top = {high, high, high, high};
    v &= v > 0;
    return (v & (v < top)) | (top & (v >= top));
}

// One sample to BT.2020 R'G'B' with the brightness curve applied. The color
// already went through the first matrix.
static inline Vector sample(float intensity, Vector color) {
    const Integers at = limit(
        __builtin_convertvector((intensity * setup.cones[0] + color) * TO_LIGHT + .5f, Integers),
        TO_LIGHT);
    const Vector light = to_light[at[0]] * setup.rgb[0] + to_light[at[1]] * setup.rgb[1] +
                         to_light[at[2]] * setup.rgb[2];
    // Shifted down, a float's bits count 256ths of a doubling.
    const Integers step = limit(((Integers)light >> 15) - ((127 - DOUBLINGS) << 8), FROM_LIGHT);
    return (Vector){from_light[step[0]], from_light[step[1]], from_light[step[2]]};
}

static inline float luma_of(Vector rgb) {
    return .2627f * rgb[0] + .678f * rgb[1] + .0593f * rgb[2];
}

static inline const uint16_t *row(const AVFrame *picture, int plane, int y) {
    return (const uint16_t *)(picture->data[plane] + (ptrdiff_t)y * picture->linesize[plane]);
}

// Both color components of one row, through their curves and the first matrix.
static void color_row(Vector *out, const AVFrame *in, int y) {
    const uint16_t *luma = row(in, 0, 2 * y), *b = row(in, 1, y), *r = row(in, 2, y);
    const int width = (in->width + 1) / 2;
    for (int x = 0; x < width; ++x) {
        const float s[3] = {FFMIN(luma[2 * x], 1023) / 1023.f, FFMIN(b[x], 1023) / 1023.f,
                            FFMIN(r[x], 1023) / 1023.f};
        out[x] = (reshape(setup.curves + 1, s, 1) - setup.offset[1]) * setup.cones[1] +
                 (reshape(setup.curves + 2, s, 2) - setup.offset[2]) * setup.cones[2];
    }
    out[width] = out[width - 1];
}

// Color sits on every other sample of every other row. Average the nearest
// ones in between.
static void convert(AVFrame *out, const AVFrame *in, Vector *upper, Vector *lower) {
    const int w = in->width, h = in->height;
    color_row(upper, in, 0);
    for (int y = 0; y < h; ++y) {
        const int half = y >> 1;
        if (y & 1) {
            if (y + 1 < h)
                color_row(lower, in, half + 1);
            else
                memcpy(lower, upper, sizeof(*upper) * (w / 2 + 2));
            for (int x = 0; x <= (w + 1) / 2; ++x)
                upper[x] = (upper[x] + lower[x]) * .5f;
        }
        const uint16_t *luma = row(in, 0, y);
        uint16_t *dst = (uint16_t *)(out->data[0] + (ptrdiff_t)y * out->linesize[0]);
        uint16_t *cb = (uint16_t *)(out->data[1] + (ptrdiff_t)half * out->linesize[1]);
        uint16_t *cr = (uint16_t *)(out->data[2] + (ptrdiff_t)half * out->linesize[2]);
        for (int x = 0; x < w; ++x) {
            const Vector color =
                x & 1 ? (upper[x >> 1] + upper[(x >> 1) + 1]) * .5f : upper[x >> 1];
            const Vector rgb = sample(setup.intensity[FFMIN(luma[x], 1023)], color);
            const float value = luma_of(rgb);
            // BT.2020 non-constant luminance in limited range.
            dst[x] = 64.5f + 876 * value;
            if (!((x | y) & 1)) {
                cb[x >> 1] = 512.5f + (rgb[2] - value) * (896 / 1.8814f);
                cr[x >> 1] = 512.5f + (rgb[0] - value) * (896 / 1.4746f);
            }
        }
        if (y & 1)
            FFSWAP(Vector *, upper, lower);
    }
}

// Return the picture itself unless it needs its metadata applied. NULL means
// memory ran out.
const AVFrame *dolby_vision(const AVFrame *in);
const AVFrame *dolby_vision(const AVFrame *in) {
    const AVFrameSideData *side = av_frame_get_side_data(in, AV_FRAME_DATA_DOVI_METADATA);
    if (!side || in->format != AV_PIX_FMT_YUV420P10LE)
        return in;
    const AVDOVIMetadata *data = (const AVDOVIMetadata *)side->data;
    // 2 names Dolby's own IPT space. A standard base picture says YCbCr.
    if (av_dovi_get_color(data)->signal_color_space != 2 ||
        av_dovi_get_header(data)->bl_bit_depth != 10 || !prepare(data))
        return in;
    if (!output && !(output = av_frame_alloc()))
        return NULL;
    const int width = in->width / 2 + 2;
    if (output->width != in->width || output->height != in->height) {
        av_frame_unref(output);
        av_freep(&lines);
        output->format = in->format;
        output->width = in->width;
        output->height = in->height;
        lines = av_malloc_array(width, 2 * sizeof(Vector));
        if (!lines || av_frame_get_buffer(output, 0) < 0) {
            av_frame_unref(output);
            return NULL;
        }
    }
    convert(output, in, lines, lines + width);
    output->colorspace = AVCOL_SPC_BT2020_NCL;
    output->color_primaries = AVCOL_PRI_BT2020;
    output->color_trc = AVCOL_TRC_SMPTE2084;
    output->color_range = AVCOL_RANGE_MPEG;
    return output;
}
