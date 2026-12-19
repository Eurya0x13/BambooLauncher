const std = @import("std");
const api = @import("api.zig");
const fixed = @import("fixed.zig");
const matrix = @import("matrix.zig");

const Backend = struct {
    glAttachShader: *const fn (u32, u32) callconv(.c) void,
    glCompileShader: *const fn (u32) callconv(.c) void,
    glCreateProgram: *const fn () callconv(.c) u32,
    glCreateShader: *const fn (u32) callconv(.c) u32,
    glDeleteProgram: *const fn (u32) callconv(.c) void,
    glDeleteShader: *const fn (u32) callconv(.c) void,
    glGetProgramiv: *const fn (u32, u32, *i32) callconv(.c) void,
    glGetShaderiv: *const fn (u32, u32, *i32) callconv(.c) void,
    glGetUniformLocation: *const fn (u32, [*:0]const u8) callconv(.c) i32,
    glLinkProgram: *const fn (u32) callconv(.c) void,
    glShaderSource: *const fn (u32, i32, [*]const [*:0]const u8, ?[*]const i32) callconv(.c) void,
    glUniform1f: *const fn (i32, f32) callconv(.c) void,
    glUniform1i: *const fn (i32, i32) callconv(.c) void,
    glUniform4iv: *const fn (i32, i32, [*]const i32) callconv(.c) void,
    glUniform4fv: *const fn (i32, i32, [*]const f32) callconv(.c) void,
    glUniformMatrix3fv: *const fn (i32, i32, u8, [*]const f32) callconv(.c) void,
    glUniformMatrix4fv: *const fn (i32, i32, u8, [*]const f32) callconv(.c) void,
    glUseProgram: *const fn (u32) callconv(.c) void,
};

const Key = packed struct(u11) {
    textures: u3,
    replace: u3,
    fog: u2,
    lighting: bool,
    flat: bool,
    alpha: bool,

    fn fromState(state: *const fixed.State) Key {
        return .{
            .textures = @truncate(state.texture_mask),
            .replace = @truncate(state.replace_mask & state.texture_mask),
            .fog = if (state.fog.enabled) @intCast(state.fog.mode) else 0,
            .lighting = state.lighting,
            .flat = state.flat,
            .alpha = state.alpha_test and state.alpha_func != 7, // GL_ALWAYS
        };
    }
};

fn compile(gl: Backend, kind: u32, definitions: [*:0]const u8, source: [*:0]const u8) !u32 {
    const name = gl.glCreateShader(kind);
    if (name == 0) return error.ShaderAllocation;

    errdefer gl.glDeleteShader(name);
    gl.glShaderSource(name, 3, &.{ "#version 330 core\n", definitions, source }, null);
    gl.glCompileShader(name);
    var status: i32 = 0;
    gl.glGetShaderiv(name, 0x8B81, &status); // GL_COMPILE_STATUS
    if (status == 0) return error.ShaderCompilation;

    return name;
}

const Locations = struct {
    mvp: i32,
    modelView: i32,
    normalMatrix: i32,
    options: i32,
    globalAmbient: i32,
    lightDirection: i32,
    lightAmbient: i32,
    lightDiffuse: i32,
    fogParams: i32,
    fogColor: i32,
    alphaRef: i32,
    textures: [matrix.texture_units]i32,
    images: [matrix.texture_units]i32,
};

const FixedUniforms = struct {
    version: u64,
    options: [4]i32,
    alphaRef: f32,
    fogParams: [4]f32,
    fogColor: [4]f32,
    globalAmbient: [4]f32,
    lightDirection: [2][4]f32,
    lightAmbient: [2][4]f32,
    lightDiffuse: [2][4]f32,

    fn capture(state: *const fixed.State) FixedUniforms {
        const material = if (state.lighting and
            state.color_material) state.material_color_mask else 0;
        const flags: i32 = @as(i32, @intFromBool(state.lighting)) |
            (@as(i32, @intFromBool(state.lighting and
                (state.normalize or state.rescale_normal))) << 1) |
            (@as(i32, material & 1) << 2) |
            (@as(i32, @intFromBool(state.flat)) << 3) |
            (@as(i32, material & 2) << 3);
        var values: FixedUniforms = .{
            .version = state.version,
            .options = .{
                @intCast(state.texture_mask),
                @intCast(state.replace_mask & state.texture_mask),
                flags,
                if (state.alpha_test) state.alpha_func else 7,
            },
            .alphaRef = state.alpha_ref,
            .fogParams = state.fog.coefficients ++ .{if (state.fog.enabled) @as(
                f32,
                @floatFromInt(state.fog.mode),
            ) else 0},
            .fogColor = state.fog.color,
            .globalAmbient = state.ambient,
            .lightDirection = undefined,
            .lightAmbient = undefined,
            .lightDiffuse = undefined,
        };

        for (state.lights, 0..) |light, i| {
            values.lightDirection[i] = .{
                light.direction[0],
                light.direction[1],
                light.direction[2],
                @floatFromInt(@intFromBool(light.enabled)),
            };
            values.lightAmbient[i] = light.ambient;
            values.lightDiffuse[i] = light.diffuse;
        }

        return values;
    }
};

