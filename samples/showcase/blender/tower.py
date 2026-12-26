# The gallery and the lamp room are on the same axis as the ocean reflection.
collection("Paint and stone")
chalk = material("Sea salt", "fff2c9", 0.68, 0, 85)
bluewash = material("Ultramarine", "234f91", 0.39, 0.06, 73)
copper = material("Copper", "b45825", 0.38, 0.58, 50)
canvas = material("Signal cloth", "ff9e13", 0.7, 0, 93)


def turned(label, points, mat, p=None, n=80):
    return lathe(label, (0, 0, 0), [(z, r, r) for z, r in points], mat, p, n)


def band(z, r, h, mat):
    return cyl("Band", (0, 0, z), r, h, mat, edge=min(0.035, h * 0.24), n=80)


def radius(z):
    return 2.46 - 0.066 * z


def spoke(a, r, z):
    return (r * sin(a), -r * cos(a), z)


band(3.88, 2.52, 0.68, iron)
band(4.23, 2.49, 0.18, brass)
levels = [4.3, 6.6, 9.4, 12.1, 14.9, 17.76]
for j, (z, z1) in enumerate(zip(levels, levels[1:])):
    turned(
        "Limewash",
        [(z, radius(z)), (z1, radius(z1))],
        chalk if j % 2 == 0 else bluewash,
    )
    band(z, radius(z) + 0.042, 0.061, brass)
for j in range(1, 10):
    z = 5.56 + j * 1.22
    a = j * 1.097
    mount = obj("Porthole", None, spoke(a, radius(z), z), rot=(-0.066, 0, a))
    cyl("Glazing", (0, -0.049, 0), 0.289, 0.12, light, mount, facing)
    hoop("Iron bezel", (0, 0, 0), 0.378, 0.103, iron, mount, facing)
    hoop("Brass lip", (0, -0.119, 0), 0.29, 0.041, brass, mount, facing)
for j in range(16):
    a = tau * j / 16
    box(
        "Console",
        spoke(a, 1.58, 17.864),
        (0.149, 0.369, 1.21),
        iron,
        None,
        0.045,
        (0.706, 0, a),
    )
turned("Cantilever", [(17.41, 1.35), (17.65, 1.53), (18.28, 2.235)], bluewash)
band(17.5, 1.57, 0.14, brass)
collection("The gallery")
band(18.34, 2.36, 0.174, iron)
band(18.485, 2.415, 0.128, brass)
band(18.57, 2.39, 0.063, wood)
band(18.73, 1.563, 0.35, bluewash)
band(18.928, 1.624, 0.069, gold)
for j in range(18):
    a = tau * j / 18
    cyl("Baluster", spoke(a, 2.212, 19.09), 0.034, 1.01, iron, n=16)
    cyl("Foot", spoke(a, 2.212, 18.652), 0.074, 0.136, brass, n=16)
    ball("Finial", spoke(a, 2.212, 19.59), (0.068,) * 3, brass, n=16)
for z, r, m in [(19.59, 0.046, brass), (19.09, 0.025, iron)]:
    hoop("Handrail", (0, 0, z), 2.213, r, m)
collection("First order lens")
lens = material("Molten core", "ffb337", 0.19, 0.13, 0, 0, 2.3)
optic = material("Amber prisms", "ff8014", 0.23, 0.29, 0, 0, 1.31)
drum = obj("Revolving optic")
band(19.89, 0.839, 1.69, lens)
for j in range(-8, 9):
    hoop(
        "Prism",
        (0, 0, 19.91 + j * 0.096),
        0.92 - 0.0016 * j * j,
        0.063,
        optic if abs(j) > 2 else light,
        drum,
    )
for j in range(8):
    a = tau * j / 8
    cyl("Stay", spoke(a, 1.41, 19.94), 0.051, 2, iron, n=20)
    for z in [19.08, 20.78]:
        cyl("Cap", spoke(a, 1.41, z), 0.086, 0.164, brass, n=24)
    if j % 4 != 0:
        cyl("Divider", spoke(a, 0.992, 19.94), 0.049, 1.83, brass, drum, n=16)
for j in [0, pi]:
    o = obj("Bullseye", None, spoke(j, 1.0, 19.91), drum, (0, 0, j))
    ball("Optic", (0, 0, 0), (0.542, 0.227, 0.542), light, o)
    for k in range(5):
        hoop(
            "Fresnel",
            (0, -0.236 + 0.008 * k * k, 0),
            0.122 + k * 0.105,
            0.023,
            optic if k < 4 else gold,
            o,
            facing,
        )
for j in range(3):
    hoop("Frame", (0, 0, 19.09 + 0.831 * j), 1.409, 0.018, brass)
