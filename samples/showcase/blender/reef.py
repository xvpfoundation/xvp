# Geometry in three depth planes. Foreground algae sway in the same current as the air.
from mathutils import noise as field

S.eevee.use_raytracing = True
S.eevee.fast_gi_method = "AMBIENT_OCCLUSION_ONLY"
S.eevee.fast_gi_distance = 0.706
S.eevee.taa_render_samples = 5
for m in cedar + [wood]:
    weather(m, 0.66, 6.0, (3.0, 0.46, 0.63), 2.1)
for m in roof + [trim, teal]:
    weather(m, 0.68, 5.1)
for m in (brass, gold):
    weather(m, 0.47, 15.2)
shellmat = material("Shell pink", "ffd5b5", 0.34)
rust = material("Oyster", "934050", 0.66)
corals = [
    material("Branching coral", c, 0.57, 0.0, 83, 0, 0.142)
    for c in ("f86649", "ffa955", "ef4c60")
]
tubes = material("Sponges", "e58b43", 0.64, 0.0, 84, 0, 0.114)
linen = material("Salt linen", "fff1b7", 0.73)
boatpaint = material("Old varnish", "b73327", 0.34, 0, 66)
blueglass = material("Lagoon", "55faef", 0.23, 0.04, 0, 0, 0.672)
bubble = material("Air", "8af0fa", 0.21, 0.38, 0, 0, 1.56)
floor_mat = paint("Sand and silt", 0.94, 0, 151)


def seabed(x, y):
    r = x * x + y * y
    wave = 0.037 * sin(11 * y + sin(2.6 * x) + 0.67 * sin(x * 3 - y * 2))
    return (
        -0.048
        + wave
        + 0.036 * sin(x * 5 + 0.42 * y)
        + 0.037 * cos(y * 5)
        - 0.027 * r
        + 0.163 * ease(r, 6.0, 21.0)
    )


def sand_color(u, v, p):
    x, y, z = p
    shade = field.noise((x * 0.92, y * 0.81, 2.1))
    value = (
        0.63
        + 0.38 * sin(11 * y + sin(2.6 * x) + 0.67 * sin(x * 3 - y * 2))
        + 0.32 * shade
    )
    return tint(blend(rgb("23555e"), rgb("84bca2"), 0.45 + 0.48 * shade), value)


def sand_point(u, v):
    x = (u - 0.5) * 18
    y = (v - 0.5) * 14
    return (x, y, seabed(x, y))


surface("Ripples", sand_point, 192, 226, floor_mat, None, pattern=sand_color)
# A little model sailboat remains on the sill.
collection("Sill")
toy = obj("Keepsake", None, (-0.517, -0.316, 0.967), house, (0, -0.071, 0.223))
lathe(
    "Keel",
    (0, 0, 0),
    [(0, 0.138, 0.047), (0.043, 0.194, 0.081), (0.106, 0.237, 0.094)],
    boatpaint,
    toy,
)
lathe("Gunwale", (0, 0, 0.103), [(0, 0.237, 0.094), (0.018, 0.231, 0.094)], linen, toy)
cyl("Mast", (0.016, 0, 0.249), 0.009, 0.357, brass, toy)
for i in [-1, 1]:

    def sail(u, v):
        h = 0.265 if i < 0 else 0.222
        return (
            0.016 + i * (0.016 + 0.157 * u * (1 - v)),
            -0.034 * sin(pi * u) * (1 - v),
            0.14 + 0.035 * u * (1 - v) + v * h,
        )

    panel = surface("Sail", sail, 16, 12, linen if i < 0 else teal, toy)
    panel.modifiers.new("Thickness", "SOLIDIFY").thickness = 0.004
line(
    "Pennant",
    [(0.016, 0, 0.415, 1.0), (0.06, 0.018, 0.411, 0.7), (0.123, 0.023, 0.436, 0.02)],
    0.018,
    boatpaint,
    toy,
)
for i in range(63):
    x = rng(-0.891, 0.93)
    if -0.755 < x < -0.217:
        continue
    z = 0.944 + rng(0.0, 0.012)
    r = rng(0.012, 0.036)
    ball(
        "Shell",
        (x, rng(-0.393, -0.228), z),
        (r, r * 0.87, r * 0.556),
        random.choice([shellmat, roof[0], brass]),
        house,
        n=10,
    )
for j in range(22):
    a = rng(-0.38, tau)
    r = rng(0.012, 0.045)
    loc = (0.814 * cos(a), -0.248, 1.721 + 0.815 * sin(a))
    cyl("Limpet", loc, r, 0.071, shellmat, house, facing, n=10)
    cyl("Opening", (loc[0], -0.285, loc[2]), 0.57 * r, 0.004, iron, house, facing, n=10)
