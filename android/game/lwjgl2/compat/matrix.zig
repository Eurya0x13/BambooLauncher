const std = @import("std");

pub const Matrix = [16]f32;
pub const texture_units = 3;

pub const identity: Matrix = .{
    1, 0, 0, 0,
    0, 1, 0, 0,
    0, 0, 1, 0,
    0, 0, 0, 1,
};

pub fn multiply(left: Matrix, right: Matrix) Matrix {
    const Vec = @Vector(4, f32);
    const x: Vec = left[0..4].*;
    const y: Vec = left[4..8].*;
    const z: Vec = left[8..12].*;
    const w: Vec = left[12..16].*;
    var product: Matrix = undefined;

    inline for (0..4) |column| {
        const i = column * 4;
        const result = x * @as(Vec, @splat(right[i])) +
            y * @as(Vec, @splat(right[i + 1])) +
            z * @as(Vec, @splat(right[i + 2])) +
            w * @as(Vec, @splat(right[i + 3]));
        product[i..][0..4].* = result;
    }

    return product;
}

pub fn translation(x: f32, y: f32, z: f32) Matrix {
    var result = identity;
    result[12..15].* = .{ x, y, z };
    return result;
}

pub fn scale(x: f32, y: f32, z: f32) Matrix {
    var result = identity;
    result[0] = x;
    result[5] = y;
    result[10] = z;

    return result;
}

pub fn rotation(degrees: f32, x: f32, y: f32, z: f32) Matrix {
    const size = @sqrt(x * x + y * y + z * z);
    if (size == 0) return identity;

    const a = x / size;
    const b = y / size;
    const c = z / size;
    const radians = degrees * (std.math.pi / 180.0);
    const sin = @sin(radians);
    const cos = @cos(radians);
    const t = 1 - cos;

    return .{
        cos + a * a * t,     a * b * t + c * sin, a * c * t - b * sin, 0,
        a * b * t - c * sin, cos + b * b * t,     b * c * t + a * sin, 0,
        a * c * t + b * sin, b * c * t - a * sin, cos + c * c * t,     0,
        0,                   0,                   0,                   1,
    };
}

pub fn ortho(left: f64, right: f64, bottom: f64, top: f64, near: f64, far: f64) ?Matrix {
    const dx = right - left;
    const dy = top - bottom;
    const dz = far - near;

    if (dx == 0 or dy == 0 or dz == 0) return null;

    var result = identity;
    result[0] = @floatCast(2 / dx);
    result[5] = @floatCast(2 / dy);
    result[10] = @floatCast(-2 / dz);
    result[12] = @floatCast(-(right + left) / dx);
    result[13] = @floatCast(-(top + bottom) / dy);
    result[14] = @floatCast(-(far + near) / dz);

    return result;
}

pub fn transform(m: Matrix, v: [4]f32) [4]f32 {
    const Vec = @Vector(4, f32);
    return @as(Vec, m[0..4].*) * @as(Vec, @splat(v[0])) +
        @as(Vec, m[4..8].*) * @as(Vec, @splat(v[1])) +
        @as(Vec, m[8..12].*) * @as(Vec, @splat(v[2])) +
        @as(Vec, m[12..16].*) * @as(Vec, @splat(v[3]));
}

fn cross(a: [3]f32, b: [3]f32) [3]f32 {
    return .{ a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0] };
}

pub fn normalTransform(m: Matrix) [9]f32 {
    const a = m[0..3].*;
    const b = m[4..7].*;
    const c = m[8..11].*;
    const x = cross(b, c);
    const y = cross(c, a);
    const z = cross(a, b);
    const det = a[0] * x[0] + a[1] * x[1] + a[2] * x[2];

    if (det == 0) return .{ 1, 0, 0, 0, 1, 0, 0, 0, 1 };

    const scale_inverse = 1 / det;
    return .{
        x[0] * scale_inverse,
        x[1] * scale_inverse,
        x[2] * scale_inverse,
        y[0] * scale_inverse,
        y[1] * scale_inverse,
        y[2] * scale_inverse,
        z[0] * scale_inverse,
        z[1] * scale_inverse,
        z[2] * scale_inverse,
    };
}

fn Stack(comptime capacity: usize) type {
    return struct {
        const Self = @This();

        entries: [capacity]Matrix = @splat(identity),
        depth: usize = 1,

        fn current(self: *Self) *Matrix {
            return &self.entries[self.depth - 1];
        }

        fn push(self: *Self) bool {
            if (self.depth == capacity) return false;

            self.entries[self.depth] = self.current().*;
            self.depth += 1;
            return true;
        }

        fn pop(self: *Self) bool {
            if (self.depth == 1) return false;
            self.depth -= 1;
            return true;
        }
    };
}

pub const Mode = enum(u32) {
    modelview = 0x1700,
    projection = 0x1701,
    texture = 0x1702,
};

pub const State = struct {
    pub const modelview_depth = 32;
    pub const projection_depth = 2;
    pub const texture_depth = 2;

    mode: Mode = .modelview,
    active_texture: usize = 0,
    modelview: Stack(modelview_depth) = .{},
    projection: Stack(projection_depth) = .{},
    textures: [texture_units]Stack(texture_depth) = @splat(.{}),

    pub fn texture(self: *State, unit: usize) *Matrix {
        return self.textures[unit].current();
    }

    pub fn get(self: *State, mode: Mode) *Matrix {
        return switch (mode) {
            .modelview => self.modelview.current(),
            .projection => self.projection.current(),
            .texture => self.texture(self.active_texture),
        };
    }

    pub fn depth(self: *const State, mode: Mode) usize {
        return switch (mode) {
            .modelview => self.modelview.depth,
            .projection => self.projection.depth,
            .texture => self.textures[self.active_texture].depth,
        };
    }

    pub fn push(self: *State) bool {
        return switch (self.mode) {
            .modelview => self.modelview.push(),
            .projection => self.projection.push(),
            .texture => self.textures[self.active_texture].push(),
        };
    }

    pub fn pop(self: *State) bool {
        return switch (self.mode) {
            .modelview => self.modelview.pop(),
            .projection => self.projection.pop(),
            .texture => self.textures[self.active_texture].pop(),
        };
    }
};
