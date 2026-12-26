# Objects recur on both sides of the porthole.
def timber(label, a, b, vertical=False):
    m = material(label, a, 0.48, 0, 83)
    tree = m.node_tree
    coord = tree.nodes.new("ShaderNodeTexCoord")
    scale = tree.nodes.new("ShaderNodeVectorMath")
    scale.operation = "MULTIPLY"
    scale.inputs[1].default_value = (3, 8, 2) if vertical else (3, 15, 54)
    noise = tree.nodes.new("ShaderNodeTexNoise")
    noise.inputs["Scale"].default_value = 3.1
    noise.inputs["Distortion"].default_value = 1.6
    noise.inputs["Detail"].default_value = 4.4
    ramp = tree.nodes.new("ShaderNodeValToRGB")
    for i, c in enumerate([a, b]):
        el = ramp.color_ramp.elements[i]
        el.color = (*rgb(c), 1)
        el.position = 0.255 + 0.445 * i
    for node, x in [(coord, -1250), (scale, -1040), (noise, -820), (ramp, -526)]:
        node.location = (x, 463)
    for x, y in [
        (coord.outputs["Generated"], scale.inputs[0]),
        (scale.outputs[0], noise.inputs[0]),
        (noise.outputs["Fac"], ramp.inputs[0]),
        (ramp.outputs[0], tree.nodes["Principled BSDF"].inputs["Base Color"]),
    ]:
        tree.links.new(x, y)
    return m


collection("Fittings")
oak = timber("Oiled oak", "572817", "b56035")
darkwood = timber("Walnut", "26182a", "763120", True)
rope = material("Flax", "b67c44", 0.75, 0, 121, 0.15)
porcelain = material("Ceramic", "e7e4c9", 0.31)
verdigris = material("Verdigris", "135862", 0.39, 0.38, 96)
rail = bpy.data.objects["Handrail"]
rail.data.materials[0] = (
    oak if memory else material("Weathered bronze", "b37736", 0.381, 0.65, 125)
)
for i in [-1, 1]:
    for j in [-1, 1]:
        cyl(
            "Bead",
            (i * (1.73 + 0.064 * j), 0, -0.221),
            0.267,
            0.026,
            brass,
            None,
            (0, pi / 2, 0),
            0.006,
            80,
        )
    for j in range(7):
        hoop(
            "Lashing",
            (i * (1.916 + 0.034 * j), 0, -0.221),
            0.253,
            0.019,
            rope,
            None,
            (0, pi / 2, 0),
        )
    line(
        "Turn",
        [
            (i * 1.908, -0.216, -0.375),
            (i * 1.947, -0.277, -0.237),
            (i * 2.081, -0.189, -0.028),
            (i * 2.149, 0.053, 0.049),
        ],
        0.024,
        rope,
    )
    line(
        "Safety rope",
        [
            (i * 2.05, 0.14, -0.299),
            (i * 2.837, 0.693, -0.477),
            (i * 3.59, 1.32, -0.542),
        ],
        0.036,
        rope,
    )
