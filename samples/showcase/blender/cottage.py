run("surfaces")
# The same brass porthole as in Memory, seen through the water from outside.
collection("The house on the seabed")
cedar = [
    material("Weathered cedar", c, 0.67, 0, 49) for c in ("af6341", "c37652", "b66b4c")
]
roof = [
    material("Blue slate", c, 0.44, 0.03, 32)
    for c in ("133452", "1a446c", "1e587c", "1e4a68")
]
trim = material("Driftwood", "ffe4ad", 0.53, 0, 45)
sand = material("Ripples", "337a86", 0.91, 0, 59)
algae = [material("Kelp", c, 0.34) for c in ("106b78", "137772", "075666", "105050")]
glass = material("Glass", "062435", 0.19, 0.33, 0, 0, 0.001)
glow = glass.node_tree.nodes.get("Principled BSDF").inputs
glow["Emission Color"].default_value = (*rgb("ff5906"), 1)
house = obj("Foundation", None, (0, 0, -0.08), rot=(0, 0.061, -0.053))
box("Cabin", (0, 1.3, 1.075), (3.1, 2.52, 2.15), wood, house)
for j in range(25):
    z = 0.08 + j * 0.151
    radius = min(1.562, (3.91 - z) / 1.07)
    box(
        "Clapboard",
        (0, 0, z),
        (2 * radius, 0.145, 0.182),
        random.choice(cedar),
        house,
        0.015,
        (-0.14, 0, 0),
    )
for i in [-1, 1]:
    box("Corner", (i * 1.554, 0, 1.017), (0.142, 0.262, 2.18), trim, house)
    box("Casing", (i * 1.58, 1.241, 1.017), (0.145, 2.52, 2.18), teal, house)
    for k in range(2):
        v = (i * 1.672, 0.69 + k * 1.19, 1.16)
        cyl("Window", v, 0.27, 0.11, glass, house, (0, pi / 2, 0))
        hoop("Frame", v, 0.31, 0.05, brass, house, (0, pi / 2, 0))
    angle = i * 0.813
    box(
        "Roof",
        (i * 0.944, 1.31, 2.9),
        (2.81, 3.38, 0.137),
        iron,
        house,
        0.036,
        (0, angle, 0),
    )
    for j in range(9):
        u = (j + 0.5) / 9
        for k in range(10):
            box(
                "Tile",
                (i * (0.061 + 1.91 * u), -0.2 + 0.337 * k, 4.036 - 2.013 * u),
                (0.396, 0.332, 0.112),
                random.choice(roof),
                house,
                0.047,
                (0, angle - 0.12 * i, 0),
            )
    box(
        "Fascia",
        (i * 0.979, -0.424, 2.957),
        (2.97, 0.201, 0.217),
        trim,
        house,
        0.05,
        (0, angle, 0),
    )
    box(
        "Gilt edge",
        (i * 0.983, -0.525, 2.964),
        (2.93, 0.042, 0.044),
        brass,
        house,
        0.014,
        (0, angle, 0),
    )
cyl("Ridge", (0, 1.196, 4.029), 0.139, 3.473, teal, house, facing)
for k in range(8):
    box(
        "Chimney",
        (1.161, 1.31, 2.85 + k * 0.189),
        (0.55, 0.576, 0.187),
        cedar[k % 3],
        house,
        0.014,
    )
box("Lip", (1.161, 1.31, 4.277), (0.714, 0.754, 0.157), trim, house, 0.039)
box("Flue", (1.161, 1.31, 4.36), (0.444, 0.455, 0.027), iron, house)
cyl("Window", (0, -0.179, 1.721), 0.687, 0.126, glass, house, facing)
for i in range(3):
    hoop(
        "Porthole",
        (0, -0.241, 1.721),
        0.697 + i * 0.052,
        0.035,
        [brass, teal, gold][i],
        house,
        facing,
    )
for i in range(20):
    a = tau * i / 20
    ball(
        "Rivet",
        (0.749 * cos(a), -0.283, 1.721 + 0.749 * sin(a)),
        (0.02, 0.015, 0.02),
        gold,
        house,
        n=16,
    )
