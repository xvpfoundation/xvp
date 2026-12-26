"""Surface modelling for the two keepers. Units are in the chick's local space."""

run("surfaces")
run("groom")
down = paint("Down • undercoat", 0.78, 0.093, 383)
tufts = paint("Down • guard filaments", 0.73, 0.15)
wingmat = paint("Layered vanes", 0.54, 0.085, 99)
billmat = paint("Horn • striated keratin", 0.39, 0, 87)
eyeskin = paint("Warm eyelid", 0.64, 0.075, 141)
ink = material("Kohl", "11101e", 0.46)
umber = material("Bill seam", "421817", 0.54)
rose = material("Tongue", "bc4950", 0.53)
honey = material("Gape", "fa9b21", 0.43)
shaft_mat = material("Feather spine", "36435b", 0.48, 0, 115, 0.14)
navy = rgb("10192b")
blue = rgb("284569")
cream = rgb("fff2d6")
knits = [
    material("Saffron twill", "e8890a", 0.64, 0, 121, 0.2),
    material("Ocean twill", "245691", 0.68, 0, 128, 0.21),
]
piping = [
    material("Marigold edge", "ffc344", 0.67),
    material("Denim edge", "5896c6", 0.67),
]


def dome(a, h, mum):
    # Polar cross sections have a broad cheek, a tapered chin and a receding forehead.
    rr = sqrt(max(0.000001, 1 - h * h))
    cheek = exp(-(((h + 0.315) / 0.38) ** 2))
    x = (0.503 if mum else 0.529) * rr * (1 + 0.127 * cheek - 0.062 * h) * sin(a)
    z = (0.512 if mum else 0.497) * h
    y = -(0.46 if mum else 0.473) * rr * cos(a) + 0.049 * h + 0.021 * h * h
    d = abs(a)
    y -= 0.053 * cheek * pulse(d, 0.56, 0.52) + 0.027 * pulse(h, 0.33, 0.23) * pulse(
        d, 0.46, 0.39
    )
    y += 0.021 * pulse(h, 0.041, 0.217) * pulse(d, 0.455, 0.25)
    return (x, y, z)


def breast(a, h, mum):
    z = 0.609 + h * 0.547
    r = sqrt(max(0.0001, 1 - h * h)) * (1.0 - 0.255 * h)
    x = (0.389 if mum else 0.422) * r * sin(a)
    y = (
        -0.409 * r * cos(a)
        + 0.036
        - 0.091 * h
        + 0.091 * pulse(h, -0.6, 0.47) * max(0, -cos(a))
    )
    return (x, y, z)


def coat_color(a, h, pt, face, mum):
    d = abs(a)
    base = blend(navy, blue, 0.12 + 0.71 * ease(h, -0.38, 1.0))
    if face:
        # Pale, heart-shaped facial mask wraps around the cheekbones.
        edge = 0.54 - 0.538 * pow(abs(d - 0.563), 1.69) - 0.197 * pulse(d, 0, 0.151)
        edge -= 0.51 * ease(d, 1.122, 1.555)
        boundary = min(edge - h, 1.428 - d - 0.28 * (h + 0.17), h + 0.961)
        fuzz = 0.012 * sin(47 * d + 17 * h) + 0.012 * sin(94 * d + 33 * h)
        mask = ease(boundary + fuzz, -0.032, 0.039)
        facecolor = blend(
            rgb("c2b9ae") if mum else rgb("c6c4bd"),
            cream,
            0.96 - 0.5 * ease(d, 0.69, 1.5),
        )
        facecolor = blend(
            facecolor,
            rgb("ec9363"),
            0.74 * pulse(h, -0.267, 0.154) * pulse(d, 0.726, 0.247),
        )
        facecolor = tint(
            facecolor,
            1
            - 0.38 * pulse(h, 0.089, 0.29) * pulse(d, 0.47, 0.25)
            - 0.25 * ease(-h, 0.553, 1),
        )
        return blend(base, facecolor, mask)
    edge = 1.193 - 0.38 * h + 0.02 * sin(28 * h)
    return blend(
        base,
        tint(cream, 0.79 + 0.21 * cos(a)),
        ease(edge - d, -0.046, 0.058) * (1.0 - ease(h, 0.13, 0.41)),
    )


