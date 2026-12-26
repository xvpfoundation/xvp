run("plumage")
S.eevee.use_raytracing = True
S.eevee.fast_gi_method = "AMBIENT_OCCLUSION_ONLY"
S.eevee.fast_gi_distance = 0.351
S.eevee.fast_gi_resolution = "2"
S.eevee.fast_gi_ray_count = 3
S.eevee.fast_gi_step_count = 8
S.eevee.motion_blur_max = 87
S.eevee.taa_render_samples = 6
actors = []


def bird(mum):
    collection("Mum" if mum else "Kit")
    root = obj("Placement")
    body = obj("Breath", parent=root)
    plumage(body, mum, False)
    head = obj("Gaze", None, (0, -0.071, 1.31 if mum else 1.221), body)
    skull, fluff = plumage(head, mum, True)
    samples = {}
    actors.append((root, body, head, skull, fluff, samples))
    crown(head, mum)
    eyes = [eye_rig(head, i, mum) for i in [-1, 1]]
    jaw, palate = beak(head, mum)
    wings = []
    feet = []
    for i in [-1, 1]:
        feet.append(webbed_foot(root, i, mum))
        wings.append(wing_rig(body, i, mum))
    k = int(mum)
    side = 1 if mum else -1
    tails = [kerchief(body, k, side)]
    crest = [o for o in head.children if o.name.startswith("Crest root")]
    primaries = [
        [
            p
            for wrist in wing.children
            if wrist.name.startswith("Wrist")
            for p in wrist.children
            if p.name.startswith("Primary root")
        ]
        for wing in wings
    ]
    for frame in range(first, last + 1):
        s = (frame - 1) / 24
        memory = shot == "Memory"
        solo = shot in ["Listen", "Perch"]
        hug = ease(s, 6.085, 6.427) if memory else 0.0
        turn = ease(s, 5.75, 6.364) if memory else ease(s, 47.58, 48.484)
        rest = ease(s, 6.16, 6.447) if memory else ease(s, 48.12, 48.491)
        if shot == "Cover":
            hug = 0.83
            rest = 0.0
        lift = sin(3.21 * s + k * 1.67)
        leap = pulse(s, 44.74, 0.146) + 0.36 * pulse(s, 45.16, 0.124)
        hop = pulse(s, 6.26 if memory else 48.34, 0.235)
        if memory:
            u = sat((s - 6.085) / 0.342)
            hop = 4.0 * u * (1.0 - u)
        fly = (1 - ease(s, 42.01, 44.97)) if not memory else 0.0
        flap = cos(17 * (s - 42.55))
        airborne = brake = drive = bank = lean = 0.0
        # Accelerate through the power stroke. The wing pauses briefly at the top.
        phase = 17 * (s - 42.15) + 0.152 * sin(4.23 * (s - 42.15))
        flutter = sin(phase + 0.153 * cos(phase))
        if shot == "Return":
            # Pose at each film frame. Acceleration changes before the feet hit the rail.
            def arc(start, end):
                u = sat((s - start) / (end - start))
                return 4.0 * u * (1.0 - u)

            leap = arc(44.55, 44.958) + 0.265 * arc(45.073, 45.263)
            hop = arc(48.119, 48.55)
            hug = ease(s, 48.119, 48.55)
            if mum:
                airborne = 1.0 - ease(s, 44.64, 44.958)
                brake = pulse(s, 44.704, 0.265)
                drive = 1.0 - ease(s, 44.753, 45.226)
                bank = 0.207 * sin(3.21 * (s - 42.29)) * airborne
                lean = 0.826 * (1.0 - ease(s, 44.14, 44.78)) - 0.127 * brake
        eye = max(
            rest,
            pulse(s, 4.52 if mum else 3.24, 0.088),
            pulse(s, 46.21 if mum else 45.25, 0.094),
        )
        # A parent anticipates the lean. Kit closes the eyes a beat later.
        if mum and (memory or shot == "Return"):
            eye = max(eye, ease(s, 6.087, 6.352) if memory else ease(s, 48.036, 48.333))
        if mum:
            pos = (
                0.95 - 0.309 * hug + 5.51 * fly,
                6.2 * fly,
                fly * (1.12 - 0.069 * flap),
            )
            call = sum(
                pulse(s, a, w)
                for a, w in [
                    (3, 0.203),
                    (3.75, 0.259),
                    (5.27, 0.37),
                    (45, 0.216),
                    (47.25, 0.398),
                ]
            )
            bend = 0.071 * call - 0.106 * pulse(s, 44.98, 0.14)
            yaw = -0.44 + 0.35 * rest - 0.29 * fly
            roll = -0.121 - 0.18 * hug + 0.035 * lift
            pitch = 0.135 - 0.246 * call + 0.104 * rest
            spread = (
                0.061
                + (1.17 + 0.77 * flap) * (1 - ease(s, 44.8, 45.6)) * (not memory)
                + 0.34 * pulse(s, 46.73, 0.32)
            )
            if memory:
                u = sat((s - 5.837) / 0.319)
                pos = (0.95 - 0.242 * ease(s, 5.837, 6.156), 0, 0.317 * u * (1 - u))
                bend += -0.052 * pulse(s, 6.19, 0.093)
            if shot == "Return":
                time_left = max(0.0, 44.95833 - s)
                q = time_left / 2.95833
                # Dive, flare by pitching the chest up, extend both feet, absorb impact.
                height = (
                    1.83 * q
                    - 0.57 * pulse(s, 43.68, 0.46)
                    + 0.205 * pulse(s, 44.58, 0.27)
                )
                height *= min(1.0, time_left / 0.181)
                height += airborne * (0.084 * cos(phase + 1.19) + 0.18)
                pos = (
                    0.95 + 9.47 * q**1.54 - 0.203 * ease(s, 47.93, 48.255),
                    11.8 * q**1.39,
                    max(0.0, height) + 0.081 * arc(47.93, 48.255),
                )
                pitch += (
                    0.068 * airborne - 0.168 * brake + 0.136 * pulse(s, 45.049, 0.101)
                )
                roll += 0.24 * bank
                yaw = -0.54 + 0.45 * rest - 0.14 * airborne
                spread = (
                    0.064
                    + drive * (1.281 - 0.688 * flutter + 0.155 * brake)
                    + 0.231 * pulse(s, 46.73, 0.32)
                )
                bend += -0.099 * pulse(s, 45.04, 0.086) + 0.026 * pulse(s, 45.19, 0.144)
                eye = max(eye, 0.96 * pulse(s, 45.012, 0.077))
            gaze = -0.025 * (1 - rest)
            browlift = 0.007
        else:
            glance = ease(s, 19.51, 20.05) - ease(s, 22.07, 22.93)
            intake = ease(s, 28.5, 29.03) - ease(s, 29.18, 29.68)
            listen = ease(s, 29.7, 30.36) if solo else 0
            eye = max(eye, pulse(s, 22.04, 0.159), pulse(s, 29.41, 0.138))
            pos = (-0.815 + 0.348 * hug, -0.096, 0.233 * leap + 0.089 * hop)
            call = (
                0.74 * pulse(s, 5.636, 0.18)
                + 0.82 * pulse(s, 45.73, 0.24)
                + 0.62 * pulse(s, 46.69, 0.128)
                + 0.37 * intake
            )
            bend = (
                0.067 * call
                - 0.066 * glance
                - 0.068 * pulse(s, 44.49, 0.112)
                + 0.055 * intake
            )
            yaw = (
                0.496
                + 0.394 * pulse(s, 43.32, 0.81)
                + 0.13 * sin(1.93 * s) * (1 - rest)
                - 0.42 * rest
            )
            pitch = (
                -0.221
                + 0.276 * rest
                - 0.051 * lift
                - 0.09 * pulse(s, 43.12, 1.2)
                + 0.113 * (1 - rest) * (not solo)
            )
            roll = 0.078 + 0.186 * hug + 0.033 * lift
            spread = 0.062 + 1.12 * leap + 0.52 * call + 0.18 * hop
            gaze = 0.029 * (1 - rest)
            browlift = 0.024 * call
            if shot == "Return":
                # Follow the inbound flight, crouch, jump and settle.
                yaw += 0.126 * (1.0 - ease(s, 43.98, 44.97))
                pitch += -0.128 * pulse(s, 44.47, 0.289) + 0.106 * pulse(
                    s, 45.036, 0.11
                )
                bend += (
                    -0.09 * pulse(s, 45.014, 0.078)
                    - 0.077 * pulse(s, 48.061, 0.078)
                    - 0.046 * pulse(s, 48.61, 0.124)
                )
                spread += 0.251 * pulse(s, 44.72, 0.163)
                yaw += 0.256 * (1.0 - rest) - 0.27 * airborne
            if solo:
                yaw = 0.229 + 0.42 * glance + 0.19 * listen + 0.04 * lift
                roll = 0.079 + 0.16 * glance + 0.269 * listen
                pitch = (
                    -0.041
                    + 0.307 * glance
                    - 0.158 * intake
                    + 0.173 * pulse(s, 29.48, 0.142)
                    - 0.125 * listen
                )
                gaze = 0.016 + 0.019 * glance + 0.013 * listen
                browlift = 0.027 * glance + 0.024 * listen
        if (memory or shot == "Return") and turn > 0:
            # Turn cheek to cheek before closing the distance between the eyes.
            yaw = (1.0 - turn) * yaw + turn * (-0.083 if mum else 0.076)
            if not mum:
                pitch += 0.084 * (turn - rest)
                bend -= 0.027 * pulse(s, 6.481 if memory else 48.596, 0.132)
        if shot == "Cover":
            yaw = -0.262 if mum else 0.304
            pitch = 0.028 if mum else -0.09
            roll = -0.161 if mum else 0.153
            gaze = -0.008 if mum else 0.012
            call = 0.082 if mum else 0.31
        # Small deliberate gaze shifts lead the larger movements.
        if memory:
            yaw += (-0.154 if mum else 0.167) * (1 - turn)
            gaze += (-0.016 if mum else 0.015) * (1 - turn)
        if solo:
            eye = max(eye, 0.997 * pulse(s, 19.68, 0.084))
            gaze += 0.027 * (ease(s, 19.31, 19.53) - ease(s, 21.67, 21.78))
            yaw += 0.082 * (ease(s, 19.44, 20.18) - ease(s, 21.99, 22.58))
        if shot == "Return":
            gaze += (-0.018 if mum else 0.019) * (1 - turn)
        if solo:
            eye = max(eye, 0.152 * glance + 0.114 * pulse(s, 29.514, 0.413))
            if shot == "Perch":
                reach = ease(s, 19.791, 20.693) - ease(s, 21.13, 22.047)
                bend -= 0.067 * reach
                roll += 0.152 * reach
                yaw += 0.117 * reach
                pitch += 0.074 * reach
        # Small saccades precede head turns. Keep both eyes on a common target.
        ey = 0.0
        if memory:
            beat = pulse(s, 3.98 if mum else 4.18, 0.259)
            pitch += (-0.042 if mum else 0.06) * beat
            browlift += 0.023 * beat
            gaze += (-0.022 if mum else 0.018) * (
                ease(s, 3.85, 3.948) - ease(s, 4.61, 4.708)
            )
            ey = (-0.062 if mum else 0.064) * (1 - turn)
        if solo:
            lower = ease(s, 19.37, 19.48) - ease(s, 21.92, 22.07)
            ey = -0.183 * lower + 0.089 * ease(s, 29.61, 29.73)
            gaze += 0.025 * (ease(s, 22.01, 22.14) - ease(s, 22.58, 22.68))
            gaze += 0.037 * (ease(s, 29.59, 29.69) - ease(s, 30.23, 30.35))
            browlift += 0.026 * pulse(s, 30.27, 0.311)
            pitch -= 0.036 * pulse(s, 30.27, 0.276)
        if shot == "Return":
            ey = (-0.089 if mum else 0.104) * (1 - turn)
            if not mum:
                # After the first squeeze Kit steals a look up, then snuggles back in.
                peek = ease(s, 50.333, 50.805) - ease(s, 51.477, 51.938)
                eye *= 1 - 0.783 * peek
                ey += 0.124 * peek
                gaze += 0.080 * peek
                browlift += 0.026 * peek
                pitch -= 0.149 * peek
                yaw += 0.187 * peek
                bend += 0.025 * peek
            elif s > 50.0:
                pitch += 0.063 * pulse(s, 51.638, 0.397)
            if mum:
                # Brief look down for the landing before picking up Kit again.
                ey -= 0.136 * pulse(s, 44.31, 0.312)
                gaze += 0.024 * pulse(s, 44.33, 0.337)
            else:
                eye = max(eye, 0.88 * pulse(s, 44.774, 0.078))
        breeze = (0.041 if memory else 0.087) * (1 - 0.67 * rest)
        for j, r in enumerate(crest):
            flow = s * 5.36 + 0.263 * j + 1.92 * k
            gust = (
                (
                    pulse(s, 44.892 + 0.011 * j, 0.133)
                    - 0.59 * pulse(s, 45.087 + 0.007 * j, 0.125)
                )
                if shot == "Return"
                else 0
            )
            r.rotation_euler = (
                breeze * (0.42 * sin(flow) + 0.17 * sin(1.81 * flow))
                + 0.063 * gust
                + 0.039 * call
                - 0.077 * drive,
                0.018 * sin(flow * 0.73),
                0.46 * breeze * sin(flow * 0.823) + 0.075 * gust,
            )
            key(r, frame, "rotation_euler")
        root.location = pos
        root.scale = (1.16,) * 3 if mum else (1.0,) * 3
        key(root, frame, "location")
        body.location.z = 0.014 * lift + bend * 0.55 + 0.604 * (1.0 - cos(lean))
        body.location.y = 0.604 * sin(lean)
        body.rotation_euler = (lean, bank, -0.51 * airborne)
        key(body, frame, "rotation_euler")
        body.scale = (1.0 - bend * 0.39, 1.0 - bend * 0.32, 1.0 + bend * 0.53)
        key(body, frame, "location", "scale")
        settle = 0
        if memory or shot == "Return":
            at = 6.424 if memory else 48.545
            settle = ease(s, at - 0.373, at + 0.076)
            # Mum offers her cheek first. Kit tips into the last part of the movement.
            offer = ease(s, at - 0.715, at - 0.087) if mum else settle
            press = pulse(s, at + 0.118, 0.13)
            roll = (1 - offer) * roll + offer * (
                (-0.294 if mum else 0.187) + 0.027 * sin((s - at) * 2.87)
            )
            pitch += (-0.104 if not mum else -0.161) * offer + 0.079 * press
            head.location.z = (
                (1.31 if mum else 1.221)
                + (-0.068 if mum else 0.027) * offer
                - 0.023 * press
            )
            if shot == "Return":
                # A small answering rub, offset in time from Mum to Kit.
                rub = pulse(s, 49.42 if mum else 49.81, 0.409)
                pitch += (-0.042 if mum else 0.052) * rub
                head.location.z += (-0.018 if mum else 0.023) * rub
            body.rotation_euler.y = (-0.066 if mum else 0.049) * offer
            key(body, frame, "rotation_euler")
            # Keep the inside wing swept back as their shoulders come together.
        # Small birds keep the head steadier than the trunk in flight.
        if mum and shot == "Return":
            head.location.z -= 0.028 * airborne * cos(phase + 1.12)
        head.location.x = 0.162 * roll
        head.rotation_euler = (pitch - lean, roll - bank * 0.67, yaw + 0.51 * airborne)
        key(head, frame, "rotation_euler", "location")
        if (memory and s > 5.76) or (shot == "Return" and s > 47.84) or shot == "Cover":
            samples[frame] = (
                root.matrix_basis.copy() @ body.matrix_basis.copy(),
                head.matrix_basis.copy(),
            )
        jaw.rotation_euler.x = 0.396 * call
        key(jaw, frame, "rotation_euler")
        palate.value = call
        key(palate, frame, "value")
        for controls in eyes:
            blink(
                controls,
                head,
                mum,
                frame,
                eye,
                gaze,
                pitch,
                browlift,
                0.039 + 0.123 * glance if solo else 0.024,
                ey,
            )
        for i, wing in enumerate(wings):
            direction = i * 2 - 1
            wing.rotation_euler = (
                0.06 + 0.16 * hop,
                -direction * spread,
                direction * 0.086 * lift,
            )
            if shot == "Return" and mum:
                # The leading edge twists before the primaries come through on the upstroke.
                lag = sin(phase - 0.58)
                wing.rotation_euler = (
                    0.06 - 0.73 * lean + 0.24 * drive * lag,
                    -direction * spread,
                    direction
                    * (
                        0.086 * lift
                        + 0.342 * drive * lag
                        - 0.201 * brake
                        + 0.584 * pulse(s, 44.991, 0.239)
                    ),
                )
                wing.scale = (
                    1.0,
                    1.0 + 0.117 * drive,
                    1.0 + drive * (0.274 + 0.069 * lag),
                )
                for part in wing.children:
                    if part.name.startswith("Scapulars"):
                        part.scale.z = 1 - 0.231 * drive
                        key(part, frame, "scale")
                wrist = next(
                    part for part in wing.children if part.name.startswith("Wrist")
                )
                wrist.rotation_euler = (
                    0.041 * drive * lag,
                    direction * (0.152 * lag + 0.024) * drive,
                    0.027 * direction * drive,
                )
                wrist.scale = (1.0, 1.0 + 0.157 * drive, 1.0 + 0.191 * drive)
                key(wrist, frame, "rotation_euler", "scale")
            if solo:
                stroke = ease(s, 19.795, 20.702) - ease(s, 21.04, 21.861)
                wing.rotation_euler.z += direction * (0.47 + 0.09 * lift)
                wing.rotation_euler.x += 0.151
                if direction == 1:
                    wing.rotation_euler.y -= 0.496 * stroke
                    wing.rotation_euler.x -= 0.52 * stroke
                    wing.rotation_euler.z -= 0.497 * stroke
            if shot == "Return" and mum and direction == -1:
                # The near wing folds behind Kit as Mum leans down.
                hugwing = ease(s, 47.51, 48.22)
                wing.rotation_euler.y += 0.742 * hugwing
                wing.rotation_euler.x += 0.457 * hugwing
                wing.rotation_euler.z += 0.39 * hugwing
            if direction == -side:
                wing.rotation_euler.x += 0.43 * settle
                wing.rotation_euler.y += direction * 0.072 * settle
            for j, feather in enumerate(primaries[i]):
                p = (j - 4) * 0.25
                fan = (drive + 0.47 * brake) if mum else 0.46 * leap
                feather.rotation_euler = (
                    p * (0.079 * fan + 0.014 * call),
                    direction
                    * (0.067 * fan * sin(phase - 0.103 * j) + 0.019 * p * call),
                    direction * p * 0.041 * fan,
                )
                key(feather, frame, "rotation_euler")
            key(wing, frame, "rotation_euler", "scale")
            feet[i].rotation_euler.x = 0.073 + 0.38 * (fly if mum else leap)
            if shot == "Return":
                foot = feet[i]
                foot.location.y = -0.023 + 0.623 * sin(lean) - 0.084 * brake
                foot.location.z = 0.087 + 0.269 * lean - 0.044 * brake
                foot.rotation_euler.x = (
                    0.073 + 1.036 * lean - 0.311 * brake + 0.271 * leap * (not mum)
                )
                key(foot, frame, "location")
            key(feet[i], frame, "rotation_euler")
        for j, tail in enumerate(tails):
            tail.rotation_euler = (
                0.39 + 0.12 * sin(s * 4 + j) + 0.13 * pulse(s, 44.85, 0.324),
                -side * (0.57 + j * 0.47 + 0.173 * sin(s * 3.89 + j)),
                0.12 * lift,
            )
            tail.rotation_euler.x += drive * (0.84 + 0.127 * flutter)
            key(tail, frame, "rotation_euler")


