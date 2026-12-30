// Orthographic voxel stage. Packed terrain, grass, articulated boxes and particles
// all share the same unit strip. Only the animals and camera change every frame.
struct Frame {
    right: vec4f,
    up: vec4f,
    look: vec4f,
    focus: vec4f,
    lens: vec4f,
    clock: vec4f,
    effects: vec4f,
    west: vec4f,
    east: vec4f,
    porch: vec4f,
    chimney: vec4f,
    fox: vec4f,
    duck: vec4f,
    chick: vec4f,
    neighbor: vec4f,
    lower_falls: vec4f,
    upper_falls: vec4f,
    vent: vec4f,
    cave_lights: array<vec4f, 2>,
}

@group(0) @binding(0) var<uniform> scene: Frame;
@group(0) @binding(1) var plants: texture_2d_array<f32>;
@group(0) @binding(2) var roots: texture_2d<f32>;
@group(0) @binding(3) var point_filter: sampler;

struct Quad {
    @location(0) base: vec4f,
    @location(1) u: vec3f,
    @location(2) v: vec3f,
    @location(3) paint: vec3f,
    @location(4) sky: vec4f,
    @location(5) sun: vec4f,
}

struct Vertex {
    @builtin(position) clip: vec4f,
    @location(0) @interpolate(perspective, centroid) color: vec4f,
    @location(1) @interpolate(perspective, centroid) pos: vec3f,
    @location(2) @interpolate(perspective, centroid) uv: vec2f,
    @location(3) @interpolate(flat) material: i32,
    @location(4) @interpolate(flat) face: i32,
    @location(5) @interpolate(flat) flags: u32,
}

fn random(x: f32) -> f32 {
    return fract(sin(x) * 43758.5453);
}

fn hash(p: vec2f) -> f32 {
    var k = fract(p.xyx * vec3f(.1031, .1030, .0973));
    k += vec3f(dot(k, k.yzx + 33.33));
    return fract((k.x + k.y) * k.z);
}

fn line(x: f32, width: f32) -> f32 {
    return 1. - smoothstep(width * .42, width, abs(fract(x + .5) - .5));
}

fn river(y: f32, mode: f32) -> f32 {
    let t = mode * .9;
    return 70. + 14. * sin(y * .055 + t) + 9. * cos(y * .093 + t);
}

fn project(v: Vertex) -> Vertex {
    var result = v;
    var rel = v.pos - scene.focus.xyz;
    let phase = saturate(scene.clock.w * 1.65 - .65 * (v.pos.x + v.pos.y) / 288.);
    rel.z -= pow(1. - phase, 3.) * 21.;
    let x = dot(scene.right.xyz, rel);
    let y = dot(scene.up.xyz, rel) + scene.focus.w;
    let depth = .5 - dot(scene.look.xyz, rel) / 400.;
    result.clip = vec4f(vec2f(x, y) * scene.lens.xy + scene.lens.zw, depth, 1.);
    return result;
}