def plumage(parent, mum, face):
    fn = dome if face else breast

    def point(u, v):
        return fn(tau * (u - 0.5), 1.99998 * v - 0.99999, mum)

    def color(u, v, pt):
        return coat_color(tau * (u - 0.5), 2 * v - 1, pt, face, mum)

    nu, nv = 320, 160
    skin = surface(
        "Facial contour" if face else "Breast and mantle",
        point,
        nu,
        nv,
        down,
        parent,
        True,
        False,
        color,
    )
    fur = groom(skin, nu, nv, parent, face, mum)
    return skin, fur


def quill(name, base, end, bow, span, width, depth, shade, parent):
    base, end, bow, span = map(Vector, (base, end, bow, span))
    normal = span.cross(end - base).normalized()
    depth *= 0.509 if name == "Swept crown" else 0.68
    # Rotate each flight feather and crest from its own planted root.
    if name in ("Swept crown", "Flight feather"):
        parent = obj(
            "Crest root" if name == "Swept crown" else "Primary root",
            None,
            base,
            parent,
        )
        end = end - base
        base = Vector((0, 0, 0))

    def loft(u, t):
        r = sin(pi * (0.056 + 0.943 * t)) ** 0.61 * (1.15 - 0.39 * t)
        p = base.lerp(end, t) + bow * (4 * t * (1 - t))
        return p + r * (width * cos(tau * u) * span + depth * sin(tau * u) * normal)

    def paint_vane(u, t, p):
        shaft = exp(-((cos(tau * u) / 0.051) ** 2))
        return tint(
            shade,
            (
                0.56
                + 0.61 * t
                + 0.21 * shaft
                + 0.054 * sin(t * 93 + 6 * abs(cos(tau * u)))
            ),
        )

    o = surface(name, loft, 36, 32, wingmat, parent, True, True, paint_vane)
    barbs(o, name, base, end, bow, span, normal, width, depth, shade)
    return o


def crown(head, mum):
    for j in range(-4, 5):
        d = j / 4
        reach = 1 - abs(d) ** 1.62
        start = (d * 0.269, -0.195 + 0.072 * d * d, 0.381 - 0.054 * d * d)
        end = (
            d * 0.336 - 0.107 + 0.026 * sin(j * 4),
            0.213 + 0.136 * reach + 0.025 * sin(j * 2.7),
            0.39 + (0.079 if mum else 0.192) * reach + 0.023 * cos(4 * j),
        )
        quill(
            "Swept crown",
            start,
            end,
            (-0.034, 0.005, 0.078),
            (0.98, 0, -0.32 * d),
            0.064,
            0.015,
            blend(navy, blue, 0.46 + 0.35 * rng(0, 1)),
            head,
        )
    for i in [-1, 1]:
        for j in range(5):
            z = -0.08 - 0.034 * j
            quill(
                "Nape",
                (0.447 * i, 0.02, z),
                (0.372 * i, 0.454 - 0.027 * j, z - 0.061),
                (0.056 * i, 0, 0.011),
                (0, 0, 1),
                0.061,
                0.026,
                blend(navy, blue, 0.17 + 0.11 * j),
                head,
            )