const Program = struct {
    name: u32,
    loc: Locations,
    last_projection: ?matrix.Matrix = null,
    last_modelview: ?matrix.Matrix = null,
    last_textures: [matrix.texture_units]?matrix.Matrix = @splat(null),
    last_fixed: ?FixedUniforms = null,

    fn create(gl: Backend, key: ?Key) !Program {
        var buffer: [224]u8 = undefined;
        const definitions = if (key) |features| try std.fmt.bufPrintZ(
            &buffer,
            "#define BAMBOO_SPECIALIZED 1\n" ++
                "#define BAMBOO_TEXTURE_MASK {d}\n" ++
                "#define BAMBOO_REPLACE_MASK {d}\n" ++
                "#define BAMBOO_FOG {d}\n" ++
                "#define BAMBOO_LIGHTING {d}\n" ++
                "#define BAMBOO_FLAT {d}\n" ++
                "#define BAMBOO_ALPHA {d}\n",
            .{
                features.textures,
                features.replace,
                features.fog,
                @intFromBool(features.lighting),
                @intFromBool(features.flat),
                @intFromBool(features.alpha),
            },
        ) else "";
        const vertex = try compile(gl, 0x8B31, definitions, @embedFile("legacy.vert.glsl"));

        defer gl.glDeleteShader(vertex);
        const fragment = try compile(gl, 0x8B30, definitions, @embedFile("legacy.frag.glsl"));
        defer gl.glDeleteShader(fragment);
        const name = gl.glCreateProgram();
        if (name == 0) return error.ProgramAllocation;

        errdefer gl.glDeleteProgram(name);
        gl.glAttachShader(name, vertex);
        gl.glAttachShader(name, fragment);
        gl.glLinkProgram(name);
        var status: i32 = 0;
        gl.glGetProgramiv(name, 0x8B82, &status); // GL_LINK_STATUS
        if (status == 0) return error.ProgramLink;

        var loc: Locations = undefined;
        inline for (@typeInfo(Locations).@"struct".fields) |field| {
            if (field.type == i32) {
                @field(loc, field.name) = gl.glGetUniformLocation(name, field.name);
            }
        }

        inline for (0..matrix.texture_units) |i| {
            loc.textures[i] = gl.glGetUniformLocation(name, std.fmt.comptimePrint(
                "textureMatrix{d}",
                .{i},
            ));
            loc.images[i] = gl.glGetUniformLocation(name, std.fmt.comptimePrint("image{d}", .{i}));
        }

        return .{ .name = name, .loc = loc };
    }

    fn uploadUniforms(
        self: *Program,
        gl: Backend,
        matrices: *matrix.State,
        state: *const fixed.State,
    ) void {
        const loc = &self.loc;
        const model = matrices.get(.modelview);
        const projection = matrices.get(.projection);
        const model_changed = self.last_modelview == null or !std.mem.eql(
            f32,
            &self.last_modelview.?,
            model,
        );

        if (loc.mvp >= 0 and (model_changed or
            self.last_projection == null or !std.mem.eql(f32, &self.last_projection.?, projection)))
        {
            const mvp = matrix.multiply(projection.*, model.*);
            gl.glUniformMatrix4fv(loc.mvp, 1, 0, &mvp);
            self.last_projection = projection.*;
        }

        if (model_changed) {
            if (loc.modelView >= 0) gl.glUniformMatrix4fv(loc.modelView, 1, 0, model);
            if (loc.normalMatrix >= 0) {
                const normals = matrix.normalTransform(model.*);
                gl.glUniformMatrix3fv(loc.normalMatrix, 1, 0, &normals);
            }

            self.last_modelview = model.*;
        }

        for (loc.textures, &self.last_textures, 0..) |location, *last, unit| {
            if (location < 0) continue;

            const value = matrices.texture(unit);
            if (last.* == null or !std.mem.eql(f32, &last.*.?, value)) {
                gl.glUniformMatrix4fv(location, 1, 0, value);
                last.* = value.*;
            }
        }

        const last = if (self.last_fixed) |*values| values else null;
        if (last == null) {
            for (loc.images, 0..) |location, unit| {
                if (location >= 0) gl.glUniform1i(location, @intCast(unit));
            }
        }

        if (last != null and last.?.version == state.version) return;

        const values = FixedUniforms.capture(state);
        if (loc.options >= 0 and (last == null or !std.meta.eql(last.?.options, values.options))) {
            gl.glUniform4iv(loc.options, 1, &values.options);
        }

        if (loc.alphaRef >= 0 and (last == null or last.?.alphaRef != values.alphaRef)) {
            gl.glUniform1f(loc.alphaRef, values.alphaRef);
        }

        inline for (.{ "fogParams", "fogColor", "globalAmbient" }) |field| {
            const location = @field(loc, field);
            if (location >= 0 and (last == null or
                !std.meta.eql(@field(last.?, field), @field(values, field))))
            {
                gl.glUniform4fv(location, 1, &@field(values, field));
            }
        }

        inline for (.{ "lightDirection", "lightAmbient", "lightDiffuse" }) |field| {
            const location = @field(loc, field);
            if (location >= 0 and (last == null or
                !std.meta.eql(@field(last.?, field), @field(values, field))))
            {
                gl.glUniform4fv(location, 2, &@field(values, field)[0]);
            }
        }

        self.last_fixed = values;
    }
};

