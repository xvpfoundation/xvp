"""Common gallery machinery and salt-weathered masonry for the lighthouse."""

run("surfaces")
for mat, amount in [
    (bluewash, 0.43),
    (chalk, 0.33),
    (teal, 0.48),
    (brass, 0.397),
    (copper, 0.561),
    (iron, 0.391),
    (gold, 0.253),
]:
    weather(mat, amount, 10.7, (1.0, 1.0, 1.83))
weather(wood, 0.749, 5.6, (0.872, 2.4, 8.0), 2.66)
if shot == "Lantern":
    S.eevee.use_raytracing = True
    S.eevee.fast_gi_method = "AMBIENT_OCCLUSION_ONLY"
    S.eevee.fast_gi_distance = 0.56
    S.eevee.taa_render_samples = 6
    cam.data.dof.aperture_fstop = 1.16
collection("The keep")
sandstone = material("Sandstone", "cba279", 0.68, 0, 67)
slate = material("Basalt", "433d42", 0.81, 0, 46)
mortar = material("Grout", "695b56", 0.63)
cable = material("Hawser", "78523e", 0.69)
if shot != "Lantern":
    # A segmented stone foot softens the transition onto the rocky island.
    for j in range(32):
        a = tau * j / 32
        h = rng(0.613, 1.176)
        box(
            "Ashlar",
            spoke(a, 2.432, 4.16 - 0.5 * h),
            (0.488, 0.439, h),
            slate if j % 3 else mortar,
            None,
            0.057,
            (0, 0, a),
        )
    for j in range(1, 33):
        z = 4.23 + j * 0.401
        hoop("Course", (0, 0, z), radius(z), 0.009, mortar)
    for i in [-1, 1]:
        a = 1.632 * i
        line(
            "Rain collector",
            [spoke(a, radius(z) + 0.048, z) for z in [4.21, 6.37, 10.0, 15.0, 17.43]],
            0.053,
            copper,
        )
        for z in levels:
            cyl("Clamp", spoke(a, radius(z) + 0.048, z), 0.084, 0.08, iron)
    collection("Landing")
    entry = obj("Porch", None, (0, -2.16, 4.31))
    for r, y, m in [
        (0.731, -0.061, iron),
        (0.639, -0.132, brass),
        (0.568, -0.227, teal),
    ]:
        cyl("Arch", (0, y, 1.34), r, 0.139, m, entry, facing)
        box("Jamb", (0, y, 0.671), (r * 2, 0.14, 1.346), m, entry, 0.016)
    for j in range(7):
        x = (j - 3) * 0.153
        z = 1.338 + sqrt(0.551**2 - x * x)
        box("Oak", (x, -0.303, z / 2), (0.145, 0.044, z), wood, entry, 0.014)
    cyl("Doorlight", (0, -0.339, 1.37), 0.281, 0.066, light, entry, facing)
    hoop("Brass rim", (0, -0.38, 1.37), 0.303, 0.042, brass, entry, facing)
    ball("Knob", (0.379, -0.386, 0.612), (0.087,) * 3, gold, entry)
    for i in [-1, 1]:
        box("Bracket", (0.907 * i, -0.039, 1.75), (0.092, 0.436, 0.079), iron, entry)
        cyl("Lamp", (0.907 * i, -0.219, 1.566), 0.117, 0.295, light, entry)
        for z in [1.392, 1.726]:
            cyl("Cap", (0.907 * i, -0.219, z), 0.154, 0.071, brass, entry)
    for j in range(6):
        box(
            "Step",
            (0, -0.596 - j * 0.247, -0.097 - j * 0.176),
            (1.83 + 0.08 * j, 0.433, 0.192),
            slate,
            entry,
            0.042,
        )
        box(
            "Edge",
            (0, -0.786 - j * 0.247, -0.044 - j * 0.176),
            (1.79 + 0.08 * j, 0.043, 0.049),
            sandstone,
            entry,
        )
    for i in [-1, 1]:
        for j in range(3):
            cyl(
                "Post",
                (i * 0.872, -0.62 - 0.492 * j, 0.392 - 0.352 * j),
                0.051,
                0.844,
                iron,
                entry,
            )
        line(
            "Rail",
            [(i * 0.872, -0.62 - 0.492 * j, 0.812 - 0.352 * j) for j in range(3)],
            0.048,
            brass,
            entry,
        )
    collection("Winch")
    mast = obj("Davit", None, (1.981, 0.259, 4.076), rot=(0, 0, 0.136))
    cyl("Spar", (0.411, 0, 1.934), 0.107, 3.892, iron, mast)
    line("Beam", [(0.411, 0, 3.63), (2.113, 0, 4.143)], 0.093, wood, mast)
    line("Strut", [(0.411, 0, 2.063), (1.942, 0, 4.096)], 0.073, brass, mast)
    line(
        "Tackle",
        [(0.411, 0, 0.812), (1.962, 0, 4.147), (2.113, 0, 1.761)],
        0.023,
        cable,
        mast,
    )
    for x, z in [(0.411, 0.812), (2.113, 4.133)]:
        cyl("Wheel", (x, 0, z), 0.198, 0.116, brass, mast, facing)
        cyl("Axle", (x, 0, z), 0.074, 0.159, iron, mast, facing)
    load = obj("Supplies", None, (2.113, 0, 1.767), mast)
    for i in [-1, 1]:
        line("Sling", [(0, 0, 0), (i * 0.304, 0, -0.455)], 0.027, cable, load)
    box("Box", (0, 0, -0.725), (0.744, 0.544, 0.616), wood, load, 0.061)
    for i in [-1, 1]:
        box("Strap", (i * 0.261, 0, -0.725), (0.047, 0.573, 0.656), brass, load)
    for f in range(first, last + 3, 4):
        load.rotation_euler.y = 0.073 * sin(f * 0.056) + 0.025 * cos(f * 0.093)
        key(load, f, "rotation_euler")
    collection("The chimes")
    # Same instrument as in the close shot, with the fine gears omitted at this distance.
    box("Music case", (0, -2.34, 19.031), (3.386, 0.696, 0.79), teal, None, 0.076)
    for z in [18.708, 19.385, 20.735]:
        box(
            "Gilding", (0, -2.384, z), (3.436, 0.689 if z < 20 else 0.083, 0.077), brass
        )
    for x in [-1.57, 1.57]:
        cyl("Stanchion", (x, -2.37, 20.053), 0.057, 1.374, teal)
    for j, h in enumerate([1.037, 0.741, 0.828]):
        x = (j - 1) * 0.937
        cyl("Tube", (x, -2.366, 20.607 - 0.5 * h), 0.147, h, brass)
        cyl("Thread", (x, -2.366, 20.679), 0.034, 0.213, iron)
        cyl("Lamp", (x, -2.761, 19.443), 0.122, 0.12, light, None, facing)
        hoop("Gear", (x, -2.741, 19.026), 0.219, 0.035, gold, None, facing)
collection("Roof fittings")
for j in range(32):
    a = j * tau / 32
    ball("Rivet", spoke(a, 1.725, 20.927), (0.038,) * 3, brass, n=12)
    box(
        "Cleat",
        spoke(a, 1.573, 20.818),
        (0.064, 0.269, 0.187),
        copper,
        None,
        0.018,
        (0.523, 0, a),
    )
for z, r in [(21.191, 1.754), (21.527, 1.259), (21.829, 0.951)]:
    hoop("Ridge", (0, 0, z), r, 0.014, gold)
