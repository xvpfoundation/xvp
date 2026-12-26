"""Build and render editable Blender sets. Frame 1 is the first frame of the master."""

import bpy, math, sys, random
from math import sin, cos, pi, tau, exp, radians
from mathutils import Vector
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
WORK = ROOT / ".tools/night-signal/blender"
SCENES = ROOT / "artifacts/Night-Signal-Scenes"
random.seed(576)
rng = random.uniform
args = sys.argv[sys.argv.index("--") + 1 :]
shot = args[0]
eight = "--8k" in args
if eight:
    WORK = ROOT / ".tools/night-signal/eight"
proofs = [int(a) for a in args[1:] if a.isdigit()]
span = {
    "Memory": (61, 180),
    "Below": (181, 288),
    "Lantern": (289, 444),
    "Perch": (445, 576),
    "Listen": (685, 744),
    "Return": (1009, 1296),
    "Beacon": (1, 60),
    "Call": (577, 684),
    "Answer": (745, 864),
    "Tide": (865, 1008),
    "Home": (1297, 1440),
    "Cover": (1169, 1169),
}
first, last = span[shot]
bpy.ops.wm.read_factory_settings(use_empty=True)
S = bpy.context.scene
S.name = shot
R = S.render
R.engine = "BLENDER_EEVEE"
R.resolution_x, R.resolution_y, R.resolution_percentage = (
    (7680, 4320, 100) if eight else (3840, 2160, 100)
)
R.fps = 24
R.film_transparent = True
R.image_settings.file_format = "PNG"
R.image_settings.color_mode = "RGBA"
R.image_settings.compression = 17 if eight else 15
R.use_motion_blur = True
R.motion_blur_shutter = 0.46
S.eevee.taa_render_samples = 4
S.eevee.shadow_ray_count = 2
S.eevee.shadow_step_count = 6
S.frame_start, S.frame_end = first, last
S.view_settings.view_transform = "AgX"
S.view_settings.look = "AgX - Medium High Contrast"
S.world = bpy.data.worlds.new("Sky bounce")
S.world.color = (0.32, 0.42, 0.67)


def sat(x):
    return min(1.0, max(0.0, x))


def ease(t, a, b):
    v = sat((t - a) / (b - a))
    return v * v * (3 - 2 * v)


def pulse(t, a, w):
    return exp(-(((t - a) / w) ** 2))


def rgb(code):
    return tuple((int(code[i : i + 2], 16) / 255.0) ** 2.2 for i in [0, 2, 4])


def material(name, color, rough=0.52, metal=0.0, grain=0.0, velvet=0.0, emit=0.0):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    m.diffuse_color = (*rgb(color), 1.0)
    tree = m.node_tree
    bs = tree.nodes.get("Principled BSDF")
    fields = bs.inputs
    fields["Base Color"].default_value = m.diffuse_color
    fields["Roughness"].default_value = rough
    fields["Metallic"].default_value = metal
    fields["Sheen Weight"].default_value = velvet
    if emit:
        fields["Emission Color"].default_value = m.diffuse_color
        fields["Emission Strength"].default_value = emit
    if grain:
        noise = tree.nodes.new("ShaderNodeTexNoise")
        noise.location = (-570, 40)
        noise.inputs["Scale"].default_value = grain
        noise.inputs["Detail"].default_value = 2.0
        bump = tree.nodes.new("ShaderNodeBump")
        bump.location = (-290, 40)
        bump.inputs["Strength"].default_value = 0.215
        bump.inputs["Distance"].default_value = 0.011
        tree.links.new(noise.outputs["Fac"], bump.inputs["Height"])
        tree.links.new(bump.outputs[0], fields["Normal"])
    return m


def collection(name):
    global C
    C = bpy.data.collections.new(name)
    S.collection.children.link(C)