@vertex
fn terrain(q: Quad, @builtin(vertex_index) i: u32) -> Vertex {
    let night = scene.clock.z;
    let wind = scene.clock.y;
    var out: Vertex;
    out.material = i32(q.base.w) / 8;
    out.face = i32(q.base.w) % 8;
    out.flags = u32(fract(q.base.w) * 4.);
    // Only cut static scenery away from the porch. Articulated boxes (material 5)
    // must stay whole as a walker crosses the plane, even above the step height.
    if scene.right.w != 0. && out.material != 5 {
        let other = q.base.xyz + q.u + q.v;
        let ahead = select(max(q.base.y, other.y) < scene.up.w,
            min(q.base.x, other.x) > scene.up.w, scene.right.w > 0.);
        if ahead && max(q.base.z, other.z) > scene.look.w {
            out.clip = vec4f(0., 0., -1., 1.);
            return out;
        }
    }
    // The caldera and cave materials share a palette slot.
    if scene.effects.z > 0. && out.material == 20 && (out.flags & 1u) == 0u {
        out.material = -1;
    }
    let mat = out.material;
    // Use the less occluded diagonal when interpolating baked vertex light.
    let flip = q.sky.x + q.sky.w > q.sky.y + q.sky.z;
    let corner = i ^ select(0u, 1u, flip);
    let uv = vec2f(f32(corner & 1u), f32(corner >> 1u));
    out.uv = uv;
    out.pos = q.base.xyz + q.u * uv.x + q.v * uv.y;

    // The mineral reliefs are part of the static mesh. Keep their facets legible at night.
    if mat == 256 {
        let side = select(.55, 1., out.face == 2);
        let light = select(side, 1.13, out.face == 5) * mix(1., .81, night);
        out.color = vec4f(q.paint * (light / 255.), 1.);
        out.material = -2;
        return project(out);
    }

    if scene.effects.z > 0. && (mat == 3 || mat == 14) {
        out.pos.x += .14 * sin(wind * 1.64 + out.pos.y * .08 + out.pos.z * .07);
    }

    if mat >= 24 {
        let bend = sin(wind * 1.72 + q.paint.x) + .32 * sin(wind * 2.7 + q.paint.x * 1.21);
        out.pos += vec3f(.054, .022, 0.) * bend * q.paint.z * uv.y;
        if uv.y > 0. {
            for (var k = 0; k < 2; k++) {
                let actor = select(scene.fox.xyz, scene.neighbor.xyz, k == 1);
                let delta = out.pos.xy - actor.xy;
                let d = length(delta);
                if abs(out.pos.z - actor.z) < 4.5 && d < 6. && d > .01 {
                    out.pos += vec3f(delta * ((1. - d / 6.) * 1.35 * uv.y / d), 0.);
                }
            }
        }
        let light = q.paint.y * (.70 + .43 * uv.y);
        out.color = vec4f(light * mix(vec3f(1.), vec3f(.26, .39, .59), night), 1.);
    } else if mat == 5 {
        if out.face == 1 {
            // Lock the glint to the pupil as the head tilts, including mirrored islands.
            out.uv.x = select(1. - uv.x, uv.x, dot(q.u, scene.right.xyz) >= 0.);
        } else {
            // Orient the nap from the lower edge to the upper edge on either side.
            out.uv = select(uv, uv.yx, abs(q.u.z) > abs(q.v.z));
        }
        let sky = mix(.64, 1.04, q.sky[corner]);
        let sun = mix(.82, 1.06, q.sun[corner]);
        let lit = mix(sky * sun, mix(.56, .92, q.sky[corner]), night);
        let tint = mix(vec3f(1.02), vec3f(.61, .69, .90), night) * lit;
        out.color = vec4f(q.paint / 255. * tint, 1.);
    } else {
        let base = q.paint / 255.;
        let sky = q.sky[corner];
        let sun = q.sun[corner];
        let bounce = mix(vec3f(.116, .106, .112), vec3f(.495, .597, .728), pow(sky, .78));
        let ambient = bounce * select(.74, .985, out.face == 5);
        var day = base * (ambient + vec3f(1., .852, .61) * sun * .836);
        day += vec3f(.016, .027, .045);
        let moon = vec3f(.17, .29, .49) * sun + ambient * vec3f(.48, .62, .81);
        var blue = base * moon + vec3f(.012, .028, .064);
        if mat == 1 {
            day = mix(day, base * vec3f(.81, .94, .98) + vec3f(.027, .087, .115), .68);
            day *= vec3f(.95, .98, 1.);
            blue = mix(blue, vec3f(.017, .22, .29), .23) + vec3f(0., .074, .102);
        }
        if mat == 2 || mat == 19 {
            day = base * vec3f(1., 1., 1.1) + vec3f(.045, .013, .012);
            blue = vec3f(1., .732, .283) + (1. - base.g) * vec3f(0., .18, .19);
        }
        if mat == 20 && (out.flags & 1u) != 0u {
            day = base * .92;
            blue = base;
        }
        if mat == -1 {
            day = base + vec3f(.052,.023,.015);
            blue = base * 1.09 + vec3f(.055,.042,.062);
        }
        if mat == 15 {
            day = mix(day, base, .49);
        }
        out.color = vec4f(mix(day, blue, night), 1.);
    }
    return project(out);
}

