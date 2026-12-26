#include <metal_stdlib>
using namespace metal;

struct View {
    uint width, height;
    float time;
};

// The choreography uses two units per bar. At 80 beats per minute a
// four-beat bar lasts three seconds. Keep shutter samples on the same clock.
constant float storyRate = 2. / 3.;

constant float3 amber = float3(1., .465, .135);
constant float3 mint = float3(.08, .96, .77);
constant float3 beacon = float3(0, 20, 0);
constant float3 moon = float3(.531, .315, -1.);
constant float2x2 turn = float2x2(float2(.8, .6), float2(-.6, .8));

float hash(float2 p) {
    float3 q = fract(float3(p.xyx) * float3(.1031, .103, .0973));
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

float noise(float2 p) {
    float2 i = floor(p), u = fract(p);
    u = u * u * (3. - 2. * u);
    return mix(mix(hash(i), hash(i + float2(1, 0)), u.x),
               mix(hash(i + float2(0, 1)), hash(i + 1.), u.x), u.y);
}

float terrain(float2 p) {
    float sum = 0., amp = .54;
    for (int i = 0; i < 6; i++) {
        sum += noise(p) * amp;
        p = turn * p * 2.08 + 5.4;
        amp *= .49;
    }
    return sum;
}

float gauss(float x) { return exp(-x * x); }
float pulse(float t) { return smoothstep(-.07, 0., t) * exp(-max(0., t) * 3.1); }
float call(float t) { return pulse(t) + pulse(t - .5) + pulse(t - 1.5); }

float stars(float2 uv, float scale, float t) {
    float2 id = floor(uv * scale);
    float seed = hash(id);
    float2 v = fract(uv * scale) - .2 - .6 * float2(hash(id + 40.), hash(id + 8.));
    float size = .012 + .04 * seed * seed;
    return step(.78, seed) * gauss(length(v) / size) * (.72 + .28 * sin(seed * 230. + t * 1.6));
}

// A banded planet, tilted rings and a small companion seen through atmospheric haze.
float3 planet(float3 col, float3 ray, float t) {
    float3 facing = normalize(moon);
    float3 right = normalize(cross(facing, float3(0, 1, 0)));
    float3 up = cross(right, facing);
    float2 q = float2(dot(ray, right), dot(ray, up)) / .205;
    if (dot(facing, ray) < .33)
        return col;
    q = float2(q.x * .943 + q.y * .333, q.y * .943 - q.x * .333);
    float r = length(q);
    float z = sqrt(max(0., 1. - r * r));
    float3 normal = float3(q, z);
    float illumination = dot(normal, normalize(float3(-.8, -.4, -.54)));
    float lit = smoothstep(-.08, .7, illumination);
    float rim = exp(-abs(1. - r) * 55.);
    float3 edge =
        mix(float3(.29, .48, .96), float3(1., .58, .32), smoothstep(-.55, .24, illumination));
    col += edge * (.23 * rim + .17 * exp(-abs(1. - r) * 6.));
    if (r < 1.) {
        float2 uv = float2(atan2(q.x, z) * .7 + t * .006, q.y - z * .16);
        uv.y += .063 * terrain(uv * 5.) + .014 * sin(uv.x * 9.) + .012 * terrain(uv * 25.);
        float stripe = terrain(uv * float2(3., 58.));
        float bands = .7 * terrain(uv * float2(1.7, 11.)) + .3 * stripe;
        float3 gas = mix(float3(.52, .12, .19), float3(1.25, 1.02, .68), bands);
        float3 shadow =
            mix(float3(.003, .005, .018), float3(.067, .044, .096), .62 - .32 * q.y + .15 * stripe);
        float lat = abs(q.y - z * .16);
        shadow *= .65 + .54 * stripe + .12 * sin(lat * 69.);
        col =
            shadow + gas * lit * (.73 + .27 * stripe) + edge * (.49 * rim + .26 * pow(1. - z, 2.));
    }
    float d = length(float2(q.x, q.y * 6.));
    if (d > 1.17 && d < 2.22 && (r > 1. || q.y < 0.)) {
        float stripe = .28 + .38 * noise(float2(d * 102., 2.)) + .28 * noise(float2(d * 23., 0.));
        float opacity = smoothstep(1.17, 1.48, d) * (1. - smoothstep(2.07, 2.22, d));
        opacity *= 1. - .94 * gauss((d - 1.84) * 44.) - .84 * gauss((d - 1.97) * 110.);
        float3 position = float3(q.x, q.y, -q.y * 5.916);
        float3 sun = normalize(float3(-.8, -.4, -.54));
        float occultation = length(position - sun * dot(position, sun));
        float light = dot(position, sun) > 0. ? 1. : smoothstep(.95, 1.04, occultation);
        col = mix(col, float3(.86, .61, .41) * stripe * (.116 + .81 * light), opacity * .92);
        col += float3(.23, .184, .12) * light * gauss((d - 2.067) * 150.);
    }
    float2 satellite = q - float2(-1.28, .56);
    float m = length(satellite);
    if (m < .108) {
        float2 loc = satellite / .108;
        float3 rock = float3(loc, sqrt(max(0., 1. - dot(loc, loc))));
        float light = dot(rock, normalize(float3(-.84, -.39, -.52)));
        float dust = terrain(loc * 4.);
        col =
            mix(float3(.024, .022, .051), float3(1.26, .604, .219), smoothstep(-.068, .6, light)) *
            (.48 + .92 * dust);
        col += float3(.11, .097, .18) * exp(-62. * (.108 - m));
    }
    return col;
}

// Atmosphere and cloud fields stay fixed in world space during the camera moves.
constant float3 sunVector = float3(.076, .049, -1.);
float3 sky(float3 ray, float t) {
    float y = max(ray.y, 0.);
    float2 uv = ray.xy / max(.35, -ray.z);
    float sun = length(ray - normalize(sunVector));
    float glow = exp(-sun * 4.3);
    float3 high = float3(.003, .011, .036);
    float3 horizon = mix(float3(.094, .112, .235), float3(2.42, .57, .125), exp(-sun * 2.7));
    float3 col = mix(high, float3(.018, .058, .158), exp(-y * 3.1));
    float veil = terrain(uv * 3.5);
    col += float3(.014, .036, .063) * gauss((veil - .65) * 6.) * smoothstep(.15, .55, y);
    col += (stars(uv, 36., t) + .64 * stars(uv + 2., 73., t)) * smoothstep(.15, .38, y) * .77;
    col = planet(col, ray, t);
    col = mix(col, horizon, exp(-y * 10.2));
    col += float3(1., .345, .087) * glow * (.21 + 1.96 * exp(-y * 9.));
    col += amber * (2.9 * gauss(sun * 25.) + 18. * (1. - smoothstep(.0145, .0155, sun)));

    // Two-sided auroral folds and fine rays of light above the clouds.
    if (t > 21.) {
        float a = atan2(ray.x, -ray.z);
        float u = a + .045 * t;
        float folds = terrain(float2(u * 5., t * .11));
        float ribbon =
            .33 + .079 * sin(5. * u) + .088 * sin(2.2 * a + t * .32) + .29 * (folds - .47);
        float h = y - ribbon;
        float streaks = terrain(float2(a * 183. + folds * 16. + t + h * 8., h * 3.));
        streaks *= .28 + 1.12 * noise(float2(a * 36. + t, folds));
        float3 curtain = mix(mint, float3(.24, .18, .98), smoothstep(.01, .20, h));
        col += curtain * smoothstep(21., 31., t) *
               (.062 + .47 * streaks * streaks + .076 * gauss(80. * h)) *
               exp(-abs(h) * select(72.f, 11.f, h > 0.)) * smoothstep(.08, .22, y);
    }

    // Sample a wind-advected layer and its optical depth toward the sun.
    float2 p = ray.xz / (y + .096) * float2(1.6, 1.3) + float2(2.7 - t * .008, 2.1);
    float warp = terrain(p * 1.8);
    p += .26 * float2(warp, noise(p * 2.));
    float cloud = terrain(p) + .095 * (terrain(p * 6.) - .5);
    float density = smoothstep(.502, .68, cloud) * smoothstep(.014, .14, y);
    float wisps = terrain(p * 15. + .65 * warp);
    density *= .74 + .26 * smoothstep(.18, .72, wisps);
    float shadow = terrain(p + float2(.004, -.074)) + .057 * (wisps - .5);
    float silver = exp(-max(0., shadow - .433) * 15.);
    float3 dark = float3(.021, .026, .067) + glow * float3(.32, .08, .019);
    float3 fringe = mix(float3(.36, .161, .163), float3(3.2, 1.08, .28), glow);
    float3 cloudColor = mix(dark, fringe, silver) + .12 * horizon * exp(-y * 5.);
    return mix(col, cloudColor, density * .92);
}

// The shoreline is tested before intersecting the sea, so each ridge and
// its reflection meet at the same distance from the camera.
float3 coast(float3 col, float3 ro, float3 ray, float limit) {
    if (ray.z > -.2 || ray.y > .395)
        return col;
    for (int k = 0; k < 5; k++) {
        float depth = 660. - k * 126.;
        float dist = (depth + ro.z) / (-ray.z);
        if (dist > limit)
            continue;
        float x = ro.x + dist * ray.x;
        float y = ro.y + dist * ray.y;
        float slope = 1. - .924 * gauss((x / depth - .09) * 2.65);
        float2 p = float2(x * .011, k * 13.8 + 6.);
        float elevation = terrain(p);
        float height = slope * depth * max(.006, elevation - .275) * .60;
        if (k > 0)
            height -= depth * (.027 + .014 * float(k)) * gauss((x / depth - .09) * 3.1);
        height += .011 * depth * (terrain(p * 6.) - .5);
        if (y > height + .001 * dist || height < 0.)
            continue;
        // Creases carry snow down the gullies and break the sunlit edges.
        float2 uv = float2(x + .19 * y, y * .59) * .103;
        float crack = terrain(uv);
        float ridgeLine = terrain(p + float2(.017, 0.)) - terrain(p - float2(.017, 0.));
        float2 rockUV = uv * float2(2.4, 1.5) + float2(.4, -.28) * crack;
        float detail = terrain(rockUV * float2(6.7, 4.2));
        float grain = terrain(rockUV) + (detail - .5) * .49;
        float strata = terrain(uv * float2(2., 11.) + .53 * grain);
        float gully = abs(grain - .54);
        float faces =
            saturate(.31 - sign(x) * 6. * ridgeLine + 2. * (crack - .5) + 3. * (grain - .5));
        float snow = smoothstep(.104, .178,
                                (y / depth) + .143 * (crack - .52) + .22 * (grain - .56) +
                                    .092 * (strata - .51));
        snow *= .26 + .74 * smoothstep(.26, .64, strata);
        float3 rock = float3(.005, .009, .023) + float3(.087, .054, .068) * faces * faces * crack;
        rock += snow * (.06 + faces * faces) * float3(.47, .323, .273) * (.16 + 1.22 * gully);
        float mist = 1. - exp(-dist * .00083 - (.24 + .14 * grain) * exp(-max(0., y) * .103));
        float3 air = mix(float3(.056, .076, .148), float3(1.67, .439, .139),
                         exp(-abs(x / depth - .08) * 6.));
        float3 ridge = mix(rock, air, mist);
        float fog = terrain(float2(x * .033, y * .165) + float(k));
        ridge += air * (.065 + .31 * fog) * gauss((y - 3. - 12. * fog) * .085);
        ridge += float3(.021, .027, .049) * exp(-abs(y) * .12);
        float lights = hash(floor(float2(x * 1.8, y * 2.)));
        if (y > .52 && y < 2.8 && lights > .969 && noise(float2(x * .04, k)) > .63)
            ridge += amber * (lights - .969) * 17.;
        col = mix(col, ridge, smoothstep(-.0008 * dist, .0008 * dist, height - y));
    }
    return col;
}

// Repeated features around a circular cross section. The return value is in metres.
float seam(float a, float r, float count) {
    return abs(fract(a * count / (2. * M_PI_F) + .5) - .5) * (2. * M_PI_F / count) * r;
}

float cylinder(float r, float y, float radius, float height) {
    return max(r - radius, abs(y) - height);
}

float tower(float3 p) {
    float r = length(p.xz), y = p.y;
    float d = cylinder(r, y - 10., 2.46 - .066 * y, 8.35);
    if (y < 16.6)
        return min(d, 17. - y);
    float a = atan2(p.x, p.z);
    // Flared masonry corbel, bronze flashing and cast-iron gallery.
    d = min(d, cylinder(r, y - 17.99, 1.71 + .93 * (y - 18.), .39) * .71);
    d = min(d, cylinder(r, y - 17.69, 1.54, .073));
    d = min(d, cylinder(r, y - 18.36, 2.29, .092));
    d = min(d, cylinder(r, y - 18.51, 2.4, .077));
    d = min(d, cylinder(r, y - 18.72, 1.58, .22));
    d = min(d, cylinder(r, y - 18.92, 1.61, .055));
    d = min(d, cylinder(r, y - 19.85, 1.43, 1.05));
    d = min(d, cylinder(r, y - 20.9, 1.69, .093));
    d = min(d, cylinder(r, y - 21.02, 2.04, .054));
    d = min(d, cylinder(r, y - 21.51, 2.02 - 1.91 * (y - 21.06), .46) * .46);
    d = min(d, cylinder(r, y - 22.06, .34, .23));
    d = min(d, cylinder(r, y - 22.25, .42, .04));
    d = min(d, cylinder(r, y - 22.42, .14, .15));
    d = min(d, cylinder(r, y - 23.19, .038, .72));
    d = min(d, length(p - float3(0, 23.91, 0)) - .103);
    if (y > 18.35 && y < 20.2) {
        float post = length(float2(r - 2.215, seam(a, r, 20.)));
        d = min(d, max(post - .034, abs(y - 19.08) - .51));
        d = min(d, max(post - .075, abs(y - 18.64) - .06));
        d = min(d, length(float2(r - 2.215, y - 19.59)) - .043);
        d = min(d, length(float2(r - 2.215, y - 19.09)) - .019);
    }
    return d;
}

// Stratified basalt. Fracture planes run down the sides into the wash.
float shoal(float3 p) {
    float2 q = p.xz + float2(.35, -.18) * p.y;
    float hill = length(float3(q.x * .74, p.y * 1.48, q.y)) - 6.62;
    // Nearest and second-nearest cells define the joint edges.
    float2 f = q * .56 + .18 * float2(noise(q * 1.35), noise(q * 1.11 + 3.));
    float near = 9., next = 9.;
    for (int i = -1; i <= 1; i++)
        for (int j = -1; j <= 1; j++) {
            float2 cell = floor(f) + float2(i, j);
            float2 v = cell + .19 + .62 * float2(hash(cell), hash(cell + 7.13)) - f;
            float d = dot(v, v);
            next = min(next, max(near, d));
            near = min(near, d);
        }
    float cut = sqrt(next) - sqrt(near);
    float ledge = abs(fract(p.y * .78 + q.x * .124 + noise(q * .6) * .16) - .5);
    float cleft = 1. - smoothstep(.0, .115, cut);
    return hill + (noise(q * .33) - .58) * 3.1 + (noise(q * .91) - .5) * 1.42 + .43 * cleft +
           .41 * ledge + .24 * noise(q * 3.1) + .72 * near;
}

float island(float3 p) {
    float d = tower(p);
    float bounds = max(p.y - 6.5, length(p.xz) - 14.);
    if (bounds > 1.)
        return min(d, bounds);
    return min(d, shoal(p) * .37);
}

float flash(float t) {
    return call(t - 2.) + call(t - 10.) + pulse(t - 18.) + pulse(t - 18.5) + call(t - 30.);
}

float3 axis(float t) {
    float a = t * .78 - 1.25;
    return float3(sin(a), -.022, cos(a));
}

// Trace through the lantern glazing to a smaller, rotating Fresnel drum.
float3 lantern(float3 p, float3 rd, float3 n, float t, float a) {
    float b = dot(p.xz, rd.xz), k = dot(rd.xz, rd.xz);
    float discriminant = b * b - k * (dot(p.xz, p.xz) - .95 * .95);
    float3 col = float3(.006, .011, .016);
    float height = p.y - 19.9;
    if (discriminant > 0.) {
        float3 drum = p + rd * ((-b - sqrt(discriminant)) / max(.001, k));
        float y = drum.y - 19.9;
        float angle = atan2(drum.x, drum.z) - (.78 * t - 1.25);
        float aperture = pow(saturate(cos(angle)), 22.);
        float ring = length(float2(y, (fract(angle / M_PI_F + .5) - .5) * 2.97));
        float groove = fract(abs(y) * 16.);
        float bullseye = 1. - smoothstep(.343, .35, ring);
        groove = mix(groove, fract(ring * 23.), bullseye);
        float prism = .29 + .56 * gauss((groove - .36) * 3.) + 1.3 * gauss((groove - .17) * 17.);
        float optic = gauss(y * 3.15) * (.29 + .92 * aperture) + .046;
        float housing = 1. - smoothstep(.69, .73, abs(y));
        float bars = smoothstep(.017, .041, seam(angle, .95, 8.));
        float rim = gauss((ring - .351) * 120.);
        float trim = 1. - .86 * gauss((abs(y) - .38) * 94.);
        col = amber *
              (.023 + housing * bars * optic * prism * (3.28 + flash(t) * 13.) * trim * (1. - rim));
        col += float3(1., .86, .51) * (.17 + aperture) * gauss(ring * 5.);
        col +=
            float3(.058, .118, .176) * (.32 + .68 * groove) * (.22 + .78 * cos(angle) * cos(angle));
        col += float3(1., .79, .44) * gauss(y * 7.) * aperture * bars * (6. + 10. * flash(t));
    }
    float paneAngle = round(a * 7. / M_PI_F - .5) * M_PI_F / 7. + M_PI_F / 14.;
    float3 paneNormal = float3(sin(paneAngle), 0., cos(paneAngle));
    float3 refl = reflect(rd, paneNormal);
    float edge = pow(1. - saturate(dot(-rd, n)), 3.);
    float3 glass = mix(float3(.047, .094, .17), float3(.86, .34, .13), gauss(refl.y * 6.));
    float grime = terrain(float2(a * 26., p.y * 6.));
    col += glass * (.107 + .35 * edge) * (.56 + .9 * grime);
    col += float3(.32, .43, .65) * gauss((refl.y - .17 + grime * .032) * 37.) * .29;
    float bar = min(seam(a, 1.43, 14.) - .029, abs(abs(height) - .57) - .013);
    float brace = abs(fract(a * 14. / (2. * M_PI_F) + height * 1.57) - .5);
    bar = min(bar, .64 * brace - .005);
    float3 iron = float3(.006, .011, .017) + amber * (.007 + .143 * gauss((bar + .005) * 195.));
    return mix(iron, col, smoothstep(-.003, .003, bar));
}

float3 stone(float3 p, float dist, float t, float3 rd) {
    float e = clamp(dist * .00044, .0025, .066);
    float3 x = float3(e, 0., 0.);
    float3 n = normalize(float3(island(p + x.xyy) - island(p - x.xyy),
                                island(p + x.yxy) - island(p - x.yxy),
                                island(p + x.yyx) - island(p - x.yyx)) +
                         .00001);
    float a = atan2(p.x, p.z), y = p.y, r = length(p.xz);
    float3 base, emission = 0.;
    float2 uv = float2(a * 1.59, y);
    float patina = terrain(uv * float2(6., 1.4));
    float grit = noise(uv * 80.);
    float metal;
    if (y < 6.45 && r > 2.52 - .066 * y) {
        float2 q = p.xz + float2(.28, 1.64) * y;
        float grain = terrain(q * 2.7);
        float strata = abs(fract(.85 * y + .085 * q.x + .46 * grain) - .5);
        float lichen = smoothstep(.45, .83, n.y + grain * .42 - .24) * smoothstep(1., 3., y);
        base = mix(float3(.041, .045, .057), float3(.16, .149, .079), lichen);
        base *= (.24 + grain * 1.33) * (.63 + .45 * smoothstep(.01, .06, strata));
        metal = .15 + .59 * exp(-y * .75);
        n = normalize(n + .52 * (float3(grain, noise(q * 6.), noise(q * 3.)) - .5));
    } else if (y < 17.62) {
        float stripe = step(.51, fract((y + 1.7) / 5.5));
        float mortar =
            min(abs(fract(4. * y) - .5), abs(fract(20. * a / M_PI_F + .5 * floor(4. * y)) - .5));
        float wear = smoothstep(.23, .71, patina * .84 + grit * .16);
        float rust = terrain(uv * float2(25., 1.4) + 4.);
        float stain = 1. - smoothstep(.24, .51, rust);
        base = mix(float3(.84, .79, .69), float3(.025, .097, .316), stripe);
        base *= (1. - .38 * stain) * (.61 + .31 * wear + .17 * grit) *
                (.81 + .19 * smoothstep(.01, .073, mortar));
        base *= 1. - .64 * exp(-max(0., 17.65 - y) * 2.1);
        float u = seam(a, r, 4.), v = fract(y / 3.) * 3. - 1.5;
        float frame = max(u - .255, max(abs(v) - .456, length(float2(u, max(0., v - .24))) - .26));
        base += amber * .092 * gauss(max(frame, 0.) * 4.5);
        if (frame < .104) {
            base = float3(.33, .26, .18) * (.52 + grit * .48);
            if (frame < .036)
                base = float3(.018, .021, .028);
            float mullion = min(u, abs(v + .07));
            emission = amber * (.53 + .22 * cos(y * 3.) + .28 * grit) *
                       smoothstep(.013, .032, mullion) * (1. - smoothstep(-.04, -.015, frame));
        }
        metal = .035;
    } else {
        metal = .83;
        if (y > 18.969 && y < 20.81 && r < 1.53)
            return lantern(p, rd, n, t, a);
        float copper = smoothstep(.2, .8, patina);
        base = mix(float3(.172, .069, .032), float3(.044, .16, .154), copper);
        if (y > 21.07 && y < 21.97) {
            float rib = seam(a, r, 28.);
            base *= .46 + .47 * grit + .29 * noise(float2(a * 48., y * 9.));
            n = normalize(n + float3(cos(a), 0., -sin(a)) * .32 * gauss(rib * 39.));
            base *= 1. - .6 * gauss(rib * 91.);
        } else {
            base *= .42 + .41 * grit;
            float rivet = length(float2(seam(a, r, 58.), fract(y * 5.) * .2 - .1));
            if (r < 2.1 && r > 1.3 && y > 18.49)
                base += .074 * gauss(rivet * 81.);
        }
        if (y > 23.84)
            emission = float3(3., .035, .007) * pulse(fmod(t + .05, 2.));
    }
    float3 sun = normalize(float3(.076, .052, -1.));
    float paneAngle = round(a * 7. / M_PI_F - .5) * M_PI_F / 7. + M_PI_F / 14.;
    float3 paneNormal = float3(sin(paneAngle), 0., cos(paneAngle));
    float3 refl = reflect(rd, paneNormal);
    float edge = pow(1. - saturate(dot(-rd, n)), 4.);
    float3 skyLight =
        float3(.102, .147, .283) * (.82 + .53 * n.y) + float3(.26, .105, .044) * saturate(n.x);
    float3 direct = amber * 2.6 * saturate(dot(sun, n));
    float ao = clamp(island(p + .29 * n) / .235, .29, 1.);
    if (y < 6. && dot(n, sun) > 0.) {
        float shadow = 1.;
        for (int i = 1; i <= 5; i++) {
            float d = .29 * float(i * i);
            shadow = min(shadow, saturate(6. * island(p + .066 * n + sun * d) / d));
        }
        direct *= .14 + .86 * shadow;
    }
    if (y > 18.56 && y < 18.62 && r > 1.51) {
        float shadow = seam(atan2(p.x - .02, p.z + .22), r, 20.);
        ao *= .38 + .62 * smoothstep(.017, .068, shadow);
        base *= .54 + .46 * grit;
    }
    float3 outColor = base * (skyLight + direct) * ao;
    outColor += metal * (.18 + .82 * edge) *
                (float3(.059, .09, .19) * saturate(refl.y + .45) +
                 amber * (.36 * gauss(refl.y * 8.) + 2.7 * pow(saturate(dot(refl, sun)), 80.)));
    float3 toLens = beacon - p;
    float lens = saturate(dot(n, normalize(toLens)));
    outColor += amber * (.26 + flash(t) * .41) * (lens + .1 * edge) * exp(-abs(y - 19.9) * .95);
    return outColor + emission;
}

// Intersect the island's bounding cylinder first so open sky and sea are cheap.
float landHit(float3 ro, float3 ray, float begin, float end) {
    float a = max(.00001, dot(ray.xz, ray.xz)), b = dot(ray.xz, ro.xz);
    float det = b * b - a * (dot(ro.xz, ro.xz) - 225.);
    if (det < 0.)
        return end;
    float t = max(begin, (-b - sqrt(det)) / a);
    float limit = min(end, (-b + sqrt(det)) / a);
    for (int i = 0; i < 92 && t < limit; i++) {
        float3 p = ro + t * ray;
        if (p.y > 24.4 && ray.y > 0.)
            break;
        if (p.y < 0. && ray.y < 0.)
            break;
        // Keep the virtual lighthouse in reflections only. The direct view is a Blender pass.
        float d = island(p);
#ifndef COVER
        if (begin == 0. && p.y > 3.64) {
            float bounds = max(p.y - 6.5, length(p.xz) - 14.);
            d = bounds > 1. ? bounds : shoal(p) * .37;
        }
#endif
        if (d < max(.002, t * .00034))
            return t;
        t += d * .85;
    }
    return end;
}

// Each deep-water component travels at its own phase velocity. Analytic slopes
// avoid differencing adjacent samples as the camera moves across the waves.
float3 oceanWaves(float2 p, float t, float dist) {
    float3 result = 0.;
    float2 direction = float2(.61, .7924);
    float k = .73, amplitude = .062;
    for (int i = 0; i < 14; i++) {
        float phase = k * dot(direction, p) - sqrt(9.81 * k) * t + float(i) * 17.31;
        float w = amplitude * exp(-.00051 * dist * k);
        float s = sin(phase);
        result.x += w * (s + .09 * s * s);
        result.yz += direction * (w * k * cos(phase) * (1. + .18 * s));
        direction = turn * direction;
        if (i % 3 == 0)
            direction = direction.yx * float2(-1., 1.);
        k *= 1.477;
        amplitude *= .617;
    }
    return result;
}

// The reply sweeps along the horizon, then becomes a wave in the overhead shot.
float3 reply(float3 ray, float t) {
    float2 uv = ray.xy / max(.35, -ray.z);
    float3 light = 0.;
    if (t >= 20. && t < 24.) {
        float u = t - 21.;
        float x = .516 - .105 * u - .0595 * u * u;
        float path = .516 - uv.x;
        float y = .238 + path * .51 + .126 * sin(path * 6.);
        float2 delta = uv - float2(x, .238 + (.516 - x) * .51 + .126 * sin((.516 - x) * 6.));
        float a = smoothstep(-.012, .012, u);
        float behind = max(0., uv.x - x);
        float core = length(delta);
        light +=
            mint * a *
            (.19 / (1. + 120. * core * core) + 3. * gauss(core * 101.) + .51 * gauss(core * 24.));
        light += float3(.7, 1., 1.) * a * gauss(delta.y * 780.) * gauss(delta.x * 9.);
        for (int i = 0; i < 5; i++) {
            float s = float(i);
            float offset = sin(path * (22. + s * 2.) - u * 3. + s * 3.) * .087 * behind;
            float w = .0016 + .005 * behind;
            light += mix(mint, float3(.34, .44, 1.), s * .22) * gauss((uv.y - y - offset) / w) *
                     smoothstep(-.008, .02, uv.x - x) * exp(-behind * 6.) * a *
                     smoothstep(-.001, .034, path);
        }
    }
    if (t >= 32.) {
        for (int i = 0; i < 24; i++) {
            float seed = hash(float2(i, 40));
            float u = (t - 31. - 6. * seed);
            float2 tail = float2(.48, -.17);
            float2 from = float2(hash(float2(i, 2)) - .38, .34 + .43 * hash(float2(i, 3)));
            float2 v = uv - from - tail * u;
            float along = dot(v, normalize(tail));
            float across = dot(v, normalize(float2(tail.y, -tail.x)));
            float fade = smoothstep(0., .26, u) * (1. - smoothstep(.59, 1.29, u));
            light += mix(mint, float3(1., .72, .51), seed) * fade *
                     (gauss(across * 1180.) * exp(-abs(along) * 14.) * step(along, 0.) +
                      1.6 * gauss(length(v) * 310.));
        }
    }
    return light;
}

float3 tide(float2 pos, float t) {
    float r = length(pos);
    float angle = atan2(pos.y, pos.x);
    float swell = noise(pos * .46 + t * .68);
    float phase = r + .56 * sin(angle * 7. + t) + .31 * sin(angle * 13. - t * .7) + swell * .85;
    float3 c = 0.;
    for (int i = 0; i < 9; i++) {
        float age = t - 23.94 - float(i);
        float d = phase - 7.8 - age * 9.2;
        float strength = smoothstep(0., .42, age) * exp(-max(0., age) * .26);
        float3 hue = mix(mint, float3(.14, .43, 1.), .5 + .5 * sin(angle * 3. + i));
        c += hue * strength *
             (.96 * gauss(d / .24) + .42 * gauss(d / 1.26) + .16 * gauss((d + 2.) / .14));
    }
    float2 p = pos * 2.;
    float spark = hash(floor(p));
    float glow = gauss(length(fract(p) - .5) * 7.);
    c *= .64 + .81 * swell + step(.71, spark) * glow * 6.;
    return c;
}

// Estimate the optical path through the beam at the closest approach to
// its centreline. Limit scattering to the visible segment in front of land.
float3 beamLight(float3 ro, float3 ray, float limit, float t) {
    float3 delta = beacon - ro;
    float3 dir = axis(t);
    float cosine = dot(ray, dir);
    float perpendicular = max(.003, 1. - cosine * cosine);
    float s = (dot(delta, ray) * cosine - dot(delta, dir)) / perpendicular;
    float depth = dot(delta + s * dir, ray);
    float radial = length(depth * ray - delta - s * dir);
    float width = .34 + max(0., s) * .047;
    float scatter = gauss(radial / width) * smoothstep(.2, 2., s) * exp(-max(0., s) * .015) *
                    smoothstep(.1, 2., depth) * (1. - smoothstep(limit, limit + 1., depth));
    float power = flash(t);
    float3 col = amber * scatter * (.103 + .22 * power) * rsqrt(perpendicular + .08);
    float3 focus = normalize(delta);
    float range = length(delta);
    float shine = pow(saturate(-dot(focus, dir)), 32.);
    float halo = .059 + power * .20 + shine * .23;
    // The lens halo is an optical effect and crosses the silhouette of the railings.
    if (limit > range - 6.) {
        float r = length(ray - focus) * range;
        col += amber * halo * (.071 * gauss(r * .48) + .09 * gauss(r * .16));
        col += amber * (.025 + .26 * shine + .075 * power) * gauss((ray.y - focus.y) * 480.) *
               (1. - smoothstep(.3, .59, abs(focus.y))) * gauss((ray.x - focus.x) * 4.);
    }
    return col;
}

float3 environment(float3 ro, float3 ray, float t) {
    float3 col = sky(ray, t) + reply(ray, t);
    return coast(col, ro, ray, 10000.);
}

float3 scene(float3 ro, float3 ray, float t, thread float &defocus) {
    float ocean = ray.y < -.00001 ? -ro.y / ray.y : 10000.;
    float hit = landHit(ro, ray, 0., min(ocean, 1000.));
    defocus = (t >= 8. && t < 16.) ? .975 * smoothstep(11., 45., hit) : 0.;
    float3 col;
    if (hit < min(1000., ocean)) {
        col = stone(ro + ray * hit, hit, t, ray);
    } else if (ocean < 1100.) {
        float2 pos = ro.xz + ray.xz * ocean;
        float3 waves = oceanWaves(pos, t, ocean);
        // Correct the intersection once for the swell near the camera.
        ocean += waves.x / min(-.17, ray.y);
        float3 point = ro + ocean * ray;
        pos = point.xz;
        waves = oceanWaves(pos, t, ocean);
        float3 normal = normalize(float3(-waves.y, 1., -waves.z));
        float3 reflected = reflect(ray, normal);
        reflected.y = abs(reflected.y);
        float dist = landHit(point, reflected, .025, 1000.);
        float3 reflection = dist < 1000.
                                ? stone(point + dist * reflected, dist + ocean, t, reflected)
                                : environment(point, reflected, t);
        reflection += beamLight(point, reflected, dist, t);
        float f = 1. - saturate(-dot(ray, normal));
        float fresnel = .022 + .978 * f * f * f * f * f;
        float radius = length(pos);
        float depth = smoothstep(4., 16., radius + 3. * waves.x);
        float3 sea = mix(float3(.014, .103, .119), float3(.004, .023, .052), depth);
        sea *= .74 + 1.12 * waves.x + .63 * waves.z + .29 * noise(pos * .5);
        float blur = smoothstep(90., 490., ocean);
        reflection = mix(reflection, float3(.082, .107, .194), .48 * blur);
        col = sea + reflection * (.072 + .79 * fresnel);
        float glint = length(reflected - normalize(sunVector));
        col +=
            float3(1., .51, .18) * fresnel * (1.9 * gauss(glint * 22.) + .33 * gauss(glint * 6.));
        if (radius < 15.) {
            float shore = abs(shoal(float3(pos.x, 0., pos.y)) + .23 + .38 * sin(t * 2.7 + radius));
            float froth = terrain(pos * 1.76 + waves.x * 1.9 + t * .12);
            float foam = gauss(shore * .7) * smoothstep(.36, .72, froth);
            col += float3(.29, .375, .421) * foam;
        }
        if (t > 23.94)
            col += tide(pos + waves.yz * 2., t) * (.59 + waves.z * 1.1);
        col = coast(col, ro, ray, ocean);
    } else {
        col = environment(ro, ray, t);
    }
    float visibility = min(hit, ocean);
    float air = 1. - exp(-.0014 * min(visibility, 900.));
    col = mix(col, float3(.07, .091, .149), air * (1. - smoothstep(80., 160., visibility)));
    // Let the returning signal illuminate the lens across the cut to the ocean.
    float echo = gauss((t - 24.04) * 4.8);
    if (echo > .001) {
        float angle = length(ray - normalize(beacon - ro));
        col += echo * mint * (.49 * gauss(angle * 22.) + .053 * gauss(angle * 6.));
    }
    return col + beamLight(ro, ray, visibility, t);
}

#include "Backdrop.metal"

// Cut on frame boundaries. Shutter samples are wholly inside each frame.
float4 shoot(float2 uv, float t) {
    float s = t / storyRate;
    if (s >= 7.5 && s < 12.)
        return deepWater(uv, s);
    if ((s >= 2.5 && s < 7.5) || (s >= 12. && s < 24.) || (s >= 28.5 && s < 31.) ||
        (s >= 42. && s < 54.))
        return seascape(uv, s);
    float3 ro = float3(3.6 + t * .67, 5.8 + t * .32, 57. - t * 1.13);
    float3 target = float3(14., 13.35, 0.);
    float zoom = 1.22;
    if (t >= 16.) {
        float u = t - 16.;
        ro = float3(-5. + 1.96 * u, 1.86 + .25 * cos(u * .97), 48. - u * 1.85);
        target = ro + float3(.32 - .031 * u, .196 + .13 * smoothstep(3., 7., u), -1.);
        zoom = .91 + .094 * smoothstep(3., 7.7, u);
    }
    if (t >= 24.) {
        float a = (t - 24.) * .21 - .76;
        ro = float3(25. * sin(a), 36. + (t - 24.) * 3.9, 25. * cos(a));
        target = float3(0., 10., 0.);
        zoom = .95;
    }
    if (t >= 32.) {
        float u = t - 32.;
        ro = float3(1. + .82 * u, 6. + 1.8 * u, 43. + 4. * u);
        target = float3(12. + u * 1.4, 11.93 + u * 1.82, 0.);
        zoom = 1.18;
    }
    float3 front = normalize(target - ro);
    float3 right = normalize(cross(front, float3(0, 1, 0)));
    float3 up = cross(right, front);
    float3 ray = normalize(front * zoom + uv.x * right + uv.y * up);
    float defocus;
    float3 col = scene(ro, ray, t, defocus);
    return float4(col, defocus);
}

float stroke(float2 p, float2 a, float2 b) {
    float2 v = b - a;
    return length(p - a - v * saturate(dot(p - a, v) / dot(v, v)));
}

// Single-line lettering for the closing title. No font files are needed.
float letter(int i, float2 p) {
    float2 tl = float2(-.34, .5), tr = float2(.34, .5), bl = -tr, br = -tl;
    float sides = stroke(float2(abs(p.x), p.y), br, tr);
    switch (i) {
    case 0:
    case 9:
        return min(sides, stroke(p, tl, br));
    case 1:
    case 7:
        return stroke(p, float2(0, -.5), float2(0, .5));
    case 2:
    case 8: {
        float arc = abs(length(p) - .5);
        if (p.x > 0. && p.y > 0. && p.y < p.x)
            arc = length(p - .35355);
        return min(arc, stroke(p, float2(.055, 0), float2(.5, 0)));
    }
    case 3:
        return min(sides, stroke(p, float2(-.34, 0), float2(.34, 0)));
    case 4:
        return min(stroke(p, tl, tr), stroke(p, float2(0, -.5), float2(0, .5)));
    case 6: {
        if (p.y < 0.)
            p = -p;
        float2 q = p - float2(0., .25);
        float arc = abs(length(q) - .25);
        return q.x > 0. && q.y < .46 * q.x ? min(length(q - float2(.225, .109)), length(p)) : arc;
    }
    case 10:
        return min(stroke(float2(abs(p.x), p.y), float2(0, .5), float2(.378, -.5)),
                   stroke(p, float2(-.228, -.11), float2(.228, -.11)));
    case 11:
        return min(stroke(p, tl, bl), stroke(p, bl, br));
    default:
        return 10.;
    }
}

float3 ending(float3 col, float2 uv, float t) {
    float f = smoothstep(36., 36.82, t);
    float2 p = (uv - float2(0., .186)) / .087;
    float spacing = 1.18 + .026 * (t - 36.);
    int index = int(floor(p.x / spacing + 6.));
    float d = letter(index, float2(p.x - (float(index) - 5.5) * spacing, p.y));
    col = mix(col, float3(.009, .021, .051), f * (.47 + .29 * smoothstep(-.1, .19, uv.y)));
    float intensity = smoothstep(36.13, 36.91, t) * (1. - smoothstep(39.1, 39.96, t));
    float3 type = mix(float3(1., .863, .678), float3(.782, 1., .99), smoothstep(.0, .26, uv.y));
    col += type * intensity * (1. - smoothstep(.028, .043, d) + .11 * gauss(d * 8.));
    // The last phrase draws three points of light under the title, one to each note.
    for (int i = 0; i < 3; i++) {
        float2 v = uv - float2(.059 * (i - 1), .072 + (i == 1 ? .019 : 0.));
        float age = t - 36. - (i == 2 ? 1.5 : float(i) * .5);
        float3 hue = i == 2 ? mint : float3(1., .68, .288);
        float star = length(v) * 1.55;
        float light = 1. - smoothstep(.012, .016, star);
        col += hue * smoothstep(.0, .13, age) *
               (light + (.21 + 1.14 * pulse(age)) * gauss(length(v) * 54.));
    }
    return col * (1. - smoothstep(38.85, 40., t));
}

#ifdef COVER
#include "Cover.metal"
#endif

kernel void expose(texture2d<half, access::write> negative [[texture(0)]],
                   constant View &v [[buffer(1)]], uint2 id [[thread_position_in_grid]]) {
    float2 pixel = float2(1., -1.) / float(v.height);
    float2 uv = (float2(id) + .5 - .5 * float2(v.width, v.height)) * pixel;
    // Rotate the sampling pattern around the pixel centre over a 180° shutter.
    float2 jitter = float2(.375, .125);
    float4 col = 0.;
    for (int i = 0; i < 4; i++) {
#ifdef COVER
        col += cover(uv + jitter * pixel);
#else
        col += shoot(uv + jitter * pixel, (v.time + (float(i) + .5) / 192.) * storyRate);
#endif
        jitter = float2(-jitter.y, jitter.x);
    }
    negative.write(half4(max(0., col * .25)), id);
}

// Filter the linear exposure before the display transform. The alpha channel
// stores defocus for the close tracking shot, independent of subject brightness.
kernel void develop(device uchar4 *pixels [[buffer(0)]], constant View &v [[buffer(1)]],
                    texture2d<float, access::sample> negative [[texture(0)]],
                    texture2d<float, access::sample> foreground [[texture(1)]],
                    uint2 id [[thread_position_in_grid]]) {
    constexpr sampler lens(coord::normalized, address::clamp_to_edge, filter::linear,
                           mip_filter::linear);
    float2 st = (float2(id) + .5) / float2(v.width, v.height);
    float2 uv =
        (float2(id) + .5 - .5 * float2(v.width, v.height)) * float2(1., -1.) / float(v.height);
    float4 source = negative.sample(lens, st, level(0.));
    float size = log2(float(v.height) / 1080.);
    float3 col = source.rgb;
    if (source.a > .001) {
        float2 offset = float2(.0031, .0013) * float2(float(v.height) / v.width, 1.);
        float3 blurred = 0.;
        for (int i = 0; i < 6; i++) {
            blurred += negative.sample(lens, st + offset, level(2.42 + size)).rgb;
            offset =
                float2(.5 * offset.x - .8660254 * offset.y, .8660254 * offset.x + .5 * offset.y);
        }
        col = mix(col, blurred / 6., source.a);
    }
    float3 scatter = 0.;
    for (int i = 0; i < 5; i++) {
        float lod = 2.3 + size + float(i) * 1.23;
        float3 patch = negative.sample(lens, st, level(lod)).rgb;
        scatter += max(0., patch - .19) * (.066 - .006 * float(i));
    }
    col += scatter * float3(1., .943, .89);
    col *= 1.08 * (1. - .33 * dot(uv, uv));
    // Preserve some colour in the shoulder and hold the black point in deep water.
    col = max(0., col - .002);
    col = (col * (2.51 * col + .03)) / (col * (2.43 * col + .59) + .14);
    col = pow(col, float3(.50, .493, .479));
    float4 plate = foreground.read(id);
    col = composite(col, plate, uv, v.time);
    // Warm diffusion from the lantern and transmitted light on the edge of down.
    float4 nearGlow = foreground.sample(lens, st, level(1.7 + size));
    float4 farGlow = foreground.sample(lens, st, level(4.6 + size));
    float3 halation = max(float3(0.), nearGlow.rgb - .716) * nearGlow.a * .125
                    + max(float3(0.), farGlow.rgb - .575) * farGlow.a * .093;
    col += halation * float3(1., .87, .69) * (1. - .67 * col);
    float edgeLight = (1. - nearGlow.a) * plate.a * smoothstep(.3,1.,source.r);
    col += .067 * edgeLight * float3(1.,.75,.48);
    // A soft toe in the shadows, preserving the rich blue of the plumage.
    col = col * (1.042 - .041 * col) - .012 * smoothstep(.0,.13,col);

#ifdef COVER
    col = coverType(col, uv);
#else
    if (v.time >= 54.)
        col = ending(col, uv, v.time * storyRate);
#endif
#ifdef WIDE_TEN
    uint3 code = uint3(saturate(col + .0013 * (hash(float2(id)) - .5)) * 1023. + .5);
    uint packed = (code.r << 20) | (code.g << 10) | code.b;
    pixels[id.y * v.width + id.x] = as_type<uchar4>(packed);
#else
    col += .005 * (hash(float2(id)) - .5);
    pixels[id.y * v.width + id.x] = uchar4(uchar3(saturate(col) * 255. + .5), 255);
#endif
}