solo = shot in ["Listen", "Perch"]
memory = shot == "Memory"
if not solo:
    bird(True)
bird(False)
if not solo:
    nuzzle(actors)
collection("The gallery" if not memory else "The windowsill")
cyl(
    "Handrail",
    (0, 0, -0.221),
    0.241,
    9,
    brass if not memory else wood,
    None,
    (0, pi / 2, 0),
    0.015,
    96,
)
for j in [-1, 1]:
    cyl("Flange", (j * 1.73, 0, -0.221), 0.261, 0.12, iron, None, (0, pi / 2, 0))
    cyl("Upright", (j * 1.73, 0, -0.71), 0.079, 0.94, iron)
if memory:
    # Open porthole to the animated seascape
    ring = lathe(
        "Cabin",
        (0, 3.54, 1.56),
        [(0, 1.99, 1.99), (0, 9, 9)],
        wood,
        None,
        128,
        facing,
        False,
    )
    ring.data.polygons[-2].material_index = 1
    ring.data.polygons[-1].material_index = 1
    import bmesh

    bm = bmesh.new()
    bm.from_mesh(ring.data)
    bmesh.ops.delete(
        bm, geom=[face for face in bm.faces if len(face.verts) > 4], context="FACES"
    )
    bm.to_mesh(ring.data)
    bm.free()
    for i in range(3):
        hoop(
            "Porthole",
            (0, 3.39, 1.56),
            2.02 + i * 0.14,
            0.072,
            [brass, teal, gold][i],
            None,
            facing,
        )
    for i in range(20):
        a = tau * i / 20
        ball(
            "Rivet",
            (2.16 * cos(a), 3.318, 1.56 + 2.16 * sin(a)),
            (0.04, 0.023, 0.04),
            gold,
            n=16,
        )