def obj(name, data=None, loc=(0, 0, 0), parent=None, rot=(0, 0, 0)):
    o = bpy.data.objects.new(name, data)
    C.objects.link(o)
    o.parent = parent
    o.location = loc
    o.rotation_euler = rot
    if data is None:
        o.empty_display_size = 0.078
    return o


def mesh(name, verts, faces, mat, p=None, loc=(0, 0, 0), smooth=True, rot=(0, 0, 0)):
    data = bpy.data.meshes.new(name)
    data.from_pydata(verts, [], faces)
    data.materials.append(mat)
    if smooth:
        data.polygons.foreach_set("use_smooth", [True] * len(faces))
    return obj(name, data, loc, p, rot)


def bevel(o, amount):
    if amount:
        b = o.modifiers.new("Soft edge", "BEVEL")
        b.width = amount
        b.segments = 3
        b.harden_normals = True
    return o


def box(name, loc, size, mat, p=None, rounding=0.015, rot=(0, 0, 0)):
    x, y, z = [a * 0.5 for a in size]
    v = [(a, b, c) for c in (-z, z) for a, b in [(-x, -y), (x, -y), (x, y), (-x, y)]]
    return bevel(
        mesh(
            name,
            v,
            [(3, 2, 1, 0), (4, 5, 6, 7)]
            + [(i, (i + 1) % 4, (i + 1) % 4 + 4, i + 4) for i in range(4)],
            mat,
            p,
            loc,
            False,
            rot,
        ),
        rounding,
    )


def lathe(name, loc, profile, mat, p=None, n=48, rot=(0, 0, 0), smooth=True):
    v = []
    f = []
    for j, (z, x, y) in enumerate(profile):
        for i in range(n):
            angle = tau * i / n
            v.append((x * cos(angle), y * sin(angle), z))
            if j:
                a = (j - 1) * n + i
                b = (j - 1) * n + (i + 1) % n
                f.append((a, b, b + n, a + n))
    f += [tuple(reversed(range(n))), tuple(range(len(v) - n, len(v)))]
    return mesh(name, v, f, mat, p, loc, smooth, rot)