box("Sill", (0, -0.236, 0.877), (1.953, 0.389, 0.137), trim, house, 0.037)
for i in [-1, 1]:
    for k in range(7):
        box(
            "Shutter",
            (1.152 * i, -0.153, 1.15 + 0.18 * k),
            (0.411, 0.123, 0.179),
            teal,
            house,
            0.021,
            (-0.206, 0, 0),
        )
    for j in [-1, 1]:
        box(
            "Shutter frame",
            (1.152 * i + 0.213 * j, -0.153, 1.691),
            (0.051, 0.17, 1.379),
            brass,
            house,
        )
    box(
        "Bracket",
        (0.727 * i, -0.156, 0.753),
        (0.128, 0.151, 0.428),
        wood,
        house,
        0.025,
        (0.57, 0, 0),
    )
collection("The shallows")
run("reef")
for j in range(16):
    b = obj("Escape", parent=house)
    r = rng(0.04, 0.096)
    hoop("Bubble", (0, 0, 0), r, 0.0062, bubble, b, facing)
    ball(
        "Glint",
        (-r * 0.36, -0.021, 0.6 * r),
        (0.26 * r, 0.1 * r, 0.16 * r),
        bubble,
        b,
        n=12,
    )
    for f in range(first, last + 3, 3):
        age = (f - first) / 24.0 - 0.217 * j
        b.location = (
            1.161 + 0.109 * sin(age * 6 + j),
            1.31 + 0.14 * cos(j),
            4.353 + 1.148 * age,
        )
        b.scale = (ease(age, -0.01, 0.128),) * 3
        key(b, f, "location", "scale")
collection("Last light")
S.world.color = (0.02, 0.07, 0.131)
lamp("Surface", (1, -1, 7), (0, 0, 0), "6bd7ff", 691, 3.2, shadow=True)
lamp("Refraction", (-3, 4, 5), (0, 1, 1), "47d5ff", 1776, 3)
lamp("Water", (-4, -5, 1), (0, 0, 1), "609aff", 294, 5)
ember = lamp("Window", (0, -0.7, 1.67), (0, 0, 1.6), "ff9c33", 84, 0.66, "POINT")
for f in range(first, last + 2, 2):
    u = (f - first) / 24.0
    energy = (1.0 - ease(u, 0.83, 3.15)) * (1.0 - 0.39 * pulse(u, 1.99, 0.117))
    glow["Emission Strength"].default_value = 3.09 * energy
    key(glow["Emission Strength"], f, "default_value")
    ember.data.energy = energy * 260
    key(ember.data, f, "energy")
    move = 0.38 * (1.0 - (1.0 - u / 4.86) ** 2) + 0.62 * ease(u, -0.421, 4.52)
    pos = Vector((0.21 + 3.68 * move, -2.62 - 6.15 * move, 1.51 + 1.65 * move))
    target = Vector((0.087 + 0.34 * move**2, 0.0, 1.617 + 0.368 * move))
    shoot(f, pos, target, 1.409, (pos - target).length - 0.25)

# Sun shafts travel over the sill and lift briefly on the backs of the shoal.
for j in range(3):
    ray = lamp("Broken sunlight", (0, 0, 4), (0, 0, 1.5), "78edff", 1.0, 0.57, "POINT")
    for f in range(first, last + 3, 2):
        t = (f - first) / 24.0
        ray.location = (
            -2.2 + 1.81 * j + 0.8 * sin(1.38 * t + j),
            -1.32 + 0.54 * cos(1.82 * t - 1.6 * j),
            2.66 + 0.48 * sin(2.19 * t + j * 2),
        )
        ray.data.energy = (
            19 + 13 * sin(3.66 * t + 0.75 * j) + 6 * sin(6.7 * t + 0.69 * j)
        ) * ease(t, 0.38, 1.6)
        key(ray, f, "location")
        key(ray.data, f, "energy")
cam.data.dof.aperture_fstop = 1.19