@vertex
fn particles(@builtin(vertex_index) i: u32, @builtin(instance_index) n: u32) -> Vertex {
    let time = scene.clock.x;
    let wind = scene.clock.y;
    let night = scene.clock.z;
    let mode = scene.effects.x;
    let detail = scene.effects.y;
    let generated = scene.effects.z > 0.;
    let falls = scene.effects.w == 3.;
    let vent = scene.vent.z > 0.;
    let extra = generated && n >= 10u && n < 50u && !falls && !vent;
    let id = f32(n) + select(0.,210.,extra);
    let a = random(id + 1.);
    let b = random(id + 378.);
    let c = random(id + 448.);
    var life = fract(a + time * (.29 + .09 * b));
    var out: Vertex;
    out.uv = vec2f(f32(i & 1u), f32(i >> 1u));
    out.material = 4;
    var plane = out.uv - .5;
    var size = 1.;
    if n < 10u {
        let d = 8. * life * life + sin(life * 7. + time) * life * 2.;
        out.pos = scene.chimney.xyz + vec3f(d, b * 2. + life * 4., life * 26.);
        size = 1.4 + life * 4.9;
        let tint = mix(vec3f(.53, .57, .59), vec3f(.86, .89, .96), night);
        out.color = vec4f(tint, select(0., (1. - life) * .32, scene.chimney.z > 0.));
    } else if n < 50u && vent {
        life = fract(b + time * (.51 + .55 * c));
        let az = a * 6.283;
        let span = 3. + b * 5. + life * life * 9.;
        let lift = (9. + 21. * c) * life * (1. - life) * 4.;
        out.pos = scene.vent.xyz + vec3f(cos(az) * span, sin(az) * span, lift);
        size = (1. - life * .57) * (.41 + b * .81);
        out.color = vec4f(1., .37 + .54 * (1. - life), .086, sin(3.14159 * life));
    } else if id < 50. {
        let y = select(42., 94., n < 30u);
        let z = select(15., 23., n < 30u);
        life = fract(a + time * (1.28 + .6 * b));
        let crest = z + 1. + (2. + b * 4.) * life * (1. - life) * 4.;
        out.pos = vec3f(river(y, mode) + (c - .5) * 12., y - 1. - life * 4., crest);
        if generated {
            let foot = select(scene.upper_falls.xyz, scene.lower_falls.xyz, n < 30u);
            let rise = (2.5 + 6. * b) * life * (1. - life) * 4.;
            out.pos = foot + vec3f((c - .5) * 13., (a - .5) * 3., rise);
        }
        size = .13 + b * .44;
        out.color = vec4f(.93, 1., 1., .73 * sin(3.14159 * life) * (1. - .53 * night));
    } else {
        let snow = mode == 1.;
        let leaf = mode >= 3.;
        life = fract(a + wind * (.058 + .054 * b));
        let phase = time + id;
        let z = select(life, 1. - life, snow || leaf);
        out.pos = vec3f(b * 168. - 12., c * 168. - 12., 18. + z * select(74., 105., snow));
        out.pos += vec3f(5. * sin(phase * .88), 2. * cos(phase * .72), 0.);
        size = select(select(.67 + night * .37, 1.35, leaf), .9, snow);
        size *= (1. + .44 * cos(phase * 3.)) * (1. - detail * select(.55, .29, leaf));
        if leaf {
            let yaw = sin(phase) * 1.6;
            plane = mat2x2f(cos(yaw), sin(yaw), -sin(yaw), cos(yaw)) * (plane * vec2f(1., .68));
        }
        var sun = select(vec3f(.95, .88, .44), vec3f(.83, .91, .99), snow);
        if leaf {
            sun = select(vec3f(.95, .43, .10), vec3f(1., .52, .72), mode == 3.);
        }
        let glow = night * select(select(.8, .25, leaf), .04, snow);
        let tint = mix(sun, vec3f(.97, 1., .51), glow);
        let alpha = select(.31 + night * .64, .87, snow || leaf);
        out.color = vec4f(tint, alpha * sin(3.14159 * life) * (1. - detail * .34));
    }
    out.pos += (plane.x * scene.right.xyz + plane.y * scene.up.xyz) * size;
    out.color.a *= scene.clock.w;
    return project(out);
}

