const std = @import("std");

const ln2 = 0.6931471805599453;

pub const Fog = struct {
    enabled: bool = false,
    mode: i32 = 1, // GL_EXP
    density: f32 = 1,
    start: f32 = 0,
    end: f32 = 1,
    color: [4]f32 = @splat(0),
    // Linear uses end, reciprocal span and start. Exponential modes use raw and scaled density.
    coefficients: [3]f32 = .{ 1, 0, 1.0 / ln2 },

    pub fn updateCoefficients(self: *Fog) void {
        if (self.mode == 3) { // GL_LINEAR
            const span = self.end - self.start;
            const inverse: f32 = if (span == 0) 0 else 1 / span;
            const usable = std.math.isFinite(inverse) and @abs(inverse) >= std.math.floatMin(f32);
            self.coefficients = .{ self.end, if (usable) inverse else 0, self.start };
        } else {
            const scale: f32 = if (self.mode == 2) 1.0 / @sqrt(ln2) else 1.0 / ln2;
            self.coefficients = .{ self.density, 0, self.density * scale };
        }
    }
};

pub const Light = struct {
    enabled: bool = false,
    direction: [3]f32 = .{ 0, 0, 1 },
    ambient: [4]f32 = .{ 0, 0, 0, 1 },
    diffuse: [4]f32 = .{ 0, 0, 0, 1 },

    pub fn setEyeDirection(self: *Light, eye: [3]f32) void {
        const x: f64 = eye[0];
        const y: f64 = eye[1];
        const z: f64 = eye[2];
        const squared = x * x + y * y + z * z;

        if (squared > 0 and std.math.isFinite(squared)) {
            const inverse = 1 / @sqrt(squared);
            self.direction = .{
                @floatCast(x * inverse),
                @floatCast(y * inverse),
                @floatCast(z * inverse),
            };
        } else {
            self.direction = @splat(0);
        }
    }
};

pub const State = struct {
    version: u64 = 0,
    texture_mask: u32 = 0,
    replace_mask: u32 = 0,
    alpha_test: bool = false,
    alpha_func: i32 = 7, // GL_ALWAYS
    alpha_ref: f32 = 0,
    fog: Fog = .{},
    lights: [2]Light = .{ .{ .diffuse = @splat(1) }, .{} },
    ambient: [4]f32 = .{ 0.2, 0.2, 0.2, 1 },
    lighting: bool = false,
    color_material: bool = false,
    material_color_mask: u2 = 3, // Current color tracks ambient and diffuse by default.
    normalize: bool = false,
    rescale_normal: bool = false,
    flat: bool = false,

    pub fn changed(self: *State) void {
        self.version +%= 1;
    }

    pub fn enabled(self: *State, cap: u32, unit: usize, value: bool) bool {
        if (cap == 0x0DE1) { // GL_TEXTURE_2D
            const bit = @as(u32, 1) << @as(u5, @intCast(unit));
            const updated = if (value) self.texture_mask | bit else self.texture_mask & ~bit;

            if (updated != self.texture_mask) {
                self.texture_mask = updated;
                self.changed();
            }

            return true;
        }

        const state = switch (cap) {
            0x0BC0 => &self.alpha_test,
            0x0B60 => &self.fog.enabled,
            0x0B50 => &self.lighting,
            0x0B57 => &self.color_material,
            0x0BA1 => &self.normalize,
            0x803A => &self.rescale_normal,
            0x4000 => &self.lights[0].enabled,
            0x4001 => &self.lights[1].enabled,
            else => return false,
        };

        if (state.* != value) {
            state.* = value;
            self.changed();
        }

        return true;
    }
};
