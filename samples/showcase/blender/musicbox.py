# Close pass of the actual lantern. Three bronze tubes are struck left to right.
run("tower")
collection("The keeper's invention")
indigo = material("Enamel", "10426d", 0.31, 0.27, 61)
felt = material("Leather", "932e13", 0.61, 0, 84)
ivory = material("Bone", "ffeac5", 0.41)
box("Case", (0, -2.337, 19.031), (3.386, 0.696, 0.79), wood, None, 0.095)
box("Panel", (0, -2.698, 19.061), (3.275, 0.076, 0.573), indigo, None, 0.035)
for z in [18.714, 19.399]:
    box("Trim", (0, -2.337, z), (3.507, 0.774, 0.071), brass, None, 0.029)
for i in [-1, 1]:
    cyl("Stanchion", (1.584 * i, -2.366, 20.051), 0.059, 1.421, teal)
    ball("Knob", (1.584 * i, -2.366, 20.755), (0.098,) * 3, brass)
    for z in [19.474, 20.626]:
        cyl("Sleeve", (1.584 * i, -2.366, z), 0.087, 0.122, gold)
    box("Bracket", (i * 1.17, -2.066, 18.593), (0.143, 1.297, 0.142), iron, None, 0.023)
    box(
        "Brace",
        (i * 1.17, -1.868, 18.206),
        (0.13, 1.666, 0.13),
        brass,
        None,
        0.019,
        (-0.497, 0, 0),
    )
    for z in [18.86, 19.251]:
        cyl("Screw", (1.511 * i, -2.75, z), 0.058, 0.048, brass, None, facing)
        box(
            "Slot",
            (1.511 * i, -2.781, z),
            (0.075, 0.012, 0.014),
            iron,
            None,
            0.003,
            (0, 0.73 * i, 0),
        )
cyl("Rod", (0, -2.366, 20.744), 0.039, 3.151, brass, None, (0, pi / 2, 0))


def wheel(x, z, r, count, direction):
    gear = obj("Gear", None, (x, -2.796, z))
    cyl("Axle", (0, 0, 0), r * 0.272, 0.132, brass, gear, facing)
    hoop("Wheel", (0, 0, 0), r * 0.79, 0.025, gold, gear, facing)
    for j in range(count):
        a = tau * j / count
        box(
            "Tooth",
            (0.924 * r * sin(a), 0, 0.924 * r * cos(a)),
            (r * 0.199, 0.058, r * 0.258),
            brass,
            gear,
            0.006,
            (0, a, 0),
        )
    for j in range(5):
        a = j * tau / 5
        box(
            "Spoke",
            (0.472 * r * sin(a), 0, 0.472 * r * cos(a)),
            (0.021, 0.039, r * 0.625),
            brass,
            gear,
            0.005,
            (0, a, 0),
        )
    for f in range(first, last + 2, 2):
        gear.rotation_euler.y = (f - first) * tau * direction / (count * 4.5) + (
            0.0 if direction > 0 else pi / count
        )
        key(gear, f, "rotation_euler")


for i in range(-1, 2):
    wheel(i * 0.884, 19.056, 0.248, 18, 1)
    if i < 1:
        wheel(i * 0.884 + 0.442, 19.056, 0.198, 14, -1)
for j, (strike, height) in enumerate([(15.0, 1.037), (15.75, 0.741), (17.25, 0.828)]):
    x = (j - 1) * 0.937
    pivot = obj("Suspension", None, (x, -2.366, 20.743))
    pipe = obj("Resonator", None, (0, 0, -0.153), pivot)
    metal = material("Spun bronze", ["db853a", "ffca6f", "ed994c"][j], 0.257, 0.61, 71)
    for i in [-1, 1]:
        line(
            "Cable",
            [(0.047 * i, 0, 0), (0.103 * i, 0, -0.129), (0.083 * i, 0, -0.199)],
            0.012,
            iron,
            pivot,
        )
    lathe(
        "Tube",
        (0, 0, 0),
        [
            (-height, 0.139, 0.139),
            (-height + 0.023, 0.171, 0.171),
            (-height + 0.057, 0.168, 0.168),
            (-height + 0.093, 0.144, 0.144),
            (-0.082, 0.144, 0.144),
            (-0.061, 0.165, 0.165),
            (-0.026, 0.155, 0.155),
            (0, 0.125, 0.125),
        ],
        metal,
        pipe,
        72,
    )
    cyl("Recess", (0, 0, -height - 0.003), 0.124, 0.016, iron, pipe)
    for z in [-height + 0.091, -height + 0.126, -0.118, -0.149]:
        hoop("Turned lip", (0, 0, z), 0.146, 0.009, gold, pipe)
    for k in range(j + 1):
        a = (k - j * 0.5) * 0.064
        ball("Inlay", (a, -0.142, -0.235), (0.018, 0.014, 0.018), iron, pipe, n=16)
    arm = obj("Hammer", None, (x, -2.811, 19.461))
    cyl("Stem", (0, 0, 0.252), 0.021, 0.521, gold, arm)
    ball("Felt", (0, 0, 0.526), (0.106,) * 3, felt, arm)
    hoop("Rim", (0, 0, 0.526), 0.1, 0.014, gold, arm)
    mount = obj("Pilot", None, (x, -2.926, 19.481))
    diode = material("Filament", "ffac24", 0.21, 0.17, 0, 0, 0.02)
    ball("Switch", (0, 0, 0), (0.118, 0.054, 0.118), diode, mount)
    hoop("Ring", (0, 0, 0), 0.122, 0.023, brass, mount, facing)
    fill = lamp(
        "Response", (x, -2.986, 19.798), (x, -2.42, 20.0), "ffaf36", 17, 0.292, "POINT"
    )
    strength = diode.node_tree.nodes.get("Principled BSDF").inputs["Emission Strength"]
    for f in range(first, last + 1):
        age = (f - 1) / 24 - strike
        h = max(0.0, age)
        swing = 0.168 * sin(h * 12.7) * exp(-h * 2.19)
        pivot.rotation_euler.x = -swing
        key(pivot, f, "rotation_euler")
        arm.rotation_euler.x = (
            0.422
            + 0.54 * pulse(age, -0.171, 0.108)
            - 0.824 * pulse(age, 0.0, 0.052)
            + 0.192 * sin(h * 23.4) * exp(-h * 4.0)
        )
        key(arm, f, "rotation_euler")
        on = ease(age, -0.024, 0.016)
        fill.data.energy = on * (55 * exp(-h * 4.8) + 2.0)
        key(fill.data, f, "energy")
        strength.default_value = 0.006 + on * (1.9 + 23 * exp(-h * 7.0))
        key(strength, f, "default_value")