fn wave(p: vec2f, t: f32, radius: f32) -> f32 {
    let d = length(p);
    let d0 = abs(fract(d / radius - t) - .5);
    let light = 1. - smoothstep(.008, .067, d0);
    let fade = 1. - smoothstep(radius * 1.14, radius * 3., d);
    return light * smoothstep(radius * .4, radius, d) * fade;
}

fn stream(base: vec3f, p: vec3f, face: i32) -> vec3f {
    let time = scene.clock.x;
    let wind = scene.clock.y;
    let night = scene.clock.z;
    let mode = scene.effects.x;
    if face != 5 {
        let u = select(p.x, p.y, face <= 1);
        if scene.effects.z > 0. && scene.effects.w == 2. {
            let w = sin(u * .38 + wind * .92) * .29 + cos(u * .61 - wind * 1.63) * .11;
            let lip = 1. - smoothstep(0., .38, abs(p.z - 14.57 + w));
            let depth = smoothstep(0., 15., p.z);
            var sea = mix(vec3f(.051, .21, .32), base, .48 + depth * .5);
            sea += vec3f(.045, .22, .26) * depth * depth;
            sea += vec3f(.33, .52, .57) * lip * .54;
            return sea * (1. - night * .35);
        }
        let stripe = floor(u * 2.);
        let x = hash(vec2f(stripe, 3.5));
        let z = p.z + (8. + x * 4.) * wind;
        let fleck = smoothstep(.48, .99, sin(z * .75 + x * 23.));
        let veil = .48 + .45 * hash(vec2f(stripe, 0.));
        let glow = .22 * fleck * veil + .09 * smoothstep(.4, .95, cos(z * 1.8 + stripe));
        return (base + vec3f(.62, .98, 1.) * glow * (1. - night * .52)) * (1. - .13 * x);
    }

    let x = p.x;
    let y = p.y;
    var w = max(7., 12. + 8. * sin(.082 * y + mode * .83) + 5. * cos(.041 * y + 1.4));
    if y > 80. && mode >= 2. {
        w = max(14., w);
    }
    if y < 37. {
        w = max(11., w);
    }
    var bank = smoothstep(.28, 1., abs(x - river(y, mode)) / w);
    if scene.effects.z > 0. {
        bank = textureSampleLevel(roots, point_filter, p.xy / 144., 0.).g;
    }
    let r = sin(x * .96 + y * .57 + wind * 2.) + cos(y * 1.52 + wind * 1.66);
    let s = sin(x * 1.43 - y * .94 - wind * 2.7) + sin(y * 2.05 + wind * 2.7 + x * .49);
    let gleam = pow(max(0., (r + s) * .25), 6.);
    let caustic = 1. - smoothstep(.03, .26, abs(r + s * .61));
    let sparkle = .56 * gleam + .041 * caustic + .028 * (1. - bank);
    var rgb = base * (vec3f(.8, .94, .96) + .073 * bank);
    rgb += vec3f(.036, .044, .047) * (r * .42 + s * .22) * (1. - night * .32);
    if scene.effects.z > 0. {
        let surf = 1. - smoothstep(0.,.079,abs(bank - .83 + .032*sin(wind*1.85+x*.21+y*.27)));
        let tide = .48 + .52 * sin(wind * 2. + x * .36 - y * .18 + r * .21);
        let lip = select(vec3f(.66,1.,.91),vec3f(.75,.98,1.),mode == 1.);
        let coast = scene.effects.w == 2.;
        let d = bank * bank * select(.19,.38,coast);
        rgb = mix(rgb,lip,d * (1. - .58 * night));
        rgb += lip * surf * tide * select(.14,.31,coast) * (1. - .55 * night);
    } else {
        rgb += vec3f(.154, .082, .016) * bank * (1. - .76 * night);
    }
    rgb += vec3f(.57, .94, .98) * sparkle * (1. - night * .42);
    if p.z < 15.1 {
        let a = p.xy - scene.duck.xy;
        let b = p.xy - scene.chick.xy;
        let d = min(length(a), 1.52 * length(b));
        rgb *= .36 + .64 * smoothstep(.4, 4.33, d);
        let reflected = a - vec2f(1.16, -1.72) + vec2f(.35 * r, .34 * s);
        let silhouette = 1. - smoothstep(.75, 2.80, length(reflected));
        rgb = mix(rgb, vec3f(.89, .91, .82), (.17 - .1 * night) * silhouette);
        let splash = scene.chick.w;
        let swell = smoothstep(0., 1.25, splash);
        let wake = wave(a, time * .7, 3.55 + 1.19 * swell) * .38;
        let trail = wave(b, time * .82, 2.76) * .25;
        rgb += vec3f(.7, .91, 1.) * (wake * (1. + 1.8 * splash) + trail);
        rgb += vec3f(.02, .09, .10) * (1. - smoothstep(1., 3.8, d)) * .5;
    }
    var foam = min(abs(y - 40.), abs(y - 92.));
    if scene.effects.z > 0. {
        let d = min(distance(p,scene.lower_falls.xyz),distance(p,scene.upper_falls.xyz));
        foam = select(99.,d,scene.effects.w == 3.);
    }
    let bright = 1. - smoothstep(.2, 6.1, foam);
    return rgb + vec3f(.54, .75, .77) * bright * (.19 + .086 * r + .29 * gleam);
}