run("interior")
if shot in ["Perch", "Return"]:
    run("feather")
collection("Light rig")
S.world.color = (0.187, 0.255, 0.40)
# The cool reflected light under the bill undulates with the water.
if shot in ("Perch", "Listen", "Return"):
    sea = lamp("Water bounce", (-0.4, -1.7, -1.04), (0, 0, 1.3), "6dcaff", 23, 2.4)
    for f in range(first, last + 4, 3):
        t = (f - 1) / 24
        sea.data.energy = 17 + 4.3 * sin(3.14 * t) + 1.2 * sin(7.21 * t)
        key(sea.data, f, "energy")

if shot == "Return":
    lamp("Flight path", (5, 2, 7), (4, 6, 2), "ffdeb2", 1196, 5.4)
    lamp("Sky light", (7, 10, 5), (5, 5, 1), "6ddfff", 1126, 4.7)
lamp("Amber key", (-3, -4, 4), (0, 0, 1), "ffdcad", 217, 3.65, shadow=True)
lamp("Bounce", (3, -3, 1.5), (0, 0, 0.7), "fbc9bd" if memory else "b2ceff", 62, 4.2)
lamp(
    "Rim",
    (2, 1.31, 2.6),
    (0, 0, 1.2),
    "ffd98a" if memory else "5ce5ff",
    246,
    2.35,
    shadow=True,
)
lamp("Sunset", (-2.51, 0.94, 2.5), (0, 0, 1), "ff9e43", 281, 1.87)
lamp("Sky", (0, 0, 5), (0, 0, 1.1), "ffdc87" if memory else "a2c2ff", 61, 4)
for frame in range(first, last + 2, 3):
    s = (frame - 1) / 24
    approach = ease(s, 46.55, 50.31)
    target = Vector((0.037, 0, 1.135 + 0.16 * approach))
    dist = (
        5.1 - 0.129 * (s - 2.5)
        if memory
        else (5.66 - 0.161 * (s - 42)) * (1 - approach)
        + (3.81 - 0.17 * ease(s, 49.0, 54)) * approach
    )
    if solo:
        target = Vector((-0.211 - 0.238 * ease(s, 21, 24), 0, 1.11))
        dist = 4.75 - 0.156 * (s - 18)
    if shot == "Listen":
        target = Vector((-0.424, -0.171, 1.29))
        dist = 3.12 - 0.228 * (s - 28.5)
    pos = target + Vector(
        (
            dist * (0.157 * sin(s * 0.58) if not memory else (s - 2.5) * 0.049),
            -dist,
            0.37 + 0.095 * cos(s * 0.72),
        )
    )
    if shot == "Return":
        sweep = 1.0 - ease(s, 42.31, 44.98)
        flare = pulse(s, 44.494, 0.642)
        target.z += 0.422 * sweep + 0.226 * flare
        target.x += 0.56 * sweep + 0.141 * flare
        pos.y -= 0.692 * sweep + 1.14 * flare
    if shot == "Cover":
        target = (0.05, 0, 1.09)
        pos = (0.19, -4.67, 1.61)
        dist = 4.67
        cam.data.shift_x = -0.173
    shoot(frame, pos, target, 1.71, dist - 0.326)
cam.data.dof.aperture_fstop = {
    "Listen": 2.47,
    "Perch": 1.83,
    "Cover": 2.11,
    "Return": 1.63,
}.get(shot, 1.52)
if shot == "Listen":
    R.use_border = True
    R.border_min_x, R.border_max_x = 0.065, 0.729
