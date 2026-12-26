"""Dense feather tracts attached to the same parametric surface as the facial rig."""

import numpy as np


def normalize_rows(v):
    return v / np.maximum(np.linalg.norm(v, axis=-1, keepdims=True), 1.0e-9)


def ribbons(name, positions, color, mat, parent, normals=None):
    # Three stations per fibre. Shared vertices along each strip give a continuous
    # highlight and keep the number of loops in the animated meshes manageable.
    count = len(positions)
    verts = positions.reshape(-1, 3)
    mesh_data = bpy.data.meshes.new(name)
    mesh_data.vertices.add(len(verts))
    mesh_data.vertices.foreach_set("co", np.ascontiguousarray(verts, dtype="f").ravel())
    mesh_data.loops.add(count * 8)
    pattern = np.array([0, 1, 3, 2, 2, 3, 5, 4], dtype=np.int32)
    loops = pattern + np.arange(count, dtype=np.int32)[:, None] * 6
    mesh_data.loops.foreach_set("vertex_index", loops.ravel())
    mesh_data.polygons.add(count * 2)
    mesh_data.polygons.foreach_set(
        "loop_start", np.arange(0, count * 8, 4, dtype=np.int32)
    )
    mesh_data.polygons.foreach_set("use_smooth", np.ones(count * 2, dtype=bool))
    mesh_data.update(calc_edges=True)
    mesh_data.materials.append(mat)
    layer = mesh_data.color_attributes.new(
        name="Pigment", type="FLOAT_COLOR", domain="POINT"
    )
    rgba = np.ones((count, 6, 4), dtype="f")
    rgba[:, :, :3] = (
        color[:, None, :] * np.array([0.78, 0.76, 0.98, 1.0, 1.14, 1.18])[None, :, None]
    )
    layer.data.foreach_set("color", rgba.ravel())
    if normals is not None:
        mesh_data.normals_split_custom_set_from_vertices(
            np.repeat(normals.astype("f"), 6, axis=0)
        )
    return obj(name, mesh_data, (0, 0, 0), parent)