for x in [-1.382, -0.924, 0.924, 1.382]:
    for z in [1.209, 2.208]:
        box("Hinge", (x, -0.241, z), (0.132, 0.065, 0.076), iron, house)
        cyl("Pin", (x, -0.273, z), 0.023, 0.022, gold, house, facing, n=12)
# Rocks have broken outlines and pockets of encrusting growth.
collection("Reef")
for j in range(152):
    a = j * 2.3999
    r = rng(1.59, 6.41)
    x, y = r * cos(a), r * sin(a)
    h = rng(0.071, 0.354)
    if j < 17:
        h *= 1.77
    stone = ball(
        "Basalt",
        (x, y, seabed(x, y)),
        (h, h * rng(0.71, 1.52), h * rng(0.47, 1.21)),
        random.choice(roof),
        rot=(0.25, rng(-1, 1), a),
        n=14,
    )
    for vertex in stone.data.vertices:
        vertex.co *= 1.0 + 0.27 * field.noise(4.5 * vertex.co + Vector((x, y, 1)))
for j in range(245):
    x, y = rng(-5.3, 5.3), rng(-3.52, -0.367)
    r = rng(0.009, 0.058)
    ball(
        "Shingle",
        (x, y, seabed(x, y)),
        (r, r * 0.67, r * 0.448),
        random.choice([trim, roof[0], sand, shellmat, brass]),
        rot=(0, 0.235, rng(0, pi)),
        n=8,
    )


def branch(origin, parent, length, angle, depth, m):
    delta = Vector(
        (sin(angle) * length, 0.096 * length * cos(angle * 3), cos(angle) * length)
    )
    end = origin + delta
    line(
        "Sea fan",
        [
            (*origin, 1.0),
            (*(origin + delta * 0.41 + Vector((0.037, 0.028, 0))), 0.869),
            (*end, 0.71 if depth else 0.15),
        ],
        0.009 + 0.009 * depth,
        m,
        parent,
    )
    if depth:
        for i in [-1, 1]:
            branch(
                origin + delta * rng(0.66, 0.977),
                parent,
                length * rng(0.54, 0.91),
                0.73 * angle + i * rng(0.231, 0.86),
                depth - 1,
                m,
            )
    else:
        ball("Polyp", end, (0.015, 0.017, 0.024), shellmat, parent, n=8)


for j, (x, y) in enumerate(
    [
        (-1.61, -0.77),
        (-2.51, -0.475),
        (1.6, -0.643),
        (2.65, -1.647),
        (3.816, 0.78),
        (-2.97, -2.61),
        (-0.873, -1.078),
        (0.463, -0.567),
        (-4.37, 0.251),
        (3.578, 0.33),
    ]
):
    o = obj("Coral", None, (x, y, seabed(x, y) - 0.082), rot=(0, 0, rng(-0.51, 0.51)))
    branch(
        Vector((0, 0, 0)),
        o,
        0.411 if abs(x) > 1 else 0.185,
        rng(-0.387, 0.364),
        3,
        corals[j % 3],
    )
for j in range(16):
    x, y = rng(-5.0, 5.0), rng(-2.821, -0.314)
    for k in range(5):
        h = rng(0.102, 0.314)
        r = h * rng(0.127, 0.252)
        dx = x + rng(-0.15, 0.151)
        dy = y + rng(-0.138, 0.139)
        base = obj(
            "Tube sponge",
            None,
            (dx, dy, seabed(dx, dy) - 0.032),
            rot=(0.26 * sin(j + k), rng(-0.45, 0.426), 0),
        )
        lathe(
            "Cup",
            (0, 0, 0),
            [
                (h * z, a * r, a * r)
                for z, a in [
                    (0, 1.05),
                    (0.71, 0.61),
                    (0.94, 0.91),
                    (1.0, 1.0),
                    (0.995, 0.717),
                    (0.69, 0.472),
                ]
            ],
            tubes,
            base,
            n=16,
        )
        hoop("Lip", (0, 0, h), 0.88 * r, 0.009, corals[j % 3], base)
        cyl("Interior", (0, 0, h * 0.75), 0.628 * r, 0.021, iron, base, n=12)