def ball(name, loc, r, mat, p=None, rot=(0, 0, 0), n=40):
    angles = [
        -0.5 * pi + 0.001 + (pi - 0.002) * i / (n // 2) for i in range(n // 2 + 1)
    ]
    return lathe(
        name,
        loc,
        [(sin(a) * r[2], cos(a) * r[0], cos(a) * r[1]) for a in angles],
        mat,
        p,
        n,
        rot,
    )


def cyl(name, loc, r, h, mat, p=None, rot=(0, 0, 0), edge=0.006, n=48):
    return bevel(
        lathe(name, loc, [(-h * 0.5, r, r), (h * 0.5, r, r)], mat, p, n, rot, False),
        edge,
    )


def line(name, points, r, mat, p=None, loop=False):
    data = bpy.data.curves.new(name, "CURVE")
    data.dimensions = "3D"
    data.bevel_depth = r
    data.bevel_resolution = 3
    data.resolution_u = 10
    data.use_fill_caps = True
    spline = data.splines.new("BEZIER")
    spline.bezier_points.add(len(points) - 1)
    for bp, co in zip(spline.bezier_points, points):
        bp.co = co[:3]
        bp.handle_left_type = bp.handle_right_type = "AUTO"
        if len(co) > 3:
            bp.radius = co[3]
    spline.use_cyclic_u = loop
    data.materials.append(mat)
    return obj(name, data, parent=p)


def hoop(name, loc, r, t, mat, p=None, rot=(0, 0, 0)):
    o = line(
        name,
        [(r * cos(a * pi / 6), r * sin(a * pi / 6), 0) for a in range(12)],
        t,
        mat,
        p,
        True,
    )
    o.location = loc
    o.rotation_euler = rot
    return o


def aim(o, target):
    o.rotation_euler = (Vector(target) - o.location).to_track_quat("-Z", "Y").to_euler()


def lamp(name, loc, target, color, watts, size, kind="AREA", shadow=False):
    l = bpy.data.lights.new(name, kind)
    l.energy = watts
    l.color = rgb(color)
    l.use_shadow = shadow
    if kind == "AREA":
        l.shape = "DISK"
        l.size = size
    if kind == "POINT":
        l.shadow_soft_size = size
    if kind == "SUN":
        l.angle = size
    o = obj(name, l, loc)
    aim(o, target)
    return o


def key(o, frame, *names):
    for name in names:
        o.keyframe_insert(data_path=name, frame=frame)


def shoot(frame, pos, target, zoom, focus=None):
    cam.location = pos
    aim(cam, target)
    cam.data.lens = 36 * zoom * 9 / 16
    if focus is not None:
        cam.data.dof.use_dof = True
        cam.data.dof.aperture_fstop = 1.6
        cam.data.dof.focus_distance = focus
        key(cam.data.dof, frame, "focus_distance")
    key(cam, frame, "location", "rotation_euler")
    key(cam.data, frame, "lens")


collection("Photography")
cam = obj("Camera", bpy.data.cameras.new("Prime"))
cam.data.clip_start = 0.03
cam.data.clip_end = 1200
S.camera = cam
brass = material("Honey brass", "db9239", 0.27, 0.72, 36)
gold = material("Pale gold", "ffe6a3", 0.27, 0.64)
iron = material("Blue iron", "193244", 0.32, 0.68, 51)
wood = material("Cherry wood", "93402a", 0.43, 0, 63)
teal = material("Marine enamel", "14656a", 0.3, 0.24, 42)
light = material("Lamp light", "ffbd5b", 0.26, 0, 0, 0, 4)
facing = (pi / 2, 0, 0)


def run(file):
    path = Path(__file__).with_name(file + ".py")
    exec(compile(path.read_text(), str(path), "exec"), globals())


if shot in ["Memory", "Perch", "Listen", "Return", "Cover"]:
    run("keepers")
elif shot == "Below":
    run("cottage")
elif shot == "Lantern":
    run("musicbox")
else:
    run("tower")
if eight:
    S.eevee.motion_blur_max = 174
    if shot in ("Beacon", "Call", "Answer", "Tide", "Home"):
        # Full camera format. Only shade pixels inside the tower's swept bounds.
        bounds = {
            "Beacon": (0.253, 0.416, 0.223, 0.769),
            "Call": (0.299, 0.465, 0.302, 0.832),
            "Answer": (0.179, 0.451, 0.181, 0.842),
            "Tide": (0.428, 0.589, 0.289, 0.89),
            "Home": (0.226, 0.382, 0.063, 0.647),
        }
        R.border_min_x, R.border_max_x, R.border_min_y, R.border_max_y = bounds[shot]
SCENES.mkdir(parents=True, exist_ok=True)
WORK.mkdir(parents=True, exist_ok=True)
S.frame_set(first)
R.filepath = "//frames/" + shot + "-"
if "--save" in args:
    bpy.context.preferences.filepaths.save_version = 0
    bpy.ops.wm.save_as_mainfile(filepath=str(SCENES / (shot + ".blend")), compress=True)
if proofs:
    R.resolution_percentage = 25 if "--full" not in args else 100
    for f in proofs:
        S.frame_set(f)
        folder = "proof"
        if "--orbit" in args:
            folder = "orbit"
            cam.animation_data_clear()
            cam.data.dof.use_dof = False
            cam.location = (3.91, -3.69, 2.1)
            aim(cam, (0, 0, 1.12))
        R.filepath = str(WORK / folder / f"{f:04}.png")
        bpy.ops.render.render(write_still=True)
elif "--animation" in args:
    R.filepath = str(WORK / "frames") + "/"
    for arg in args:
        if arg.startswith("--from="):
            S.frame_start = int(arg.split("=")[1])
        if arg.startswith("--through="):
            S.frame_end = int(arg.split("=")[1])
    bpy.ops.render.render(animation=True)