def groom(skin, nu, nv, parent, face, mum):
    # Each bird has a persistent seed. Hair never respawns between cuts.
    gen = np.random.default_rng(42 + 31 * int(face) + int(mum))
    n = 123000 if face else 69300
    u = gen.random(n)
    v = gen.uniform(0.009, 0.998, n)
    # Spend more fibres on the cheeks and chest facing the camera.
    u[: n // 3] = gen.uniform(0.23, 0.77, n // 3)
    a = tau * (u - 0.5)
    h = v * 2 - 1
    d = np.abs(a)
    if face:
        orbit = np.hypot(
            (d - 0.472) / (0.228 if mum else 0.25),
            (h - 0.01) / (0.215 if mum else 0.252),
        )
        bill = np.hypot(a / 0.357, (h + 0.274) / 0.306)
        keep = (orbit > 1.035) & (bill > 0.944)
        u, v, a, d, h, orbit, bill = [x[keep] for x in (u, v, a, d, h, orbit, bill)]
    n = len(u)
    at = (v * nv).astype(int) * nu + (u * nu).astype(int)
    nxt = at + 1 - (((at + 1) % nu) == 0) * nu
    uvx = (u * nu % 1)[:, None]
    uvy = (v * nv % 1)[:, None]

    def bilinear(array):
        lo = array[at] * (1 - uvx) + array[nxt] * uvx
        hi = array[at + nu] * (1 - uvx) + array[nxt + nu] * uvx
        return lo * (1 - uvy) + hi * uvy

    co = np.empty(len(skin.data.vertices) * 3, "f")
    skin.data.vertices.foreach_get("co", co)
    co = co.reshape(-1, 3)
    color = np.empty(len(skin.data.vertices) * 4, "f")
    skin.data.color_attributes["Pigment"].data.foreach_get("color", color)
    pigment = bilinear(color.reshape(-1, 4)[:, :3])
    pos = bilinear(co)
    grid = co.reshape(nv + 1, nu, 3)
    da = normalize_rows(
        bilinear((np.roll(grid, -1, axis=1) - np.roll(grid, 1, axis=1)).reshape(-1, 3))
    )
    dh = normalize_rows(bilinear(np.gradient(grid, axis=0).reshape(-1, 3)))
    normal = normalize_rows(np.cross(da, dh))
    # A smooth comb around each eye joins the stream sweeping back to the ears.
    # Secondary waves group the tips into locks without a regular repeating row.
    clump = np.sin(47 * a + 7 * h + 1.63 * np.cos(13 * h - 4 * a)) * 0.6 + 0.4 * np.sin(
        23 * h + 17 * a
    )
    variance = gen.normal(0, 0.122, n)
    sweep = np.sin(a) * 0.38
    slope = -np.ones(n)
    soft = np.ones(n)
    if face:
        sweep = np.tanh(a * 3.1) * (1.13 - 0.32 * h)
        slope = -0.86 + 1.14 * h
        zone = np.exp(-(((orbit - 1.08) / 0.63) ** 2))
        sweep += np.sign(a) * zone * 0.53
        slope += zone * 2.7 * h
        # The crown is swept from the bill to the nape, the chin combed down.
        slope += 1.34 * np.exp(-((a / 0.82) ** 2)) * np.clip((h - 0.19) * 4.7, 0, 1)
        slope -= 1.59 * np.clip((d - 1.64) * 0.87, 0, 1)
        soft = np.clip((np.minimum(orbit, bill) - 0.89) * 1.48, 0.13, 1.0)
        soft *= 0.31 + 0.69 * np.clip(0.7 * d + 0.8 * np.abs(h), 0, 1)
        # A clipped tract lies below the mobile brow feathers.
        soft *= 1 - 0.71 * np.exp(
            -(((h - 0.374) / 0.128) ** 2) - ((d - 0.491) / 0.323) ** 4
        )
    comb = normalize_rows(
        da * (sweep + variance + 0.19 * clump)[:, None]
        + dh * (slope + 0.23 * np.sin(19 * a + 16 * h) + variance)[:, None]
    )
    side = normalize_rows(np.cross(comb, normal))
    pick = gen.random(n)
    extent = soft * (0.82 if mum else 1.0) * (0.92 + 0.19 * clump)
    length = extent * (0.014 + 0.037 * pick**1.58 + 0.016 * (pick > 0.966))
    height = extent * (
        0.0038 + 0.009 * pick + gen.uniform(0, 0.004, n) + 0.009 * (pick > 0.974)
    )
    width = gen.uniform(0.00039, 0.00131, n) * (0.68 + 0.32 * soft)
    root = pos - normal * 0.00069
    tip = pos + comb * length[:, None] + normal * height[:, None]
    mid = (
        pos
        + comb * (length * 0.438)[:, None]
        + normal * (height * 0.87)[:, None]
        + side * (0.041 * length * clump)[:, None]
    )
    axis = side * width[:, None]
    stations = np.stack(
        (
            root - axis,
            root + axis,
            mid - 0.68 * axis,
            mid + 0.68 * axis,
            tip - 0.032 * axis,
            tip + 0.032 * axis,
        ),
        axis=1,
    )
    light = normalize_rows(
        normal + side * gen.normal(0.0, 0.123, (n, 1)) - comb * 0.082
    )
    dye = pigment * (gen.uniform(0.79, 1.13, (n, 1)) + 0.088 * clump[:, None])
    print("Groomed", n, "fibres on", skin.name)
    if face:
        # Only fibres on the inside cheek need the animated contact shape keys.
        inside = (pos[:, 0] * (-1 if mum else 1) > 0.317) & (h < 0.6)
        for subset, label in [(~inside, "Face and nape"), (inside, "Cheek down")]:
            coat = ribbons(
                label, stations[subset], dye[subset], tufts, parent, light[subset]
            )
        return coat
    return ribbons("Breast down", stations, dye, tufts, parent, light)


def barbs(o, name, base, end, bow, span, normal, width, depth, shade):
    # The vanes arch away from the shaft and separate at weathered tips.
    gen = np.random.default_rng(132 + int(10007 * abs(end.x + end.y + end.z)))
    rows = 145 if name in ("Swept crown", "Flight feather") else 64
    sign, face, z = np.meshgrid(
        [-1.0, 1.0], [-1.0, 1.0], np.linspace(0.019, 0.982, rows)
    )
    sign = sign.reshape(-1, 1)
    face = face.reshape(-1, 1)
    z = z.reshape(-1, 1) + gen.uniform(-0.002, 0.002, sign.shape)
    ext = gen.uniform(0.976, 1.116, sign.shape)
    tilt = gen.uniform(0.098, 0.148, sign.shape)
    gap = 0.12 * np.clip(np.sin(89 * z + sign * 3.9) - 0.83, 0.0, 1.0) * 6.0

    def place(f):
        t = z + (1.0 - z) * tilt * f
        r = np.sin(pi * (0.056 + 0.943 * t)) ** 0.61 * (1.15 - 0.39 * t)
        p = (
            np.array(base)
            + t * np.array(end - base)
            + np.array(bow) * (4 * t * (1 - t))
        )
        u = f * (ext - gap)
        return p + r * (
            np.array(span) * width * sign * u
            + np.array(normal)
            * face
            * (0.00068 + depth * np.sqrt(np.maximum(0.001, 1.0 - u * u)) + 0.0024 * f)
        )

    a, b, c = place(0.026), place(0.51), place(1.0)
    ax = np.array((end - base).normalized())[None, :] * gen.uniform(
        0.00039, 0.00118, sign.shape
    )
    strands = np.stack(
        (a - ax, a + ax, b - 0.7 * ax, b + 0.7 * ax, c - 0.09 * ax, c + 0.09 * ax),
        axis=1,
    )
    col = np.array(shade) * (gen.uniform(0.71, 1.49, sign.shape) * (0.64 + 0.76 * z))
    normals = normalize_rows(face * np.array(normal) + sign * np.array(span) * 0.29)
    ribbons("Barbs", strands, col, tufts, o, normals)
    for side in (-1, 1):
        path = []
        for j in range(17):
            t = 0.031 + 0.956 * j / 16
            r = sin(pi * (0.056 + 0.943 * t)) ** 0.61 * (1.15 - 0.39 * t)
            p = (
                base.lerp(end, t)
                + bow * (4 * t * (1 - t))
                + normal * (depth * r * side)
            )
            path.append((*p, 0.98 - 0.91 * t))
        line("Rachis", path, 0.0023, shaft_mat, o)


def eye_lights(nt, bs, coord):
    # Reflect the porthole, a smaller warm bounce, and a cool strip of sky in
    # curved corneal coordinates. Eyelids occlude all three along their own edges.
    move = nt.nodes.new("ShaderNodeVectorMath")
    move.operation = "SUBTRACT"
    nt.links.new(coord, move.inputs[0])
    move.location = (-1240, -887)
    prev = None
    for j, (cx, cy, r, aspect, radiance, falloff) in enumerate(
        [
            (-0.204, 0.341, 0.158, 1.092, (2.43, 2.13, 1.78, 1), 0.29),
            (-0.204, 0.341, 0.42, 1.13, (0.165, 0.125, 0.095, 1), 0.97),
            (0.242, -0.147, 0.052, 1.01, (1.89, 2.09, 2.58, 1), 0.43),
            (0.09, -0.42, 0.51, 2.78, (0.026, 0.061, 0.099, 1), 0.96),
            (0.13, 0.39, 0.66, 1.88, (0.045, 0.079, 0.153, 1), 0.89),
        ]
    ):
        y = -725 - 300 * j
        scale = nt.nodes.new("ShaderNodeVectorMath")
        scale.operation = "MULTIPLY"
        scale.inputs[1].default_value = (1, aspect, 1)
        nt.links.new(move.outputs[0], scale.inputs[0])
        distance = nt.nodes.new("ShaderNodeVectorMath")
        distance.operation = "DISTANCE"
        distance.inputs[1].default_value = (cx, cy * aspect, 0)
        nt.links.new(scale.outputs[0], distance.inputs[0])
        edge = nt.nodes.new("ShaderNodeMapRange")
        edge.interpolation_type = "SMOOTHERSTEP"
        nt.links.new(distance.outputs["Value"], edge.inputs[0])
        for socket, v in zip(list(edge.inputs)[1:5], [r * (1 - falloff), r, 1.0, 0.0]):
            socket.default_value = v
        add = nt.nodes.new("ShaderNodeMixRGB")
        add.blend_type = "ADD"
        add.inputs[1].default_value = (0, 0, 0, 1)
        add.inputs[2].default_value = radiance
        nt.links.new(edge.outputs[0], add.inputs[0])
        if prev is not None:
            nt.links.new(prev, add.inputs[1])
        prev = add.outputs[0]
        for k, node in enumerate([scale, distance, edge, add]):
            node.location = (-1020 + 207 * k, y)
    nt.links.new(prev, bs.inputs["Emission Color"])
    bs.inputs["Emission Strength"].default_value = 0.94
    return move.inputs[1]


def weave(material, cloth, nu, nv):
    # Keep weave direction in garment coordinates as the fabric twists.
    uv = cloth.data.attributes.new("Twill", "FLOAT_VECTOR", "POINT")
    i = np.arange(nu * (nv + 1))
    uv.data.foreach_set(
        "vector",
        np.stack(((i % nu) / nu, (i // nu) / nv, np.zeros_like(i)), axis=1)
        .astype("f")
        .ravel(),
    )
    nt = material.node_tree
    bs = nt.nodes["Principled BSDF"]
    coord = nt.nodes.new("ShaderNodeAttribute")
    coord.attribute_name = "Twill"
    coord.location = (-1200, -620)
    threads = []
    for j in range(2):
        proj = nt.nodes.new("ShaderNodeVectorMath")
        proj.operation = "DOT_PRODUCT"
        proj.inputs[1].default_value = (
            (tau * 307, tau * 11, 0) if j == 0 else (-tau * 307, tau * 17, 0)
        )
        wave = nt.nodes.new("ShaderNodeMath")
        wave.operation = "SINE"
        nt.links.new(coord.outputs["Vector"], proj.inputs[0])
        nt.links.new(proj.outputs["Value"], wave.inputs[0])
        proj.location = (-969, -579 - j * 240)
        wave.location = (-771, -579 - j * 240)
        threads.append(wave)
    textile = nt.nodes.new("ShaderNodeMath")
    textile.operation = "MULTIPLY"
    textile.location = (-573, -653)
    for j, thread in enumerate(threads):
        nt.links.new(thread.outputs[0], textile.inputs[j])
    bump = nt.nodes.new("ShaderNodeBump")
    bump.location = (-264, -391)
    bump.inputs["Strength"].default_value = 0.22
    bump.inputs["Distance"].default_value = 0.00069
    nt.links.new(textile.outputs[0], bump.inputs["Height"])
    nt.links.new(bs.inputs["Normal"].links[0].from_socket, bump.inputs["Normal"])
    nt.links.new(bump.outputs[0], bs.inputs["Normal"])
    dye = nt.nodes.new("ShaderNodeValToRGB")
    dye.location = (-362, -744)
    for j, value in enumerate([0.901, 1.103]):
        dye.color_ramp.elements[j].color = (*tint(material.diffuse_color[:3], value), 1)
    nt.links.new(textile.outputs[0], dye.inputs[0])
    nt.links.new(dye.outputs[0], bs.inputs["Base Color"])
