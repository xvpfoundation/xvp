# The feather marks the space Kit keeps clear. The returning wing beats lift it off the rail.
collection("One blue feather")
feather = obj("Quill")
rachis = material("Rachis", "f0b968", 0.39)


def plume_pt(u, t):
    edge = sin(pi * t) ** 0.66 * (0.37 + 0.78 * t)
    splits = sum(
        0.57 * pulse(t, b, 0.007)
        for b in ([0.41, 0.63, 0.818] if u < 0.5 else [0.526, 0.738, 0.887])
    )
    spread = (u - 0.5) * 0.298 * edge * (1 - splits)
    x = t * 0.758 - 0.054 * abs(u - 0.5) * edge
    y = spread - 0.041 * sin(3.21 * t)
    z = (
        0.139 * t * t
        + 0.029 * sin(pi * t)
        - 0.024 * edge * abs(2 * u - 1)
        + 0.57 * spread
    )
    return (x, y, z)


for side3 in [-1, 1]:

    def fan(u, t):
        u = 0.5 + side3 * u * 0.5
        p = Vector(plume_pt(u, t))
        p.x += 0.057 * abs(2 * u - 1) * sin(pi * t)
        p.y += side3 * 0.004 * sin(383 * t) * (2 * u - 1) ** 2
        return p

    def vane(u, t, p):
        c = blend(rgb("082847"), rgb("378eaf"), 0.77 * t + 0.21 * u)
        c = blend(c, rgb("e2d090"), ease(t, 0.888, 0.954))
        return tint(
            c, (0.76 + 0.18 * cos(t * 396) + 0.088 * sin(578 * t)) * (0.64 + 0.57 * u)
        )

    surface("Barbs", fan, 6, 228, wingmat, feather, False, side3 == 1, vane)
line(
    "Shaft",
    [(-0.143, 0.029, 0.006, 1.3), (-0.052, 0.012, 0.006, 1.1)]
    + [(*plume_pt(0.5, j / 16), 1.0 - 0.98 * j / 16) for j in range(17)],
    0.0072,
    rachis,
    feather,
)
for f in range(first, last + 1):
    t = (f - 1) / 24
    lift = ease(t, 44.08, 44.929)
    wind = sin(4.241 * t) + 0.31 * cos(9.55 * t)
    nudge = ease(t, 20.649, 20.942) if solo else 1.0
    feather.location = (
        0.072 + 0.035 * nudge - 4.19 * lift**1.26,
        -0.041 - 1.53 * sin(lift * 1.83),
        0.034 - 0.325 * lift + 0.263 * sin(lift * pi * 1.22),
    )
    feather.rotation_euler = (
        0.115 * wind - 2.31 * lift,
        -0.011 * wind + 0.047 * nudge - 0.234 * sin(pi * lift),
        0.027 * wind + 0.041 * nudge - 0.93 * lift,
    )
    key(feather, f, "location", "rotation_euler")
