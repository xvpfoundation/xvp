// Alternate still camera. The two birds and the island use different focal lengths
// so the lighthouse reads clearly even at thumbnail size.
float4 cover(float2 uv) {
    float focus;
    float3 o = float3(5., 11., 75.);
    float3 d = normalize(float3(uv.x + .342, uv.y + .231, -1.16));
    float3 col = scene(o, d, 36.16, focus);
    col *= mix(float3(.79, .88, 1.), float3(.14, .16, .29),
               smoothstep(-.11, .16, uv.y) * (1. - smoothstep(-.25, .04, uv.x)));
    return float4(col, .27);
}

float3 coverType(float3 col, float2 uv) {
    float2 q = uv - float2(-.48, .236);
    bool top = q.y > 0.;
    float scale = top ? .101 : .087;
    float spacing = top ? 1.19 : 1.13;
    float2 p = (q - float2(0., top ? .061 : -.076)) / scale;
    float offset = top ? 2. : 2.5;
    float slot = floor(p.x / spacing + offset + .5);
    float dist = letter(int(slot) + (top ? 0 : 6), p - float2((slot - offset) * spacing, 0.));
    if (slot >= 0. && slot < (top ? 5. : 6.)) {
        float3 tint = top ? float3(1., .945, .862) : float3(.696, .996, .966);
        col = mix(col, tint, 1. - smoothstep(.032, .042, dist));
        col += .13 * tint * gauss(dist * 7.);
    }
    for (int i = 0; i < 3; i++) {
        float2 star = uv - float2(-.48 + .069 * (i - 1), .397 + (i == 1 ? .024 : 0.));
        float r = length(star) * 1.6;
        col += (i == 2 ? mint : float3(1., .718, .393)) *
               (1. - smoothstep(.017, .02, r) + .31 * gauss(length(star) * 51.));
    }
    return col;
}