fn surfaces(base: vec3f, p: vec3f, face: i32, mat: i32) -> vec3f {
    let detail = scene.effects.y;
    let mode = scene.effects.x;
    let uv = select(select(p.xy, p.xz, face <= 3), p.yz, face <= 1);
    let h = hash(floor(uv * 1.44) + f32(face) * 7.);
    if mat == 3 || mat == 14 {
        let q = floor(uv * 2.5);
        let branch = floor((q + vec2f((q.y % 4.) * .36, 0.)) * .5);
        let clump = hash(branch + f32(face) * 7.);
        let hole = hash(q + vec2f(35., 16.));
        let leaf = hash(vec2f(floor((q.x + q.y) * .32), floor(q.y * .48)));
        let vein = step(.58, leaf) * step(.53, clump);
        var shade = (h - .5) * .11 + (clump - .5) * .32 + .16 * vein;
        shade -= .16 * step(.8, hole);
        shade -= .18 * step(.80, hash(q * .5)) * step(.65, clump);
        shade += .13 * step(.69, hole) * step(.6, leaf);
        var rgb = base;
        if mat == 14 {
            rgb *= vec3f(.97 + .21 * leaf, 1.02, .92 + .08 * clump);
        } else if mode != 3. {
            rgb *= vec3f(1. + .13 * leaf, 1.02, .95);
        } else {
            rgb += vec3f(.045, .027, .039) * vein;
        }
        return rgb * (1. + shade * (.31 + .69 * detail));
    }
    let fine = smoothstep(.18, .86, detail);
    var micro = 0.;
    var shade = (h - .5) * .11;
    if fine > 0. {
        micro = hash(floor(uv * 3.5));
        shade += (micro - .5) * fine * .073;
    }
    var rgb = base;
    if mat == 0 || mat == 12 || mat == 17 {
        let blocks = uv * .5;
        let m = hash(floor(blocks + vec2f(.5 * (floor(blocks.y) % 2.), 0.)));
        shade += (m - .5) * .065;
        if h > .88 {
            if fine == 0. {
                micro = hash(floor(uv * 3.5));
            }
            shade -= .11 * smoothstep(.57, .86, micro);
        }
        if mat == 17 && face != 5 {
            let root = hash(floor(vec2f(uv.x * 1.55, uv.y * .6)));
            rgb = mix(rgb, rgb * vec3f(.92, 1.25, .83), smoothstep(.80, 1., root) * .72);
        }
    } else if mat == 13 {
        let tip = hash(vec2f(floor(uv.x * 3.), floor(p.z)));
        let loam = select(vec3f(1.04, .52, .84), vec3f(.76, .56, .73), mode == 4.);
        rgb *= select(vec3f(.95, .96, .94), loam, 1. - fract(p.z) > floor(tip * 4.) * .242);
        shade += .12 * (h - .5);
    } else if mat == 6 || mat == 11 {
        rgb *= vec3f(1. + .086 * (h - .5), 1., 1. - .12 * (h - .5));
        shade += (hash(floor(uv * .82)) - .5) * .053;
        if mat == 6 && h < .18 {
            if fine == 0. {
                micro = hash(floor(uv * 3.5));
            }
            if micro < .3 {
                shade -= .12;
            }
        }
        if mat == 11 {
            shade *= .46;
        }
    } else if mat == 22 {
        let stripe = step(.5, fract(uv.x));
        let glints = step(.92, hash(floor(uv * 2.)));
        shade += .22 * (stripe - .5) + .25 * glints + select(0., .08, face == 5);
    } else if mat == 9 {
        let u = uv.x * .5 + .5 * (floor(p.z) % 2.);
        shade += hash(floor(vec2f(u, p.z))) * .092 - .19 * line(u, .066);
    } else if mat == 18 || mat == 7 || mat == 8 || mat == 10 {
        let q = select(uv, uv.yx, mat == 10 || (mat == 18 && face == 5));
        let grain = hash(floor(q * vec2f(.41, 5.)));
        shade += .22 * (grain - .5);
        shade += .025 * sin(q.y * 7. + hash(vec2f(floor(q.x * .33), 7.)));
        if mat == 18 && face == 5 {
            let plank = (p.x - scene.west.x - 19.) / 3.;
            shade -= .42 * line(plank, .027);
            shade += .09 * line(plank - .042, .018);
            let near_pin = abs(abs(p.y - 66.) - 3.45);
            let pin = length(vec2f((fract(plank) - .5) * 3., near_pin));
            if pin < .136 {
                rgb = mix(rgb, vec3f(.15, .13, .125), .87 * fine);
            }
        }
        if mat == 8 {
            shade -= .18 * line(p.z * .5, .04);
        }
    }
    return rgb * (1. + shade * detail);
}