// Bound the number of synchronous first-use compiles and keep failures sticky.
const max_variants = 24;
const generic_index = max_variants;
const Entry = struct { key: u11, program: ?Program };
const Selection = struct { version: u64, key: u11, index: usize };

pub const Cache = struct {
    gl: Backend,
    bound: u32 = 0,
    entries: [max_variants]Entry = undefined,
    count: usize = 0,
    generic: ?Program = null,
    generic_failed: bool = false,
    selection: ?Selection = null,

    pub fn init(resolve: api.Resolver) !Cache {
        return .{ .gl = api.load(Backend, resolve) orelse return error.MissingShaderFunction };
    }

    fn lookup(self: *Cache, key: Key) usize {
        const bits: u11 = @bitCast(key);
        for (self.entries[0..self.count], 0..) |*entry, i| {
            if (entry.key == bits) return if (entry.program == null) generic_index else i;
        }

        if (self.count == max_variants) return generic_index;

        const i = self.count;
        self.entries[i] = .{ .key = bits, .program = Program.create(self.gl, key) catch null };
        self.count += 1;

        return if (self.entries[i].program == null) generic_index else i;
    }

    fn select(self: *Cache, state: *const fixed.State) !*Program {
        if (self.selection == null or self.selection.?.version != state.version) {
            const key = Key.fromState(state);
            const bits: u11 = @bitCast(key);
            const index = if (self.selection != null and self.selection.?.key == bits)
                self.selection.?.index
            else
                self.lookup(key);
            self.selection = .{ .version = state.version, .key = bits, .index = index };
        }

        const index = self.selection.?.index;
        if (index != generic_index) return &self.entries[index].program.?;
        if (self.generic_failed) return error.ShaderFallback;
        if (self.generic == null) {
            self.generic = Program.create(self.gl, null) catch |err| {
                self.generic_failed = true;
                return err;
            };
        }

        return &self.generic.?;
    }

    pub fn use(self: *Cache, matrices: *matrix.State, state: *const fixed.State) !void {
        const program = try self.select(state);
        if (self.bound != program.name) {
            self.gl.glUseProgram(program.name);
            self.bound = program.name;
        }

        program.uploadUniforms(self.gl, matrices, state);
    }

    pub fn restore(self: *Cache) void {
        if (self.bound != 0) {
            self.gl.glUseProgram(0);
            self.bound = 0;
        }
    }
};