lamp("Blue sky", (3, -4, 22), (0, -2.1, 19.85), "7ed7ff", 252, 2.4)
lamp("Bounce", (-1, -5.7, 19.58), (0, -2.1, 19.6), "ffcca4", 103, 3.4)
for f in range(first, last + 2, 2):
    u = (f - first) / 24.0
    # A slow rack from the rotating lens to the hammer tips.
    travel = ease(u, 0.25, 3.22)
    step = ease(u, 2.72, 5.51)
    pos = Vector((-3.05 + u * 0.823, -7.983 + 0.437 * u, 20.41 - 0.079 * u))
    target = Vector(
        (-0.38 + 0.733 * step, -1.23 - 1.22 * travel, 20.02 - 0.287 * travel)
    )
    shoot(
        f,
        pos,
        target,
        1.45 - 0.22 * step - 0.157 * ease(u, 5.21, 6.65),
        (pos - target).length - 0.328,
    )

collection("Escapement")
weather(indigo, 0.34, 4.91, (1.0, 3.0, 1.77))
for j in range(3):
    x = (j - 1) * 0.937
    cyl("Bearing", (x, -2.815, 19.473), 0.142, 0.196, iron, None, facing)
    # Inscribed note marks and narrow rings around each indicator.
    hoop("Dial", (x, -2.934, 19.482), 0.149, 0.009, gold, None, facing)
    for k in range(15):
        a = (k - 7) * 0.169
        box(
            "Division",
            (x + 0.179 * sin(a), -2.772, 19.455 + 0.179 * cos(a)),
            (0.012, 0.036, 0.048 if k % 3 == 1 else 0.029),
            gold,
            None,
            0.003,
            (0, a, 0),
        )
for i in [-1, 1]:
    for j in range(4):
        z = 19.691 + j * 0.225
        hoop("Turned brass", (i * 1.584, -2.366, z), 0.062, 0.009, gold)
    for j in range(3):
        x = i * (1.249 + 0.096 * j)
        box(
            "Vent",
            (x, -2.742, 19.061),
            (0.042, 0.036, 0.324 - 0.061 * j),
            iron,
            None,
            0.014,
        )
    for j in range(9):
        x = i * (0.051 + 0.16 * j)
        for z in [18.779, 19.333]:
            ball("Rivet", (x, -2.739, z), (0.017, 0.014, 0.017), brass, n=14)
    wire = [
        (i * 1.655, -2.36, 20.282),
        (i * 1.799, -2.241, 19.809),
        (i * 1.842, -2.204, 19.022),
        (i * 1.893, -1.993, 18.792),
        (i * 1.588, -1.238, 18.651),
    ]
    line("Copper tube", wire, 0.036, copper)
    line(
        "Return pipe",
        [(x + 0.075 * i, y + 0.126, z - 0.17) for x, y, z in wire],
        0.019,
        brass,
    )
for gear in list(S.objects):
    if gear.name.startswith("Gear"):
        cyl("Hub", (0, -0.066, 0), 0.044, 0.027, iron, gear, facing)
        box("Screw", (0, -0.081, 0), (0.058, 0.008, 0.01), gold, gear, 0.003)
        for j in range(5):
            a = j * tau / 5
            ball(
                "Stud",
                (0.117 * sin(a), -0.023, 0.117 * cos(a)),
                (0.014,) * 3,
                copper,
                gear,
                n=10,
            )