fire = lamp("Lamp", (0, 0, 19.95), (0, 0, 0), "ffac31", 468, 0.73, "POINT")
for frame in range(first, last + 2):
    s = (frame - 1 + 0.25) / 24
    drum.rotation_euler.z = 0.52 * s - 1.25
    key(drum, frame, "rotation_euler")
    strike = sum(
        pulse(s, f, 0.147)
        for f in [15.0, 15.75, 17.25, 27.0, 27.75, 45.0, 45.75, 47.25]
    )
    fire.data.energy = 417 + 1299 * strike
    key(fire.data, frame, "energy")
    strength = optic.node_tree.nodes.get("Principled BSDF").inputs["Emission Strength"]
    strength.default_value = 0.92 + 11 * strike
    key(strength, frame, "default_value")
collection("Copper cap")
band(20.924, 1.724, 0.165, iron)
band(21.046, 2.062, 0.105, gold)
cap = [
    (21.09, 2.043),
    (21.23, 1.629),
    (21.51, 1.271),
    (21.81, 0.983),
    (22.015, 0.596),
    (22.133, 0.27),
]
turned("Dome", cap, teal)
for j in range(16):
    line("Seam", [spoke(j * tau / 16, r, z + 0.012) for z, r in cap], 0.031, copper)
band(22.116, 0.38, 0.33, iron)
band(22.284, 0.44, 0.071, brass)
cyl("Flagstaff", (0, 0, 23.149), 0.038, 1.738, brass)
ball("Peak", (0, 0, 24), (0.116,) * 3, gold)
# Animate cloth waves progressively down the free edge.
if shot != "Lantern":
    verts = []
    faces = []
    for j in range(21):
        u = j / 20
        verts.extend(
            [(1.83 * u, 0, 23.46 + sign * 0.347 * (1 - 0.98 * u)) for sign in (-1, 1)]
        )
        if j:
            faces.append((2 * j - 2, 2 * j, 2 * j + 1, 2 * j - 1))
    flag = mesh("Pennant", verts, faces, canvas)
    flag.shape_key_add(name="Rest")
    for k in range(2):
        wave = flag.shape_key_add(name="Billow " + str(k))
        wave.slider_min = -1.0
        for j, v in enumerate(wave.data):
            u = (j // 2) / 20
            v.co.y += 0.32 * u * sin(8 * u + k * pi / 2)
            v.co.z += 0.14 * u * cos(7 * u + k * pi / 2)
        for f in range(first, last + 3, 2):
            wave.value = cos(0.289 * f + k * pi / 2)
            key(wave, f, "value")
    flag.modifiers.new("Canvas", "SOLIDIFY").thickness = 0.009
collection("Magic hour")
lamp("Horizon", (-4, -2, 3), (0, 0, 0), "ffd5a1", 4.01, 0.17, "SUN", True)
lamp("Ocean", (2, -3, 1), (0, 0, 0), "709cff", 1.31, 0.45, "SUN")
lamp("Rim", (1, 5, 3), (0, 0, 0), "ffad51", 5.49, 0.15, "SUN")
lamp("Gallery", (-4, -3, 24), (0, 0, 20), "ffe0bb", 731, 4.2)
if shot != "Lantern":
    for frame in range(first, last + 1):
        t = (frame - 1 + 0.25) / 36
        if t < 8:
            pos = (3.6 + t * 0.67, -57 + t * 1.13, 5.8 + t * 0.32)
            target = (14.0, 0.0, 13.35)
            zoom = 1.22
        elif t < 24:
            u = t - 16.0
            pos = Vector(
                (-5.0 + 1.96 * u, -48.0 + u * 1.85, 1.86 + 0.25 * cos(u * 0.97))
            )
            target = pos + Vector(
                (0.32 - 0.031 * u, 1.0, 0.196 + 0.13 * ease(u, 3.0, 7.0))
            )
            zoom = 0.91 + 0.094 * ease(u, 3.0, 7.7)
        elif t < 32:
            a = (t - 24.0) * 0.21 - 0.76
            pos = (25 * sin(a), -25 * cos(a), 36.0 + (t - 24.0) * 3.9)
            target = (0.0, 0.0, 10.0)
            zoom = 0.95
        else:
            u = t - 32.0
            pos = (1.0 + 0.82 * u, -43.0 - 4.0 * u, 6.0 + 1.8 * u)
            target = (12.0 + u * 1.4, 0.0, 11.93 + u * 1.82)
            zoom = 1.18
        shoot(frame, pos, target, zoom)
    # Render only the tower's swept bounds, keeping the transparent full-height matte.
    R.use_border = True

run("gallery")
if shot != "Lantern":
    # Include the projecting davit, steps, and the complete mast during the orbit.
    R.border_min_x, R.border_max_x = (
        (0.375, 0.633) if shot == "Tide" else (0.133, 0.519)
    )
    R.border_min_y, R.border_max_y = (
        (0.012, 0.714)
        if shot == "Home"
        else (0.081, 0.952 if shot == "Tide" else 0.879)
    )