def eye_rig(head, side, mum):
    # An iris is shaded on the cornea itself. It cannot pop off the face on a turn.
    cornea = material("Cornea", "fff4d8", 0.22)
    nt = cornea.node_tree
    bs = nt.nodes["Principled BSDF"]
    bs.inputs["Specular IOR Level"].default_value = 0.21
    coord = nt.nodes.new("ShaderNodeAttribute")
    coord.attribute_name = "Iris space"
    shift = nt.nodes.new("ShaderNodeVectorMath")
    shift.operation = "DISTANCE"
    nt.links.new(coord.outputs["Vector"], shift.inputs[0])
    shift.inputs[1].default_value = (0.0, 0.0, 0.0)
    wheel = nt.nodes.new("ShaderNodeValToRGB")
    ramp = wheel.color_ramp
    ramp.elements.remove(ramp.elements[1])
    for j, (d, c) in enumerate(
        [
            (0.0, "070815"),
            (0.589, "090718"),
            (0.637, "733921"),
            (0.741, "c87a36"),
            (0.813, "5e2919"),
            (0.846, "1a121e"),
            (0.888, "1a1220"),
            (0.91, "e3c5a6"),
        ]
    ):
        el = ramp.elements.new(d) if j else ramp.elements[0]
        el.color = (*rgb(c), 1)
    nt.links.new(shift.outputs["Value"], wheel.inputs[0])
    # Radial fibres attached to the iris track the animated look direction.
    center = nt.nodes.new("ShaderNodeVectorMath")
    center.operation = "SUBTRACT"
    nt.links.new(coord.outputs["Vector"], center.inputs[0])
    unit = nt.nodes.new("ShaderNodeVectorMath")
    unit.operation = "NORMALIZE"
    nt.links.new(center.outputs[0], unit.inputs[0])
    noise = nt.nodes.new("ShaderNodeTexNoise")
    noise.inputs["Scale"].default_value = 31
    noise.inputs["Detail"].default_value = 3
    nt.links.new(unit.outputs[0], noise.inputs[0])
    contrast = nt.nodes.new("ShaderNodeMapRange")
    for socket, value in zip(list(contrast.inputs)[1:5], [0.29, 0.71, 0.46, 1.49]):
        socket.default_value = value
    nt.links.new(noise.outputs[0], contrast.inputs[0])
    band = nt.nodes.new("ShaderNodeMath")
    band.operation = "LESS_THAN"
    nt.links.new(shift.outputs["Value"], band.inputs[0])
    band.inputs[1].default_value = 0.84
    mix = nt.nodes.new("ShaderNodeMixRGB")
    mix.blend_type = "MULTIPLY"
    nt.links.new(band.outputs[0], mix.inputs[0])
    nt.links.new(wheel.outputs[0], mix.inputs[1])
    nt.links.new(contrast.outputs[0], mix.inputs[2])
    nt.links.new(mix.outputs[0], bs.inputs["Base Color"])
    for j, node in enumerate([center, unit, noise, contrast, band, mix]):
        node.location = (-1170 + 188 * j, -271 if node != band else -74)

    coord.location = (-855, 111)
    shift.location = (-650, 111)
    wheel.location = (-408, 111)

    def eyept(x, z, extra=0):
        a = side * 0.472 + x * (0.228 if mum else 0.25)
        h = 0.01 + z * (0.215 if mum else 0.252) + 0.024 * side * x
        pt = Vector(dome(a, h, mum))
        outward = Vector((0.4 * side, -0.92, 0.026))
        return pt + outward * (
            0.003 + 0.043 * max(0, 1 - x * x - z * z) ** 0.79 + extra
        )

    o = surface(
        "Cornea",
        lambda u, v: eyept(cos(tau * u) * v, sin(tau * u) * v),
        72,
        30,
        cornea,
        head,
        True,
        True,
    )
    attribute = o.data.attributes.new("Iris space", "FLOAT_VECTOR", "POINT")
    for j, value in enumerate(attribute.data):
        angle = tau * (j % 72) / 72
        r = (j // 72) / 30
        value.vector = (cos(angle) * r, sin(angle) * r * 1.064, 0)
    if side == -1 and shot in ("Listen", "Perch"):
        # Keep the near pupil sharp as Kit dips to the feather or tilts toward the sky.
        cam.data.dof.focus_object = obj("Near eye focus", None, eyept(0, 0), head)
    glints = eye_lights(nt, bs, coord.outputs["Vector"])
    lids = []
    for upper in [-1, 1]:

        def lid(u, v, closed=0):
            x = -cos(pi * (0.0001 + 0.9998 * u))
            w = sqrt(max(0.0, 1 - x * x))
            blink = -0.218 * w + 0.209 * x * x * w
            z = (upper * w * (1.0 - closed) + closed * blink) * (
                1.0 - v
            ) + v * upper * 1.057 * w
            p = eyept(x, z, 0.006 + 0.003 * cos(pi * v))
            p += Vector((0.4 * side, -0.92, 0.026)) * (0.005 * (1 - v) + 0.003 * closed)
            return p

        def lidcolor(u, v, p):
            if upper == 1 and v < 0.122:
                return rgb("241923")
            return blend(
                rgb("cd9b72") if upper == 1 else rgb("e7b98e"), cream, 0.52 + 0.48 * v
            )

        shell = surface(
            "Upper lid" if upper == 1 else "Lower lid",
            lid,
            50,
            24,
            eyeskin,
            head,
            False,
            upper < 0,
            lidcolor,
        )
        shell.shape_key_add(name="Open")
        prev = shell.data.shape_keys.key_blocks[0]
        for j in range(1, 5):
            k = shell.shape_key_add(name="Sweep " + str(j))
            k.relative_key = prev
            for index, v in enumerate(k.data):
                v.co = lid((index % 51) / 50, (index // 51) / 24, j / 4)
            lids.append((k, j))
            prev = k
    brow = obj("Expression", None, dome(0.478 * side, 0.367, mum), head)
    arch = []
    for j in range(6):
        u = j / 5
        a = side * (0.289 + 0.398 * u)
        h = 0.323 + 0.083 * sin(pi * u) + 0.021 * (1 - u)
        p = Vector(dome(a, h, mum)) - brow.location
        arch.append((p.x, p.y - 0.014, p.z, [0.049, 0.71, 1.0, 0.77, 0.41, 0.006][j]))
    line("Brow", arch, 0.012 if mum else 0.014, navymat, brow)

    def rim(u, v, closed=0):
        x = -cos(pi * (0.01 + 0.98 * u))
        w = sqrt(1 - x * x)
        z = w * (1.0 - closed) + closed * (-0.218 * w + 0.209 * x * x * w)
        phi = tau * v
        return eyept(x, z, 0.022) + Vector(
            (0, 0.008 * cos(phi) * w, 0.012 * sin(phi) * w)
        )

    arc = surface("Lid edge", rim, 44, 10, ink, head)
    prev = arc.shape_key_add(name="Open")
    for j in range(1, 5):
        k = arc.shape_key_add(name="Close " + str(j))
        k.relative_key = prev
        for index, v in enumerate(k.data):
            v.co = rim(index % 45 / 44, (index // 45) / 10, j / 4)
        lids.append((k, j))
        prev = k
    return side, (shift.inputs[1], center.inputs[1]), glints, lids, brow


navymat = material("Blue-black feather", "1b2130", 0.71, 0.0, 0, 0.036)


def blink(controls, head, mum, frame, closed, gaze, pitch, browlift, worry, ey):
    side, offsets, glints, lids, brow = controls
    for offset in offsets:
        offset.default_value = (
            gaze * 3.35 - 0.039 * side,
            0.036 - 0.14 * pitch + ey,
            0.0,
        )
        key(offset, frame, "default_value")
    for k, j in lids:
        k.value = sat(4 * closed - j + 1)
        key(k, frame, "value")
    glints.default_value = (
        -0.116 * head.rotation_euler.z - 0.042 * side + 0.38 * gaze,
        0.133 * pitch + 0.084 * head.rotation_euler.y * side,
        0.0,
    )
    key(glints, frame, "default_value")
    h = 0.367 + browlift - 0.061 * closed
    brow.location = dome(0.478 * side, h, mum)
    brow.rotation_euler.y = side * (worry * 2.7 + 0.047)
    key(brow, frame, "location", "rotation_euler")


def beak(head, mum):
    # A puffin's laterally compressed upper bill curves down over the lower mandible.
    length = 0.365 if mum else 0.289

    def shell(u, v, lower=False):
        a = tau * u
        width = (
            (0.148 if mum else 0.132)
            * (1 - v**1.67) ** 0.63
            * (0.83 + 0.28 * sin(pi * v))
        )
        edge = -0.117 - 0.074 * sin(pi * v * 0.79) - 0.022 * v
        x = width * cos(a)
        y = -0.377 - length * v
        if lower:
            z = (
                edge
                - 0.015
                + min(0, sin(a)) * 0.084 * sin(pi * (0.125 + 0.874 * v)) ** 0.68
            )
            return x * 0.944, y + 0.012 * v, z + 0.002
        z = (
            edge
            + max(0, sin(a))
            * (0.226 if mum else 0.16)
            * sin(pi * (0.139 + 0.86 * v)) ** 0.72
        )
        return x, y, z

    def horn(u, v, p):
        stripe = v + 0.072 * sin(tau * u)
        c = blend(rgb("ffb727"), rgb("e74115"), ease(v, 0.44, 0.9))
        if mum:
            c = blend(rgb("294052"), c, ease(stripe, 0.44, 0.458))
            c = blend(c, rgb("ffcf57"), pulse(stripe, 0.453, 0.043))
            c = tint(
                c,
                1
                - 0.42 * pulse(stripe, 0.726, 0.012)
                - 0.39 * pulse(stripe, 0.813, 0.011),
            )
        else:
            c = blend(rgb("bc511d"), c, ease(stripe, 0.18, 0.412))
        return tint(c, 0.91 + 0.08 * sin(tau * u))

    surface("Culmen", shell, 64, 76, billmat, head, True, False, horn)
    jaw = obj("Hinge", None, (0, -0.403, -0.141), head)
    v = Vector(jaw.location)
    surface(
        "Mandible",
        lambda a, b: Vector(shell(a, b, True)) - v,
        52,
        48,
        billmat,
        jaw,
        True,
        False,
        lambda a, b, p: blend(rgb("e87714"), rgb("bf3210"), b),
    )
    for sign in (-1, 1):
        line(
            "Gape seam",
            [
                (*shell(0.5 if sign < 0 else 0, t), sin(pi * t) ** 0.54)
                for t in [0.14, 0.27, 0.39, 0.59, 0.79, 0.981]
            ],
            0.0058,
            umber,
            head,
        )
        line(
            "Cere",
            [
                (sign * 0.107, -0.526, -0.129, 0.66),
                (sign * 0.151, -0.503, -0.164, 1),
                (sign * 0.166, -0.472, -0.146, 0.21),
            ],
            0.024,
            honey,
            head,
        )
        line(
            "Naris",
            [
                (*shell(0.375 if sign < 0 else 0.125, t), r)
                for t, r in [(0.29, 0.19), (0.364, 1), (0.438, 0.04)]
            ],
            0.008,
            ink,
            head,
        )
    # Keep the tongue below the cutting edge even at the chick's shorter bill tip.
    ball(
        "Tongue",
        (0, -0.146 if mum else -0.118, -0.067),
        (0.052, 0.059, 0.016),
        rose,
        jaw,
    )

    def mouth(u, t, open_amount=0):
        # The dark lining joins the two inner edges along the full jaw hinge.
        t = 0.19 + 0.747 * sin(t * pi / 2)
        edge = Vector(shell(0, t))
        lower = Vector(shell(0, t, True))
        lower = Euler((0.396 * open_amount, 0, 0)).to_matrix() @ (lower - v) + v
        p = edge.lerp(lower, 0.5 - 0.5 * sin(tau * u))
        p.x = 0.928 * edge.x * cos(tau * u)
        p.y += 0.003
        return p

    throat = surface("Palate", mouth, 40, 26, umber, head, True)
    import bmesh

    bm = bmesh.new()
    bm.from_mesh(throat.data)
    bm.verts.ensure_lookup_table()
    bm.faces.new([bm.verts[-40 + i] for i in range(40)])
    bm.to_mesh(throat.data)
    bm.free()
    throat.shape_key_add(name="Rest")
    open_key = throat.shape_key_add(name="Open")
    for j, pt in enumerate(open_key.data):
        pt.co = mouth((j % 40) / 40, (j // 40) / 26, 1)
    return jaw, open_key


def wing_rig(body, i, mum):
    wing = obj("Shoulder", None, (i * 0.313, 0.025, 0.775), body)

    def contour(u, t):
        a = u * tau
        r = sin(pi * (0.048 + 0.95 * t)) ** 0.61
        return (
            i * (0.047 + 0.066 * sin(pi * t)) + 0.107 * cos(a) * r,
            0.278 * t * t + 0.202 * sin(a) * r,
            -0.618 * t + 0.075,
        )

    surface(
        "Scapulars",
        contour,
        44,
        26,
        wingmat,
        wing,
        True,
        True,
        lambda u, t, p: blend(navy, blue, 0.56 - 0.42 * t),
    )
    wrist = obj("Wrist", None, (0.137 * i, 0.021, -0.233), wing)
    for j in range(9):
        u = j / 8
        base = (0.117 * i, -0.102 + 0.236 * u, -0.184)
        tip = (
            0.082 * i,
            -0.063 + 0.598 * u,
            -0.514 - 0.296 * sin(0.34 + u * 2.91) + 0.025 * cos(31 * u),
        )
        quill(
            "Flight feather",
            Vector(base) - wrist.location,
            Vector(tip) - wrist.location,
            (0.042 * i, 0.017, -0.014),
            (0, 1, 0.144),
            0.064,
            0.034,
            blend(navy, blue, 0.42 + 0.181 * cos(j * 2.1)),
            wrist,
        )
    for row in range(3):
        for j in range(6 - row):
            u = j / (5 - row)
            z = 0.103 * row
            quill(
                "Covert",
                (0.149 * i, -0.109 + 0.196 * u, -0.026 - z),
                (
                    (0.18 - 0.022 * row) * i,
                    -0.124 + 0.311 * u + 0.08 * row,
                    -0.249 - z - 0.077 * sin(u * 3.14),
                ),
                (0.043 * i, 0.019, 0.017),
                (0, 1, 0.163),
                0.065,
                0.024,
                blend(navy, blue, 0.41 + 0.216 * sin(j * 6.45 + row * 2.48)),
                wing,
            )
    return wing


footmat = material("Bare tarsus", "d6631a", 0.51, 0, 76)
nail = material("Horn", "884429", 0.48)


def webbed_foot(root, side, mum):
    pivot = obj("Ankle", None, (side * 0.183, -0.016, 0.087), root)
    line(
        "Shank",
        [(0, 0.013, 0.131, 1.14), (0, 0.018, 0.036, 0.82), (0, -0.015, -0.021, 1)],
        0.067,
        footmat,
        pivot,
    )

    ball("Heel", (0, -0.003, -0.013), (0.084, 0.077, 0.063), footmat, pivot)

    # The web spans three toes and curls down over the round rail.
    def web(u, t):
        x = 2 * u - 1
        length = 0.194 - 0.035 * x * x - 0.034 * sin(2 * pi * u) ** 2
        y = -t * length + 0.017 * (1 - t)
        # Follow the convex surface underneath the foot, leaving room for the web.
        radius = 0.241 / (1.16 if mum else 1.0)
        z = (
            -0.029
            - (radius - sqrt(radius**2 - y * y))
            - 0.019 * t * t
            - 0.009 * sin(2 * pi * u) ** 2 * t
        )
        return x * (0.041 + 0.091 * t), y, z

    o = surface(
        "Web",
        web,
        32,
        14,
        billmat,
        pivot,
        False,
        True,
        lambda u, t, p: blend(rgb("c84d11"), rgb("ff961a"), t),
    )
    o.modifiers.new("Thickness", "SOLIDIFY").thickness = 0.021
    for j in range(3):
        path = [
            (*web(j / 2, t), r)
            for t, r in [
                (0, 1.44),
                (0.35, 1.12),
                (0.72, 0.93),
                (0.948, 0.72),
                (1, 0.57),
            ]
        ]
        line("Digit", path, 0.035, footmat, pivot)
        x, y, z = path[-1][:3]
        line(
            "Claw",
            [
                (x, y, z, 1),
                (x, y - 0.012, z - 0.02, 0.64),
                (x, y - 0.009, z - 0.044, 0.01),
            ],
            0.022,
            nail,
            pivot,
        )
    return pivot


def kerchief(body, k, side):
    scarf = obj("Neckerchief", None, (0, 0, 0.812), body)

    def wrap(u, t):
        a = tau * u
        dr = 0.024 * cos(3.41 * pi * t - 0.53 * sin(a)) + 0.027 * sin(pi * t)
        r = 0.421 - 0.061 * t + dr
        z = (
            -0.102
            + 0.196 * t
            - 0.079 * max(0, cos(a)) ** 4 * (1 - t)
            + 0.058 * side * sin(a) * cos(t * pi * 0.8)
        )
        return (r * sin(a), -0.061 - r * cos(a), z)

    cloth = surface("Folded twill", wrap, 256, 52, knits[k], scarf, True)
    weave(knits[k], cloth, 256, 52)
    # A running stitch, with a small variation in the thread tension.
    for j in range(103):
        arc = []
        for i in range(4):
            t = (j + 0.06 + 0.234 * i) / 103
            pt = Vector(wrap(t, 0.121 + 0.006 * sin(55 * t)))
            pt += Vector((sin(t * tau), -cos(t * tau), 0)) * (
                0.0011 + 0.0017 * sin(i * pi / 3)
            )
            arc.append((*pt, 0.55 + 0.45 * sin(i * pi / 3)))
        line("Topstitch", arc, 0.00198, piping[k], scarf)
    cloth.modifiers.new("Turnover", "SOLIDIFY").thickness = 0.029
    line("Piping", [wrap(j / 64, 0) for j in range(64)], 0.01, piping[k], scarf, True)
    line("Hem", [wrap(j / 64, 0.062) for j in range(64)], 0.004, piping[k], scarf, True)
    tail = obj("Tie", None, (side * 0.394, 0.091, 0.028), scarf)

    def fold(u, v):
        x = (u - 0.5) * 0.216 * (0.52 + 0.65 * sin(v * pi * 0.714))
        return (
            x,
            0.029 * sin(pi * (2 * u + 0.6 * v)) + 0.127 * v * v,
            -v * (0.506 - 0.116 * (1 - u)),
        )

    ribbon = surface("Silk", fold, 20, 20, knits[k], tail)
    ribbon.modifiers.new("Fold", "SOLIDIFY").thickness = 0.017
    line("Selvedge", [fold(j / 20, 0.94) for j in range(21)], 0.006, piping[k], tail)
    for i in [-1, 1]:
        hoop(
            "Knot",
            (side * 0.39, 0.036, 0.035),
            0.069,
            0.037,
            knits[k],
            scarf,
            (0.29, i * 0.35, 0.27),
        )
    return tail


def nuzzle(actors):
    # Compute opposing support points along a common normal. Work in world
    # coordinates so different head sizes and parent rotations are respected.
    import numpy as np

    def coords(o):
        data = np.empty(len(o.data.vertices) * 3, dtype=np.float32)
        o.data.vertices.foreach_get("co", data)
        return data.reshape(-1, 3)

    geometry = [coords(a[3]).astype("d") for a in actors]
    contact = 6.372 if shot == "Memory" else 48.503
    keys = [[], []]
    peaks = []
    for f in actors[0][-1]:
        t = (f - 1) / 24
        hold = 1.0 if shot == "Cover" else ease(t, contact - 0.17, contact + 0.018)
        mats = [a[-1][f][0] @ a[-1][f][1] for a in actors]
        points = [
            g @ np.array(m)[:3, :3].T + np.array(m)[:3, 3]
            for g, m in zip(geometry, mats)
        ]
        n = np.array(mats[0].translation - mats[1].translation)
        n /= np.linalg.norm(n)
        for j in range(14):
            a = points[0][np.argmin(points[0] @ n)]
            b = points[1][np.argmax(points[1] @ n)]
            gap = (a - b) @ n
            n = n + (a - b - gap * n) * (0.31 if j < 9 else 0.077)
            n /= np.linalg.norm(n)
        sink = hold * (
            0.033 + 0.017 * pulse(t, contact + 0.116, 0.129) + 0.004 * sin(t * 3.1)
        )
        if shot == "Cover":
            sink = 0.009
        shift = gap * hold + sink
        if gap < 0:
            shift = min(shift, gap + sink)
        peaks.append((f, gap, shift))
        for index, (root, body, head, skin, fur, samples) in enumerate(actors):
            toward = n * (-1 if not index else 1)
            offset = toward * shift * (0.52 if not index else 0.48)
            parent, local = samples[f]
            head.location = local.translation + parent.to_3x3().inverted() @ Vector(
                offset
            )
            key(head, f, "location")
            if hold == 0:
                continue
            local_plane = np.array(mats[index])[:3, :3].T @ toward
            keys[index].append(
                (f, local_plane, (geometry[index] @ local_plane).max(), sink)
            )
    # A continuous contact patch compresses both coats; a narrow raised edge
    # returns some volume to the down just outside the cheek contact.
    for index, (root, body, head, skin, fur, poses) in enumerate(actors):
        if not keys[index]:
            continue
        # Resolve the impact and rebound on every frame. Sample gentle breathing
        # more sparsely once the two birds have settled against each other.
        # Keep keys close as Kit changes the angle of the cheek for the upward look.
        samples = [
            pose
            for i, pose in enumerate(keys[index])
            if i < 18 or i % 6 == 0 or (1206 <= pose[0] <= 1254 and i % 2 == 0)
        ]
        if samples[-1][0] != keys[index][-1][0]:
            samples.append(keys[index][-1])
        for o in [skin, fur]:
            original = coords(o)
            o.shape_key_add(name="Rest")
            for j, (f, plane, d, sink) in enumerate(samples):
                depth = d - original @ plane
                w = 0.5 * sink
                amount = np.maximum(0.0, w - depth)
                bend = amount - 0.003 * np.exp(
                    -(((depth - w - 0.035) / 0.022) ** 2)
                ) * min(1, w / 0.019)
                if o == fur:
                    bend = np.maximum(bend, w - depth - 0.0029)
                co = original - bend[:, None] * plane / (plane @ plane)
                shape = o.shape_key_add(name="Contact " + str(f))
                shape.data.foreach_set(
                    "co", np.ascontiguousarray(co, dtype="f").ravel()
                )
                shape.value = 0.0
                key(shape, samples[j - 1][0] if j else f - 1, "value")
                shape.value = 1.0
                key(shape, f, "value")
                if j + 1 < len(samples):
                    shape.value = 0.0
                    key(shape, samples[j + 1][0], "value")
    print("Contact solved for", len(peaks), "frames")