fn falloff(p: vec3f, light: vec3f, inv: f32) -> f32 {
    let q = (p - light) * inv;
    let d = saturate(1. - dot(q, q));
    return d * d / (1. + dot(q, q) * 7.4);
}

fn lamp(v: Vertex) -> vec3f {
    let p = v.pos;
    var rgb = v.color.rgb;
    var lattice = 0.;
    if scene.effects.z > 0. {
        let pane = select(p.xz,p.yz,v.face <= 1);
        let grid = fract(pane * .43) - .5;
        rgb = mix(rgb,vec3f(1.,.72,.22),scene.clock.z * .46);
        rgb += .09 * (1. - length(grid)) * vec3f(1.,.73,.22);
        if v.material == 2 && p.z > 52. {
            lattice = .38 * max(line(pane.x * .22,.06),line(pane.y * .22,.06));
        }
    } else if v.material == 2 && p.z > 54. && scene.effects.x != 3. {
        let pane = select(p.xz, p.yz, v.face <= 1);
        var x = select(p.x - 101., p.y - 92., v.face <= 1);
        if x > 9. && v.face > 1 {
            x -= 12.;
        }
        let z = p.z - scene.porch.z;
        lattice = max(line((x - 2.) / 5., .045), line(z / 5., .040)) * .82;
        rgb *= .96 + .08 * hash(floor(pane * .82));
    } else if v.material == 2 && p.z < 54. {
        let local = p - select(scene.east.xyz, scene.west.xyz, abs(p.x - scene.west.x) < 4.);
        let horizontal = select(local.x, local.y, v.face <= 1);
        let edge = smoothstep(1.22, 1.29, abs(horizontal));
        let band = smoothstep(1.20, 1.26, abs(local.z));
        lattice = max(band, edge) * .91;
        lattice = max(lattice, .43 * (1. - smoothstep(.044, .105, abs(horizontal))));
        let glow = 1. - length(vec2f(horizontal, local.z)) * .45;
        rgb *= vec3f(1., .811, .80) + glow * vec3f(.08, .29, .43);
    }
    return mix(rgb, vec3f(.21, .135, .1), lattice) * scene.west.w;
}