# Ribbon blades twist along their length. Each clump has a common root.
blade = paint("Sea lettuce", 0.48)
for j in range(44):
    side = random.choice([-1, 1])
    x = side * rng(2.0, 6.71)
    y = rng(-1.193, 3.8)
    if j > 37:
        x = side * rng(3.88, 5.22)
        y = rng(-3.56, -2.897)
    plant = obj("Tide", None, (x, y, seabed(x, y) - 0.093))
    h = rng(0.71, 2.63)
    for i in range(6):
        angle = i * 2.4 + rng(-0.44, 0.44)
        high = h * rng(0.374, 1.11)
        reach = rng(0.162, 0.729)

        def ribbon(u, t):
            w = (u - 0.5) * 0.239 * sin(t * pi) ** 0.54
            theta = angle + 1.236 * t
            x0 = t**1.41 * reach + 0.148 * sin(t * 8.15)
            return (
                x0 * cos(angle) + w * cos(theta),
                x0 * sin(angle) + w * sin(theta),
                t * high + 0.017 * sin(16 * t) * abs(u - 0.5),
            )

        surface(
            "Blade",
            ribbon,
            5,
            21,
            blade,
            plant,
            pattern=lambda u, v, p: blend(
                rgb("042b38"), rgb("259574"), v * (0.846 + 0.154 * cos(u * 18))
            ),
        )
    for f in range(first, last + 5, 6):
        plant.rotation_euler.y = 0.183 * sin(f * 0.078 + x * 0.86) + x * 0.021
        key(plant, f, "rotation_euler")
collection("Shoal")
scales = paint("Iridescent stripe", 0.27)
for j in range(9):
    fish = obj("Passing fish")

    def fish_body(u, t):
        r = sin(t * pi) ** 0.608 * (1.15 - 0.63 * t)
        return (0.45 * t - 0.23, 0.074 * r * cos(tau * u), 0.125 * r * sin(tau * u))

    def flank(u, t, p):
        c = blend(
            rgb("ffce59") if j in [0, 5] else rgb("c1fdfb"),
            rgb("106497"),
            ease(p[2], 0.001, 0.088),
        )
        stripe = p[2] - 0.015 * sin(t * pi)
        c = blend(c, rgb("133757"), pulse(stripe, 0, 0.016) * ease(t, 0.266, 0.39))
        c = blend(c, rgb("7cffff"), pulse(stripe, 0.019, 0.006))
        return c

    surface("Scales", fish_body, 40, 52, scales, fish, True, False, flank)
    fin = obj("Tail", None, (0.151, 0, 0), fish)
    for i in (-1, 1):

        def lobe(u, t):
            return (
                0.161 * t,
                0.019 * sin(pi * t),
                (t**1.39 * 0.109 + 0.061 * (u - 0.5) * (1 - t)) * i,
            )

        surface("Fin", lobe, 6, 9, corals[1], fin)
        ball("Eye", (-0.136, 0.072 * i, 0.034), (0.03, 0.015, 0.031), iron, fish, n=20)
        ball(
            "Glint",
            (-0.145, 0.084 * i, 0.042),
            (0.009, 0.009, 0.009),
            blueglass,
            fish,
            n=12,
        )
        line(
            "Gill",
            [
                (-0.073, i * 0.063, 0.072, 0.126),
                (-0.055, i * 0.078, 0.012),
                (-0.077, 0.064 * i, -0.063, 0.21),
            ],
            0.006,
            gold,
            fish,
        )
        line(
            "Pectoral",
            [
                (-0.04, 0.078 * i, -0.016, 0.26),
                (0.013, 0.109 * i, -0.051, 1),
                (0.074, 0.131 * i, -0.063, 0.006),
            ],
            0.021,
            teal,
            fish,
        )
    phase = rng(0, tau)
    start = [1.208, 2.179, 0.851, 2.732, 1.448, 0.625, 2.04, 1.297, 1.599][j]
    depth = rng(-1.735, -1.182)
    for f in range(first, last + 3, 2):
        u = (f - first) / 24.0
        fish.location = (
            4.12 + j * 0.386 - 2.56 * u,
            depth + 0.135 * cos(u * 3.1 + phase),
            start + 0.197 * sin(u * 2.41 + phase),
        )
        fish.rotation_euler = (
            0.13 * sin(3 * u + phase),
            0.192 * cos(u * 2.41 + phase),
            0.101 * cos(u * 12 + phase),
        )
        fin.rotation_euler.z = 0.67 * sin(u * 12 + phase)
        key(fish, f, "location", "rotation_euler")
        key(fin, f, "rotation_euler")

# Air trapped in the sill follows the lip before rising away from the glass.
for j in range(13):
    radius = rng(0.012, 0.049)
    parent = obj("Seed bubble", None, parent=house)
    hoop("Film", (0, 0, 0), radius, 0.0018, bubble, parent, facing)
    ball(
        "Reflection",
        (-0.38 * radius, 0, 0.62 * radius),
        (0.22 * radius, 0.09 * radius, 0.124 * radius),
        bubble,
        parent,
        n=10,
    )
    for f in range(first, last + 3, 3):
        t = (f - first) / 24 - j * 0.233 - 0.53
        parent.location = (
            0.73 + 0.102 * sin(3.57 * t + j) - 0.165 * t,
            -0.434 - 0.177 * t,
            0.96 + 0.813 * t + 0.087 * t * t,
        )
        parent.scale = (ease(t, 0, 0.167),) * 3
        key(parent, f, "location", "scale")
