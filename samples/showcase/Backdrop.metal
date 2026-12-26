float3 motes(float2 uv, float s, float size, float speed) {
    float2 g = uv * size;
    g.y -= speed * s;
    g.x += .45 * sin(g.y * .83 + s * .84) + s * .27;
    float2 cell = floor(g);
    float seed = hash(cell);
    float2 f = fract(g) - .5;
    float rad = .021 + .083 * seed * seed;
    float dist = length(f) / rad;
    return mix(amber, mint, hash(cell + 5.) * .46) * (.3 + .25 * sin(s * 2. + seed * 25.)) *
           (.33 * gauss(dist) + .45 * (1. - smoothstep(.74, 1.3, dist))) * step(.78, seed);
}

// The character cameras pan across the coast with a shallow depth of field.
float4 seascape(float2 uv, float s) {
    bool memory = s < 7.5;
    bool solo = s >= 18.5 && s < 32.;
    bool lens = s >= 12. && s < 18.5;
    float pan = memory ? -.09 * (s - 4.5) : .15 * sin(.58 * s);
    if (lens)
        pan = .27 - .079 * (s - 12.);
    float3 view = normalize(float3(uv.x + .39 - pan, uv.y + .071 + .058 * cos(s * .72), -1.32));
    float3 eye = float3(0., 19.84, -3.);
    float t = s * storyRate;
    float3 col;
    if (view.y > -.02)
        col = environment(eye, view, t);
    else {
        view.y = min(-.006, view.y + .02);
        float3 water = eye - view * eye.y / view.y;
        float3 ripple = oceanWaves(water.xz, t, length(water));
        float3 reflected = reflect(view, normalize(float3(-ripple.y, 1., -ripple.z)));
        reflected.y = abs(reflected.y);
        col = .51 * environment(eye, reflected, t) + float3(.009, .046, .078);
        if (s >= 42.)
            col += .47 * tide(water.xz, t);
    }
    col = mix(col, float3(.38, .151, .087), .27 * gauss((view.y + .015) * 22.));
    if (solo)
        col *= float3(.34, .44, .75);
    if (memory)
        col = col * float3(1.2, 1., .86) + float3(.211, .092, .031);
    return float4(col, 1.);
}

float shafts(float2 uv, float s) {
    float x = uv.x + .52 * uv.y;
    float beams = terrain(float2(x * 6. + .15 * s, .33 * s));
    return pow(saturate(uv.y + .69), 2.) * beams * beams;
}

float4 deepWater(float2 uv, float s) {
    float3 water = mix(float3(.002, .019, .058), float3(.007, .163, .285),
                       smoothstep(-.32, .52, uv.y - uv.x * .19));
    water += float3(.075, .49, .53) * shafts(uv, s);
    return float4(water, .42);
}

float3 composite(float3 bg, float4 p, float2 uv, float s) {
    // Match the falloff of the virtual lens and scatter blue light through the water.
    float3 fg = p.rgb * (1.023 - .16 * dot(uv, uv));
    if (s >= 7.5 && s < 12.) {
        float2 q = uv * float2(2.6, 5.2) + float2(.32, -.21) * s;
        float caustic = gauss((terrain(q + .18 * terrain(q * 3. - .51 * s)) - .48) * 26.);
        float heat = smoothstep(.57, .98, p.r) * smoothstep(.105, .33, p.r - p.b);
        fg *= float3(.78, .97, 1.03) + caustic * float3(.012, .126, .146);
        fg = mix(fg, bg, .157 + .124 * smoothstep(7.5, 12., s));
        fg += float3(.031, .187, .21) * shafts(uv, s);
        fg = mix(fg, p.rgb * float3(1.19, 1., .69) + amber * .18, heat * .84);
        bg += .27 * motes(uv, s, 14., .84);
        fg += .19 * motes(uv + .57, s, 23., 1.4);
    }
    float3 col = mix(bg, fg, p.a);
    if ((s >= 2.5 && s < 7.5) || (s >= 12. && s < 24.) ||
        (s >= 28.5 && s < 31.) || (s >= 42. && s < 54.)) {
        float warm = gauss(length(uv - float2(-.76, .27)) * 1.81);
        col += float3(1., .6, .32) * warm * (s < 8. ? .125 : .067);
    }
    return col;
}