@fragment
fn shade_foliage(v: Vertex) -> @location(0) vec4f {
    let petal = textureSampleLevel(plants, point_filter, v.uv, v.material - 24, 0.);
    if petal.a < .34 {
        discard;
    }
    let p = v.pos;
    let glint = falloff(p, scene.west.xyz, .048) + falloff(p, scene.east.xyz, .048);
    let tint = v.color.rgb + vec3f(1., .48, .145) * scene.clock.z * glint;
    return vec4f(petal.rgb * tint, 1.);
}

@fragment
fn shade_particle(v: Vertex) -> @location(0) vec4f {
    return v.color;
}

@fragment
fn shade_opaque(v: Vertex) -> @location(0) vec4f {
    let mat = v.material;
    if mat == -2 {
        return v.color;
    }
    let p = v.pos;
    let night = scene.clock.z;
    let detail = scene.effects.y;
    if mat == -1 {
        let life = sin(scene.clock.x * 2.7 + p.z * .46 + p.x * .43 - p.y * .33);
        return vec4f(v.color.rgb * (1. + life * .086), 1.);
    }
    var rgb = v.color.rgb;
    if mat == 1 {
        rgb = stream(rgb, p, v.face);
    } else if mat == 5 {
        let edges = min(v.uv, vec2f(1.) - v.uv);
        let velvet = mix(.975, 1.025, v.uv.y);
        let edge = .025 * (1. - smoothstep(0., .095, min(edges.x, edges.y)));
        rgb *= mix(1., velvet - edge, detail);
        if v.face == 1 {
            let gleam = (v.uv - vec2f(.31, .69)) * vec2f(.77, 1.);
            // Broaden the falloff on a two-pixel pupil to keep the sparkle
            // visible between samples without enlarging it in close-up.
            let spread = mix(.16, .031, detail);
            let shine = 1. - smoothstep(.196 - spread, .196 + spread, length(gleam));
            let milk = mix(vec3f(1., .992, .961), vec3f(.59, .68, .81), night);
            rgb += vec3f(.15, .093, .067) * (1. - smoothstep(.12, .52, v.uv.y));
            rgb = mix(rgb, milk, shine);
        }
    } else if mat == 2 || mat == 19 {
        rgb = lamp(v);
    } else if detail > 0. || mat == 3 || mat == 14 || mat == 13 {
        rgb = surfaces(rgb, p, v.face, mat);
    }
    if (mat == 6 || mat == 11 || mat == 12) && v.face == 5 {
        rgb *= 1. - textureSampleLevel(roots, point_filter, p.xy / 144., 0.).r * (1. - .38 * night);
    }
    if scene.effects.z > 0. {
        if (v.flags & 2u) != 0u && mat != 5 && mat != 1 {
            let d = distance(p.xy,scene.fox.xy);
            let k = distance(p.xy,scene.neighbor.xy);
            let h = 1. - smoothstep(.1,1.2,abs(p.z - scene.fox.z));
            let g = 1. - smoothstep(.1,1.2,abs(p.z - scene.neighbor.z));
            let ao = (1. - smoothstep(.23,6.8,d))*h + (1. - smoothstep(.14,5.3,k))*g;
            rgb *= 1. - ao * .44;
        }
    } else if mat == 18 || mat == 7 {
        let d = p.xy - scene.fox.xy;
        let gait = vec2f(scene.fox.w, scene.duck.w);
        let q = vec2f(dot(d, gait), dot(d, vec2f(-gait.y, gait.x)));
        let ao = 1. - smoothstep(.05, 4.5, length(q * vec2f(.52, 1.)));
        let shadow = 1. - smoothstep(1.5, 4., length((q - vec2f(2., 1.)) * vec2f(.51, 1.)));
        rgb *= 1. - (.36 * ao + .26 * shadow) * (1. - smoothstep(0., 1.8, abs(p.z - 29.)));
    }
    if p.z <= 28. && (v.flags & 1u) != 0u {
        if mat == 2 {
            rgb = mix(v.color.rgb, vec3f(1.,.71,.25), .44);
        } else if mat == 20 {
            rgb = mix(rgb, v.color.rgb, .6);
        }
        for (var i = 0; i < 2; i++) {
            let source = scene.cave_lights[i];
            if source.w == 0. {
                continue;
            }
            // The accent has a shorter reach so shadows survive between the two sources.
            let radius = select(.112, .077, i == 0);
            let raw = falloff(p, source.xyz, radius);
            if raw > 0. {
                let cold = select(vec3f(.18,.69,1.), vec3f(.72,.27,1.), source.w < -1.);
                let tint = select(cold, vec3f(1.,.45,.105), source.w > 0.);
                let energy = select(.48, 1., i == 0);
                let light = pow(raw, .76) * energy;
                rgb += tint * light * (.33 + .34 * night) * (1. - saturate(rgb));
            }
        }
    }
    var warmth = 0.;
    if scene.west.z > -100. {
        warmth += falloff(p, scene.west.xyz, .036);
    }
    if scene.east.z > -100. {
        warmth += falloff(p, scene.east.xyz, .036);
    }
    if scene.porch.z > -100. {
        warmth += falloff(p, scene.porch.xyz, .033);
    }
    if warmth > 0. {
        if mat == 2 || mat == 19 {
            warmth *= .08;
        }
        if mat == 16 {
            warmth *= .24;
        }
        if mat == 5 || mat == 10 {
            warmth *= .49;
        }
        rgb += vec3f(1., .51, .136) * warmth * scene.east.w;
    }
    if scene.vent.z > 0. {
        let vent = falloff(p, scene.vent.xyz, .027);
        if vent > 0. {
            let heat = scene.chimney.w + .08 * sin(scene.clock.x * 7.2 + p.z);
            rgb += vec3f(.93, .27, .032) * vent * heat * (.52 + night * .23);
        }
    }
    if scene.effects.w == 4. || scene.effects.w == 6. {
        let source = falloff(p, scene.porch.xyz, select(.065, .032, scene.effects.w == 4.));
        rgb += vec3f(1., .36, .045) * source * scene.porch.w;
    }
    return vec4f(rgb, 1.);
}

// A near-plane strip, scissored to a covered panel, rejects hidden fragments
// in the depth test before the scene's lighting and texture work.
@vertex
fn panel_mask(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(vec2f(f32(i & 1u), f32(i >> 1u)) * 2. - 1., 0., 1.);
}

@fragment
fn panel_clear() -> @location(0) vec4f {
    return vec4f(0.);
}