if memory:
    collection("The chart room")
    ring.data.materials[0] = darkwood
    for i in [-1, 1]:
        for j in range(14):
            box(
                "Cabin boards",
                (i * (2.629 + j * 0.483), 3.493, 1.44),
                (0.464, 0.124, 7.06),
                oak if j % 3 == 0 else darkwood,
                None,
                0.03,
            )
        for j in range(3):
            box(
                "Batten",
                (i * 2.423, 3.376, 1.4 + j * 0.181),
                (0.134, 0.189, 7.39),
                teal,
                None,
                0.043,
            )
        for x in [2.67, 4.32]:
            box(
                "Shelf support",
                (i * x, 3.033, 0.125),
                (0.118, 0.704, 0.123),
                wood,
                None,
                0.027,
                (-0.84, 0, 0),
            )
        for z in [0.323, 2.351]:
            box("Shelf", (i * 3.76, 3.04, z), (2.626, 0.984, 0.143), oak, None, 0.036)
            box(
                "Brass edge",
                (i * 3.76, 2.531, z),
                (2.631, 0.065, 0.037),
                brass,
                None,
                0.012,
            )
    for j in range(44):
        a = tau * j / 44
        ball(
            "Stud",
            (2.286 * cos(a), 3.31, 1.56 + 2.286 * sin(a)),
            (0.027, 0.027, 0.027),
            iron,
            n=12,
        )
    for a in [0.044, pi + 0.044]:
        x = 2.173 * cos(a)
        box("Hinge", (x, 3.245, 1.565), (0.288, 0.119, 0.586), brass, None, 0.05)
        cyl("Pin", (x, 3.181, 1.565), 0.063, 0.784, iron)
        for i in [-1, 1]:
            cyl("Collar", (x, 3.181, 1.565 + i * 0.31), 0.094, 0.083, gold)
    collection("Tide tables")
    covers = [
        material("Leather", c, 0.69, 0, 83)
        for c in ["2e4c64", "a44326", "256668", "753a24", "ad7c38"]
    ]
    for j in range(12):
        h = rng(0.69, 1.314)
        book = obj(
            "Logbook",
            None,
            (-2.688 - 0.212 * j, 2.95, 0.408),
            rot=(0, -0.106 if j < 3 else 0, 0),
        )
        box("Spine", (0, -0.212, h / 2), (0.204, 0.226, h), covers[j % 5], book, 0.047)
        box("Paper", (0, 0.099, h / 2), (0.164, 0.434, h * 0.93), porcelain, book)
        for side2 in [-1, 1]:
            box(
                "Leather",
                (side2 * 0.091, 0.058, h * 0.5),
                (0.019, 0.529, h),
                covers[j % 5],
                book,
                0.008,
            )
        for z in [0.091, 0.163, h - 0.093, h - 0.134, h * 0.62, h * 0.81]:
            box("Band", (0, -0.32, z), (0.177, 0.018, 0.021), brass, book, 0.006)
        for k in range(3):
            box(
                "Type",
                (0, -0.324, h * 0.66 + 0.039 * k),
                (0.106 - 0.021 * k, 0.013, 0.012),
                gold,
                book,
                0.003,
            )
    collection("Navigation")
    for j in range(4):
        x = 2.73 + 0.289 * j
        cyl("Chart", (x, 3.037, 2.565), 0.135, 0.972, porcelain, None, (pi / 2, 0, 0))
        cyl("Roll", (x, 2.55, 2.565), 0.086, 0.034, wood, None, facing)
        hoop("Rim", (x, 2.533, 2.565), 0.091, 0.011, brass, None, facing)
    lampstand = obj("Hurricane lantern", None, (3.156, 2.937, 0.406))
    for z, r, h, m in [
        (0.063, 0.362, 0.12, iron),
        (0.166, 0.289, 0.115, teal),
        (0.239, 0.297, 0.045, gold),
        (0.919, 0.343, 0.066, brass),
        (1.028, 0.229, 0.161, teal),
        (1.149, 0.176, 0.093, iron),
    ]:
        cyl("Housing", (0, 0, z), r, h, m, lampstand, edge=0.024)
    lens = material("Opal glass", "ffb445", 0.33, 0, 0, 0, 2.1)
    lathe(
        "Lantern",
        (0, 0, 0),
        [
            (0.241, 0.203, 0.203),
            (0.341, 0.254, 0.254),
            (0.416, 0.262, 0.262),
            (0.9, 0.192, 0.192),
        ],
        lens,
        lampstand,
    )
    for i in range(7):
        a = i * tau / 7
        line(
            "Guard",
            [
                (0.25 * cos(a), 0.25 * sin(a), 0.205),
                (0.287 * cos(a), 0.287 * sin(a), 0.386),
                (0.24 * cos(a), 0.24 * sin(a), 0.923),
            ],
            0.018,
            iron,
            lampstand,
        )
    hoop("Bail", (0, 0, 1.237), 0.142, 0.022, iron, lampstand, facing)
    lamp("Reading light", (3.116, 2.548, 1.062), (3, 3, 1), "ff9634", 65, 0.36, "POINT")
    lamp("Table light", (-2.73, 2.151, 2.249), (-3, 3, 1), "ffbd78", 60, 0.717)
    for j in range(5):
        h = rng(0.39, 0.93)
        vase = obj("Bottle", None, (3.853 + 0.311 * j, 2.91, 0.413))
        lathe(
            "Glaze",
            (0, 0, 0),
            [
                (h * z, r, r)
                for z, r in [
                    (0, 0.106),
                    (0.1, 0.151),
                    (0.59, 0.149),
                    (0.788, 0.067),
                    (0.919, 0.054),
                    (0.942, 0.087),
                    (1, 0.087),
                ]
            ],
            [teal, porcelain, verdigris][j % 3],
            vase,
        )
        cyl("Cork", (0, 0, h), 0.042, 0.144, wood, vase)
    # Thin cords tied to the jambs.
    for i in [-1, 1]:
        line(
            "String",
            [
                (2.4 * i, 3.071, 3.156),
                (3.36 * i, 2.821, 2.766),
                (4.29 * i, 2.934, 2.935),
                (5.16 * i, 3.072, 3.447),
            ],
            0.016,
            rope,
        )
else:
    # Brass bearing collars and rope guards at the far ends of the rail.
    for i in [-1, 1]:
        for h in [-0.326, -0.382, -0.597]:
            cyl("Clamp", (i * 1.73, 0, h), 0.109, 0.031, brass)
        line(
            "Cable",
            [
                (1.73 * i, 0.01, -0.454),
                (2.543 * i, 0.39, -0.654),
                (3.31 * i, 1.44, -0.69),
            ],
            0.016,
            iron,
        )
