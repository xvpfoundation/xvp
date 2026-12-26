from math import sqrt, asin, atan2
from mathutils import Euler


def blend(a, b, t):
    return tuple(x + (y - x) * t for x, y in zip(a, b))


def tint(a, t):
    return tuple(x * t for x in a)


def paint(name, rough, velvet=0, grain=0):
    m = material(name, "ffffff", rough, 0, grain, velvet)
    tree = m.node_tree
    color = tree.nodes.new("ShaderNodeVertexColor")
    color.layer_name = "Pigment"
    color.location = (-475, 365)
    tree.links.new(
        color.outputs["Color"], tree.nodes["Principled BSDF"].inputs["Base Color"]
    )
    return m


def pigment(o, colors):
    layer = o.data.color_attributes.new(
        name="Pigment", type="FLOAT_COLOR", domain="POINT"
    )
    layer.data.foreach_set("color", [v for c in colors for v in (*c, 1.0)])
    return o


def surface(label, fn, nu, nv, mat, parent, wrap=False, reverse=False, pattern=None):
    points = []
    faces = []
    colors = []
    for j in range(nv + 1):
        for i in range(nu + 1 - int(wrap)):
            u, v = i / nu, j / nv
            pt = fn(u, v)
            points.append(pt)
            if pattern:
                colors.append(pattern(u, v, pt))
            if j and (i or wrap):
                n = nu + 1 - int(wrap)
                b = len(points) - 1
                a = b - 1 if i else b + n - 1
                quad = (a - n, b - n, b, a)
                faces.append(quad[::-1] if reverse else quad)
    o = mesh(label, points, faces, mat, parent)
    if pattern:
        pigment(o, colors)
    return o


def weather(mat, amount, scale, stretch=(1, 1, 1), distortion=0.57):
    # Object-space grain stays attached to the asset during camera movement.
    nodes = mat.node_tree.nodes
    link = mat.node_tree.links.new
    uv = nodes.new("ShaderNodeTexCoord")
    mul = nodes.new("ShaderNodeVectorMath")
    mul.operation = "MULTIPLY"
    mul.inputs[1].default_value = stretch
    tex = nodes.new("ShaderNodeTexNoise")
    tex.inputs["Scale"].default_value = scale
    tex.inputs["Detail"].default_value = 5.1
    tex.inputs["Roughness"].default_value = 0.618
    tex.inputs["Distortion"].default_value = distortion
    link(uv.outputs["Generated"], mul.inputs[0])
    link(mul.outputs[0], tex.inputs[0])
    ramp = nodes.new("ShaderNodeValToRGB")
    for j in range(2):
        el = ramp.color_ramp.elements[j]
        el.position = 0.31 + 0.4 * j
        el.color = (*tint(mat.diffuse_color[:3], [1 - amount, 1 + 0.74 * amount][j]), 1)
    link(tex.outputs["Fac"], ramp.inputs[0])
    bs = nodes["Principled BSDF"]
    link(ramp.outputs[0], bs.inputs["Base Color"])
    bump = nodes.new("ShaderNodeBump")
    bump.inputs["Strength"].default_value = 0.22
    bump.inputs["Distance"].default_value = 0.022
    link(tex.outputs["Fac"], bump.inputs["Height"])
    link(bump.outputs[0], bs.inputs["Normal"])
    for j, o in enumerate([uv, mul, tex, ramp, bump]):
        o.location = (-1180 + 215 * j, 512)
    return mat
