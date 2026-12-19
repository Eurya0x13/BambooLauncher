const std = @import("std");
const api = @import("api.zig");
const fixed = @import("fixed.zig");
const immediate = @import("immediate.zig");
const lists = @import("lists.zig");
const matrix = @import("matrix.zig");
const geometry = @import("geometry.zig");

pub const Proc = api.Proc;
pub const Resolver = api.Resolver;
const Enum = u32;
const texture0 = 0x84C0;
const texture_2d = 0x0DE1;
const texture_env = 0x2300;
const texture_env_mode = 0x2200;
const current_program = 0x8B8D; // GL_CURRENT_PROGRAM
const vertex_array_binding = 0x85B5; // GL_VERTEX_ARRAY_BINDING
const element_array_buffer_binding = 0x8895; // GL_ELEMENT_ARRAY_BUFFER_BINDING

// These are the current-program uniform entry points in the pinned LWJGL table.
// Both names of each operation share the same core backend entry and ABI.
const Uniforms = struct {
    glUniform1i: *const fn (i32, i32) callconv(.c) void,
    glUniform1fv: *const fn (i32, i32, [*]const f32) callconv(.c) void,
    glUniform2fv: *const fn (i32, i32, [*]const f32) callconv(.c) void,
    glUniform3fv: *const fn (i32, i32, [*]const f32) callconv(.c) void,
    glUniform4fv: *const fn (i32, i32, [*]const f32) callconv(.c) void,
    glUniform1iv: *const fn (i32, i32, [*]const i32) callconv(.c) void,
    glUniform2iv: *const fn (i32, i32, [*]const i32) callconv(.c) void,
    glUniform3iv: *const fn (i32, i32, [*]const i32) callconv(.c) void,
    glUniform4iv: *const fn (i32, i32, [*]const i32) callconv(.c) void,
    glUniformMatrix2fv: *const fn (i32, i32, u8, [*]const f32) callconv(.c) void,
    glUniformMatrix3fv: *const fn (i32, i32, u8, [*]const f32) callconv(.c) void,
    glUniformMatrix4fv: *const fn (i32, i32, u8, [*]const f32) callconv(.c) void,
};

const Backend = struct {
    glActiveTexture: *const fn (Enum) callconv(.c) void,
    glBindBuffer: *const fn (Enum, u32) callconv(.c) void,
    glBindTexture: *const fn (Enum, u32) callconv(.c) void,
    glDeleteBuffers: *const fn (i32, [*]const u32) callconv(.c) void,
    glDeleteTextures: *const fn (i32, [*]const u32) callconv(.c) void,
    glDisable: *const fn (Enum) callconv(.c) void,
    glEnable: *const fn (Enum) callconv(.c) void,
    glFramebufferTexture2D: *const fn (Enum, Enum, Enum, u32, i32) callconv(.c) void,
    glGenTextures: *const fn (i32, [*]u32) callconv(.c) void,
    glGetError: *const fn () callconv(.c) Enum,
    glGetFloatv: *const fn (Enum, [*]f32) callconv(.c) void,
    glGetIntegerv: *const fn (Enum, [*]i32) callconv(.c) void,
    glIsEnabled: *const fn (Enum) callconv(.c) u8,
    glTexParameterf: *const fn (Enum, Enum, f32) callconv(.c) void,
    glTexParameteri: *const fn (Enum, Enum, i32) callconv(.c) void,
    glUseProgram: *const fn (u32) callconv(.c) void,
};

const Error = enum(Enum) {
    none = 0,
    invalid_enum = 0x0500,
    invalid_value = 0x0501,
    invalid_operation = 0x0502,
    stack_overflow = 0x0503,
    stack_underflow = 0x0504,
    out_of_memory = 0x0505,
};

const max_list_depth = 64;
const attrib_stack_depth = 16;
// The pinned client pushes GL_ENABLE_BIT | GL_LIGHTING_BIT.
const client_attrib_mask = 0x2040;
const native_capabilities = [_]Enum{
    0x0BE2, // GL_BLEND
    0x0B44, // GL_CULL_FACE
    0x0B71, // GL_DEPTH_TEST
    0x0BD0, // GL_DITHER
    0x0BF2, // GL_COLOR_LOGIC_OP
    0x0B90, // GL_STENCIL_TEST
    0x0C11, // GL_SCISSOR_TEST
    0x8037, // GL_POLYGON_OFFSET_FILL
};

const Attributes = struct {
    fixed_state: fixed.State,
    native: [native_capabilities.len]bool,
};

const Context = struct {
    token: *anyopaque,
    resolve: Resolver,
    backend: Backend,
    uniforms: ?Uniforms = null,
    matrices: matrix.State = .{},
    pending_error: Error = .none,
    renderer: ?geometry.Renderer = null,
    display_lists: lists.State = .{},
    immediate: immediate.Capture = .{},
    primitive: ?Enum = null,
    recorded_steps: std.ArrayListUnmanaged(lists.PrimitiveStep) = .empty,
    primitive_recording_failed: bool = false,
    arrays: [geometry.slot_count]geometry.Array = @splat(.{}),
    array_buffer: u32 = 0,
    copy_read_buffer: u32 = 0,
    textures: std.AutoHashMapUnmanaged(u32, u32) = .empty,
    next_texture_name: u32 = 1,
    bound_textures: [matrix.texture_units]u32 = @splat(0),
    client_texture: usize = 0,
    fixed_state: fixed.State = .{},
    attributes: [attrib_stack_depth]Attributes = undefined,
    attribute_depth: usize = 0,
    program: u32 = 0,
    constants: immediate.Values = .{
        .{ 0, 0, 0, 1 }, // Position
        .{ 1, 1, 1, 1 }, // Color
        .{ 0, 0, 0, 1 }, // Base texture
        .{ 0, 0, 0, 1 }, // Lightmap
        .{ 0, 0, 0, 1 }, // Auxiliary texture
        .{ 0, 0, 1, 1 }, // Normal
    },

    fn recordError(self: *Context, code: Error) void {
        if (self.pending_error == .none) self.pending_error = code;
    }
};

threadlocal var owned_context: ?*Context = null;
threadlocal var current_context: ?*Context = null;

fn current() ?*Context {
    return current_context;
}

// The GLFW host supplies the EGL Context identity after a successful bind.
// A Surface can disappear while the same Context and its GL state survive.
pub export fn bambooLegacyGlBind(token: ?*anyopaque, resolve: ?Resolver) bool {
    current_context = null;
    const bound = token orelse return true;

    if (owned_context) |state| {
        if (state.token != bound) return false;
        current_context = state;
    } else {
        const lookup = resolve orelse return false;
        const backend = api.load(Backend, lookup) orelse return false;
        const state = std.heap.c_allocator.create(Context) catch return false;
        state.* = .{ .token = bound, .resolve = lookup, .backend = backend };
        owned_context = state;
        current_context = state;
    }

    return true;
}

pub export fn bambooLegacyGlDestroy(token: *anyopaque) void {
    const state = owned_context orelse return;
    if (state.token != token) return;

    current_context = null;
    owned_context = null;
    state.display_lists.deinit();
    if (state.renderer) |*renderer| renderer.deinit();

    state.immediate.deinit();
    state.recorded_steps.deinit(std.heap.c_allocator);
    state.textures.deinit(std.heap.c_allocator);
    std.heap.c_allocator.destroy(state);
}

pub export fn bambooLegacyGlGetProcAddress(name: [*:0]const u8) ?Proc {
    const state = current() orelse return null;
    const requested = std.mem.span(name);
    const functions = .{
        .{ "glActiveTexture", &glActiveTexture },
        .{ "glActiveTextureARB", &glActiveTexture },
        .{ "glGetError", &glGetError },
        .{ "glGetFloatv", &glGetFloatv },
        .{ "glGetIntegerv", &glGetIntegerv },
        .{ "glPushAttrib", &glPushAttrib },
        .{ "glPopAttrib", &glPopAttrib },
        .{ "glMatrixMode", &glMatrixMode },
        .{ "glLoadIdentity", &glLoadIdentity },
        .{ "glMultMatrixf", &glMultMatrixf },
        .{ "glPushMatrix", &glPushMatrix },
        .{ "glPopMatrix", &glPopMatrix },
        .{ "glTranslatef", &glTranslatef },
        .{ "glTranslated", &glTranslated },
        .{ "glScalef", &glScalef },
        .{ "glScaled", &glScaled },
        .{ "glRotatef", &glRotatef },
        .{ "glOrtho", &glOrtho },
        .{ "glBindBuffer", &glBindBuffer },
        .{ "glBindBufferARB", &glBindBuffer },
        .{ "glDeleteBuffers", &glDeleteBuffers },
        .{ "glDeleteBuffersARB", &glDeleteBuffers },
        .{ "glBindTexture", &glBindTexture },
        .{ "glDeleteTextures", &glDeleteTextures },
        .{ "glFramebufferTexture2D", &glFramebufferTexture2D },
        .{ "glFramebufferTexture2DEXT", &glFramebufferTexture2D },
        .{ "glGenTextures", &glGenTextures },
        .{ "glClientActiveTexture", &glClientActiveTexture },
        .{ "glClientActiveTextureARB", &glClientActiveTexture },
        .{ "glColor3f", &glColor3f },
        .{ "glColor4f", &glColor4f },
        .{ "glColorPointer", &glColorPointer },
        .{ "glDisable", &glDisable },
        .{ "glDisableClientState", &glDisableClientState },
        .{ "glDrawArrays", &glDrawArrays },
        .{ "glEnable", &glEnable },
        .{ "glEnableClientState", &glEnableClientState },
        .{ "glNormalPointer", &glNormalPointer },
        .{ "glTexCoordPointer", &glTexCoordPointer },
        .{ "glUseProgram", &glUseProgram },
        .{ "glUseProgramObjectARB", &glUseProgram },
        .{ "glVertexPointer", &glVertexPointer },
        .{ "glAlphaFunc", &glAlphaFunc },
        .{ "glColorMaterial", &glColorMaterial },
        .{ "glFogf", &glFogf },
        .{ "glFogfv", &glFogfv },
        .{ "glFogi", &glFogi },
        .{ "glLightfv", &glLightfv },
        .{ "glLightModelfv", &glLightModelfv },
        .{ "glMultiTexCoord2f", &glMultiTexCoord2f },
        .{ "glMultiTexCoord2fARB", &glMultiTexCoord2f },
        .{ "glNormal3f", &glNormal3f },
        .{ "glShadeModel", &glShadeModel },
        .{ "glTexCoord2f", &glTexCoord2f },
        .{ "glTexParameterf", &glTexParameterf },
        .{ "glTexParameteri", &glTexParameteri },
        .{ "glTexEnvf", &glTexEnvf },
        .{ "glTexEnvfv", &glTexEnvfv },
        .{ "glTexEnvi", &glTexEnvi },
        .{ "glBegin", &glBegin },
        .{ "glEnd", &glEnd },
        .{ "glVertex3f", &glVertex3f },
        .{ "glGenLists", &glGenLists },
        .{ "glNewList", &glNewList },
        .{ "glEndList", &glEndList },
        .{ "glCallList", &glCallList },
        .{ "glCallLists", &glCallLists },
        .{ "glListBase", &glListBase },
        .{ "glDeleteLists", &glDeleteLists },
    };

    inline for (functions) |entry| {
        if (std.mem.eql(u8, requested, entry[0])) return @ptrCast(entry[1]);
    }

    inline for (@typeInfo(Uniforms).@"struct".fields) |field| {
        if (std.mem.eql(u8, requested, field.name) or
            std.mem.eql(u8, requested, field.name ++ "ARB"))
        {
            if (state.uniforms == null) {
                state.uniforms = api.load(Uniforms, state.resolve) orelse return null;
            }

            return uniformEntry(field.name, field.type);
        }
    }

    const aliases = .{
        .{ "glBufferDataARB", "glBufferData" },
        .{ "glGenBuffersARB", "glGenBuffers" },
        .{ "glBlendFuncSeparateEXT", "glBlendFuncSeparate" },
    };

    inline for (aliases) |entry| {
        if (std.mem.eql(u8, requested, entry[0])) return state.resolve(entry[1]);
    }

    return state.resolve(name);
}

fn glGetError() callconv(.c) Enum {
    const state = current() orelse return 0;
    const pending = state.pending_error;
    state.pending_error = .none;

    return if (pending == .none) state.backend.glGetError() else @intFromEnum(pending);
}

fn glGetIntegerv(name: Enum, values: [*]i32) callconv(.c) void {
    const state = current() orelse return;

    // The game never binds VAOs of its own. Only expose its VAO-0 state.
    if (name == element_array_buffer_binding) restoreVertexArray(state);

    values[0] = switch (name) {
        current_program => @bitCast(state.program),
        vertex_array_binding => 0,
        0x0BA0 => @intCast(@intFromEnum(state.matrices.mode)), // GL_MATRIX_MODE
        0x0BA3 => @intCast(state.matrices.depth(.modelview)), // GL_MODELVIEW_STACK_DEPTH
        0x0BA4 => @intCast(state.matrices.depth(.projection)), // GL_PROJECTION_STACK_DEPTH
        0x0BA5 => @intCast(state.matrices.depth(.texture)), // GL_TEXTURE_STACK_DEPTH
        0x0D36 => matrix.State.modelview_depth, // GL_MAX_MODELVIEW_STACK_DEPTH
        0x0D38 => matrix.State.projection_depth, // GL_MAX_PROJECTION_STACK_DEPTH
        0x0D39 => matrix.State.texture_depth, // GL_MAX_TEXTURE_STACK_DEPTH
        0x84E2 => matrix.texture_units, // GL_MAX_TEXTURE_UNITS
        0x84E1 => @intCast(texture0 + state.client_texture), // GL_CLIENT_ACTIVE_TEXTURE
        // GL_TEXTURE_BINDING_2D
        0x8069 => @bitCast(state.bound_textures[state.matrices.active_texture]),
        0x0B54 => if (state.fixed_state.flat) 0x1D00 else 0x1D01, // GL_SHADE_MODEL
        0x0D31 => 2, // GL_MAX_LIGHTS
        0x0B31 => max_list_depth, // GL_MAX_LIST_NESTING
        0x0B32 => @bitCast(state.display_lists.base), // GL_LIST_BASE
        0x0BB0 => @intCast(state.attribute_depth), // GL_ATTRIB_STACK_DEPTH
        0x0D35 => attrib_stack_depth, // GL_MAX_ATTRIB_STACK_DEPTH
        else => return state.backend.glGetIntegerv(name, values),
    };
}

fn glGetFloatv(name: Enum, values: [*]f32) callconv(.c) void {
    const state = current() orelse return;
    switch (name) {
        current_program => {
            values[0] = @floatFromInt(state.program);
            return;
        },
        vertex_array_binding => {
            values[0] = 0;
            return;
        },
        element_array_buffer_binding => restoreVertexArray(state),
        else => {},
    }

    const mode: matrix.Mode = switch (name) {
        0x0BA6 => .modelview, // GL_MODELVIEW_MATRIX
        0x0BA7 => .projection, // GL_PROJECTION_MATRIX
        0x0BA8 => .texture, // GL_TEXTURE_MATRIX
        else => return state.backend.glGetFloatv(name, values),
    };
    values[0..16].* = state.matrices.get(mode).*;
}

fn glActiveTexture(unit: Enum) callconv(.c) void {
    const state = current() orelse return;
    if (unit < texture0 or unit >= texture0 + matrix.texture_units) {
        state.recordError(.invalid_enum);
        return;
    }

    state.backend.glActiveTexture(unit);
    state.matrices.active_texture = unit - texture0;
}

fn glMatrixMode(name: Enum) callconv(.c) void {
    const state = current() orelse return;
    const mode: matrix.Mode = switch (name) {
        0x1700 => .modelview,
        0x1701 => .projection,
        0x1702 => .texture,
        else => return state.recordError(.invalid_enum),
    };
    changeMatrix(state, .{ .mode = mode });
}

fn glLoadIdentity() callconv(.c) void {
    const state = current() orelse return;
    changeMatrix(state, .identity);
}

fn postMultiply(state: *Context, transform: matrix.Matrix) void {
    changeMatrix(state, .{ .multiply = transform });
}

fn glMultMatrixf(values: [*]const f32) callconv(.c) void {
    const state = current() orelse return;
    postMultiply(state, values[0..16].*);
}

fn glPushMatrix() callconv(.c) void {
    const state = current() orelse return;
    changeMatrix(state, .push);
}

fn glPopMatrix() callconv(.c) void {
    const state = current() orelse return;
    changeMatrix(state, .pop);
}

fn glTranslatef(x: f32, y: f32, z: f32) callconv(.c) void {
    const state = current() orelse return;
    postMultiply(state, matrix.translation(x, y, z));
}

fn glTranslated(x: f64, y: f64, z: f64) callconv(.c) void {
    glTranslatef(@floatCast(x), @floatCast(y), @floatCast(z));
}

fn glScalef(x: f32, y: f32, z: f32) callconv(.c) void {
    const state = current() orelse return;
    postMultiply(state, matrix.scale(x, y, z));
}

fn glScaled(x: f64, y: f64, z: f64) callconv(.c) void {
    glScalef(@floatCast(x), @floatCast(y), @floatCast(z));
}

fn glRotatef(degrees: f32, x: f32, y: f32, z: f32) callconv(.c) void {
    const state = current() orelse return;
    postMultiply(state, matrix.rotation(degrees, x, y, z));
}

fn glOrtho(left: f64, right: f64, bottom: f64, top: f64, near: f64, far: f64) callconv(.c) void {
    const state = current() orelse return;
    const transform = matrix.ortho(left, right, bottom, top, near, far) orelse
        return state.recordError(.invalid_value);
    postMultiply(state, transform);
}

fn textureSlot(state: *const Context) geometry.Slot {
    return @enumFromInt(@intFromEnum(geometry.Slot.uv) + state.client_texture);
}

fn glClientActiveTexture(unit: Enum) callconv(.c) void {
    const state = current() orelse return;
    if (unit < texture0 or unit >= texture0 +
        matrix.texture_units) return state.recordError(.invalid_enum);

    state.client_texture = unit - texture0;
}

fn glBindBuffer(target: Enum, buffer: u32) callconv(.c) void {
    const state = current() orelse return;
    if (target == geometry.element_array_buffer) restoreVertexArray(state);

    state.backend.glBindBuffer(target, buffer);
    if (target == geometry.array_buffer) state.array_buffer = buffer;
    if (target == geometry.copy_read_buffer) state.copy_read_buffer = buffer;
}

fn glDeleteBuffers(count: i32, buffers: [*]const u32) callconv(.c) void {
    const state = current() orelse return;
    if (count < 0) return state.recordError(.invalid_value);
    if (count == 0) return;

    state.backend.glDeleteBuffers(count, buffers);
    const deleted = buffers[0..@intCast(count)];
    if (std.mem.indexOfScalar(u32, deleted, state.array_buffer) != null) state.array_buffer = 0;
    if (state.copy_read_buffer != 0 and
        std.mem.indexOfScalar(u32, deleted, state.copy_read_buffer) != null)
    {
        state.copy_read_buffer = 0;
    }

    if (state.renderer) |*renderer| renderer.invalidateDeletedBuffers(deleted);
}

fn glGenTextures(count: i32, names: [*]u32) callconv(.c) void {
    const state = current() orelse return;
    if (count < 0) return state.recordError(.invalid_value);

    const amount: u32 = @intCast(count);
    state.textures.ensureUnusedCapacity(std.heap.c_allocator, amount) catch
        return state.recordError(.out_of_memory);

    for (names[0..amount]) |*name| {
        while (state.next_texture_name == 0 or state.textures.contains(state.next_texture_name)) {
            state.next_texture_name +%= 1;
        }

        name.* = state.next_texture_name;
        state.next_texture_name +%= 1;
        state.textures.putAssumeCapacityNoClobber(name.*, 0);
    }
}

fn glBindTexture(target: Enum, name: u32) callconv(.c) void {
    const state = current() orelse return;
    if (target != texture_2d) return state.recordError(.invalid_enum);

    var native: u32 = 0;
    if (name != 0) {
        const entry = state.textures.getOrPut(std.heap.c_allocator, name) catch
            return state.recordError(.out_of_memory);
        if (!entry.found_existing) entry.value_ptr.* = 0;
        if (entry.value_ptr.* == 0) {
            // Compatibility GL can bind a name again after DeleteTextures.
            var generated: [1]u32 = .{0};
            state.backend.glGenTextures(1, &generated);
            if (generated[0] == 0) return state.recordError(.out_of_memory);

            entry.value_ptr.* = generated[0];
        }

        native = entry.value_ptr.*;
    }

    state.backend.glBindTexture(target, native);
    state.bound_textures[state.matrices.active_texture] = name;
}

fn glDeleteTextures(count: i32, names: [*]const u32) callconv(.c) void {
    const state = current() orelse return;
    if (count < 0) return state.recordError(.invalid_value);
    for (names[0..@intCast(count)]) |name| {
        const entry = state.textures.fetchRemove(name) orelse continue;
        if (entry.value != 0) state.backend.glDeleteTextures(1, &.{entry.value});
        for (&state.bound_textures) |*bound| {
            if (bound.* == name) bound.* = 0;
        }
    }
}

fn glFramebufferTexture2D(
    target: Enum,
    attachment: Enum,
    texture_target: Enum,
    name: u32,
    level: i32,
) callconv(.c) void {
    const state = current() orelse return;
    const native = if (name == 0) 0 else state.textures.get(name) orelse
        return state.recordError(.invalid_operation);
    if (name != 0 and native == 0) return state.recordError(.invalid_operation);

    state.backend.glFramebufferTexture2D(target, attachment, texture_target, native, level);
}

fn legacyClamp(name: Enum) bool {
    return name == 0x2802 or name == 0x2803; // GL_TEXTURE_WRAP_S / GL_TEXTURE_WRAP_T
}

fn glTexParameteri(target: Enum, name: Enum, value: i32) callconv(.c) void {
    const state = current() orelse return;
    const translated = if (target == texture_2d and
        legacyClamp(name) and value == 0x2900) 0x812F else value;

    // GL_CLAMP_TO_EDGE for vanilla's framebuffer blit
    state.backend.glTexParameteri(target, name, translated);
}

fn glTexParameterf(target: Enum, name: Enum, value: f32) callconv(.c) void {
    const state = current() orelse return;
    const translated = if (target == texture_2d and
        legacyClamp(name) and value == 0x2900) 0x812F else value;
    state.backend.glTexParameterf(target, name, translated);
}

fn restoreVertexArray(state: *Context) void {
    if (state.renderer) |*renderer| renderer.restoreVertexArray();
}

fn restoreProgram(state: *Context) void {
    if (state.renderer) |*renderer| renderer.programs.restore();
}

fn uniformEntry(comptime name: []const u8, comptime T: type) Proc {
    const params = @typeInfo(@typeInfo(T).pointer.child).@"fn".params;
    return @ptrCast(switch (params.len) {
        2 => &struct {
            fn call(location: i32, value: i32) callconv(.c) void {
                const state = current() orelse return;
                restoreProgram(state);
                @field(state.uniforms.?, name)(location, value);
            }
        }.call,
        3 => &struct {
            fn call(location: i32, count: i32, values: params[2].type.?) callconv(.c) void {
                const state = current() orelse return;
                restoreProgram(state);
                @field(state.uniforms.?, name)(location, count, values);
            }
        }.call,
        4 => &struct {
            fn call(
                location: i32,
                count: i32,
                transpose: u8,
                values: [*]const f32,
            ) callconv(.c) void {
                const state = current() orelse return;
                restoreProgram(state);
                @field(state.uniforms.?, name)(location, count, transpose, values);
            }
        }.call,
        else => unreachable,
    });
}

fn glUseProgram(program: u32) callconv(.c) void {
    const state = current() orelse return;
    if (program == 0 and state.program == 0) return;

    state.backend.glUseProgram(program);

    // Only an application shader change needs this query. Keep the fixed draw path
    // free of it, and preserve the previous binding if the new program was rejected.
    var active: i32 = 0;
    state.backend.glGetIntegerv(current_program, @ptrCast(&active));
    const selected: u32 = @bitCast(active);
    if (state.renderer) |*renderer| {
        if (selected != 0 and selected == renderer.programs.bound) return;
        renderer.programs.bound = 0;
    }

    state.program = selected;
}

fn glEnable(capability: Enum) callconv(.c) void {
    const state = current() orelse return;
    if (!state.fixed_state.enabled(capability, state.matrices.active_texture, true)) {
        state.backend.glEnable(capability);
    }
}

fn glDisable(capability: Enum) callconv(.c) void {
    const state = current() orelse return;
    if (!state.fixed_state.enabled(capability, state.matrices.active_texture, false)) {
        state.backend.glDisable(capability);
    }
}

fn glPushAttrib(mask: Enum) callconv(.c) void {
    const state = current() orelse return;
    if (mask != client_attrib_mask) return state.recordError(.invalid_value);
    if (state.attribute_depth == attrib_stack_depth) return state.recordError(.stack_overflow);

    const snapshot = &state.attributes[state.attribute_depth];
    snapshot.fixed_state = state.fixed_state;

    for (native_capabilities, &snapshot.native) |capability, *enabled| {
        enabled.* = state.backend.glIsEnabled(capability) != 0;
    }

    state.attribute_depth += 1;
}

fn glPopAttrib() callconv(.c) void {
    const state = current() orelse return;
    if (state.attribute_depth == 0) return state.recordError(.stack_underflow);

    state.attribute_depth -= 1;
    const snapshot = &state.attributes[state.attribute_depth];

    for (native_capabilities, snapshot.native) |capability, enabled| {
        const current_enable = state.backend.glIsEnabled(capability) != 0;
        if (enabled == current_enable) continue;
        if (enabled) state.backend.glEnable(capability) else state.backend.glDisable(capability);
    }

    const target = &state.fixed_state;
    const saved = &snapshot.fixed_state;
    target.texture_mask = saved.texture_mask;
    target.alpha_test = saved.alpha_test;
    target.fog.enabled = saved.fog.enabled;
    target.lights = saved.lights;
    target.ambient = saved.ambient;
    target.lighting = saved.lighting;
    target.color_material = saved.color_material;
    target.material_color_mask = saved.material_color_mask;
    target.normalize = saved.normalize;
    target.rescale_normal = saved.rescale_normal;
    target.flat = saved.flat;

    target.changed();
}

fn clientEnabled(capability: Enum, enabled: bool) void {
    const state = current() orelse return;
    const slot: geometry.Slot = switch (capability) {
        0x8074 => .position, // GL_VERTEX_ARRAY
        0x8075 => .normal, // GL_NORMAL_ARRAY
        0x8076 => .color, // GL_COLOR_ARRAY
        0x8078 => textureSlot(state), // GL_TEXTURE_COORD_ARRAY
        else => return state.recordError(.invalid_enum),
    };
    state.arrays[@intFromEnum(slot)].enabled = enabled;
}

fn glEnableClientState(capability: Enum) callconv(.c) void {
    clientEnabled(capability, true);
}

fn glDisableClientState(capability: Enum) callconv(.c) void {
    clientEnabled(capability, false);
}

fn setPointer(
    state: *Context,
    slot: geometry.Slot,
    count: i32,
    kind: Enum,
    stride: i32,
    address: ?*const anyopaque,
) void {
    const minimum: i32 = switch (slot) {
        .position => 2,
        .color, .normal => 3,
        else => 1,
    };
    if (count < minimum or count > 4 or stride < 0) return state.recordError(.invalid_value);
    if (geometry.Pointer.componentSize(kind) == null) return state.recordError(.invalid_enum);

    state.arrays[@intFromEnum(slot)].pointer = .{
        .components = count,
        .kind = kind,
        .stride = stride,
        .address = @intFromPtr(address),
        .buffer = state.array_buffer,
    };
}

fn glVertexPointer(
    count: i32,
    kind: Enum,
    stride: i32,
    address: ?*const anyopaque,
) callconv(.c) void {
    const state = current() orelse return;
    setPointer(state, .position, count, kind, stride, address);
}

fn glColorPointer(
    count: i32,
    kind: Enum,
    stride: i32,
    address: ?*const anyopaque,
) callconv(.c) void {
    const state = current() orelse return;
    setPointer(state, .color, count, kind, stride, address);
}

fn glNormalPointer(kind: Enum, stride: i32, address: ?*const anyopaque) callconv(.c) void {
    const state = current() orelse return;
    setPointer(state, .normal, 3, kind, stride, address);
}

fn glTexCoordPointer(
    count: i32,
    kind: Enum,
    stride: i32,
    address: ?*const anyopaque,
) callconv(.c) void {
    const state = current() orelse return;
    setPointer(state, textureSlot(state), count, kind, stride, address);
}

fn glColor4f(r: f32, g: f32, b: f32, a: f32) callconv(.c) void {
    const state = current() orelse return;
    setAttribute(state, .color, .{ r, g, b, a });
}

fn glColor3f(r: f32, g: f32, b: f32) callconv(.c) void {
    glColor4f(r, g, b, 1);
}

fn drawArrays(
    state: *Context,
    arrays: *const [geometry.slot_count]geometry.Array,
    mode: Enum,
    first: i32,
    count: i32,
) void {
    if (first < 0 or count < 0) return state.recordError(.invalid_value);
    if (mode > 7) return state.recordError(.invalid_enum);
    if (count == 0) return;
    if (!arrays[@intFromEnum(geometry.Slot.position)].enabled) {
        return state.recordError(.invalid_operation);
    }

    const renderer = ensureRenderer(state) orelse return;
    if (state.display_lists.recording != null) {
        const stored = renderer.store(
            arrays,
            mode,
            first,
            count,
            state.array_buffer,
            state.copy_read_buffer,
        ) catch
            return state.recordError(.invalid_operation);
        submit(state, .{ .draw = stored });
    } else {
        render(state, renderer, arrays, &state.constants, mode, first, count);
    }
}

fn ensureRenderer(state: *Context) ?*geometry.Renderer {
    if (state.renderer == null) {
        const renderer = geometry.Renderer.init(state.resolve) catch {
            state.recordError(.invalid_operation);
            return null;
        };
        state.renderer = renderer;
    }

    return &state.renderer.?;
}

fn drawState(
    state: *Context,
    arrays: *const [geometry.slot_count]geometry.Array,
    constants: *const immediate.Values,
    mode: Enum,
    first: i32,
    count: i32,
) geometry.Draw {
    return .{
        .arrays = arrays,
        .constants = constants,
        .matrices = &state.matrices,
        .fixed_state = &state.fixed_state,
        .mode = mode,
        .first = first,
        .count = count,
        .array_binding = state.array_buffer,
        .program = state.program,
    };
}

fn render(
    state: *Context,
    renderer: *geometry.Renderer,
    arrays: *const [geometry.slot_count]geometry.Array,
    constants: *const immediate.Values,
    mode: Enum,
    first: i32,
    count: i32,
) void {
    renderer.draw(drawState(state, arrays, constants, mode, first, count)) catch
        state.recordError(.invalid_operation);
}

fn glDrawArrays(mode: Enum, first: i32, count: i32) callconv(.c) void {
    const state = current() orelse return;
    if (state.primitive != null) return state.recordError(.invalid_operation);
    drawArrays(state, &state.arrays, mode, first, count);
}

fn glAlphaFunc(func: Enum, reference: f32) callconv(.c) void {
    const state = current() orelse return;
    if (func < 0x0200 or func > 0x0207) return state.recordError(.invalid_enum);

    state.fixed_state.alpha_func = @intCast(func - 0x0200);
    state.fixed_state.alpha_ref = std.math.clamp(reference, 0, 1);
    state.fixed_state.changed();
}

fn glFogi(name: Enum, value: i32) callconv(.c) void {
    glFogf(name, @floatFromInt(value));
}

fn glFogf(name: Enum, value: f32) callconv(.c) void {
    const state = current() orelse return;
    const fog = &state.fixed_state.fog;

    if (name == 0x0B65) { // GL_FOG_MODE
        const mode: i32 = if (value == 0x0800)
            1
        else if (value == 0x0801)
            2
        else if (value == 0x2601)
            3
        else
            return state.recordError(.invalid_enum);
        if (fog.mode == mode) return;

        fog.mode = mode;
    } else {
        const field = switch (name) {
            0x0B62 => if (value < 0) return state.recordError(.invalid_value) else &fog.density,
            0x0B63 => &fog.start,
            0x0B64 => &fog.end,
            else => return state.recordError(.invalid_enum),
        };
        if (field.* == value) return;

        field.* = value;
    }

    fog.updateCoefficients();
    state.fixed_state.changed();
}

fn glFogfv(name: Enum, values: [*]const f32) callconv(.c) void {
    if (name != 0x0B66) return glFogf(name, values[0]);

    const state = current() orelse return;
    state.fixed_state.fog.color = values[0..4].*;
    state.fixed_state.changed();
}

fn glColorMaterial(face: Enum, mode: Enum) callconv(.c) void {
    const state = current() orelse return;

    // The vanilla client uses one-sided lighting and changes the front material.
    if (face != 0x0404 and face != 0x0408) return state.recordError(.invalid_enum);

    const mask: u2 = switch (mode) {
        0x1200 => 1, // GL_AMBIENT
        0x1201 => 2, // GL_DIFFUSE
        0x1602 => 3, // GL_AMBIENT_AND_DIFFUSE
        else => return state.recordError(.invalid_enum),
    };

    if (state.fixed_state.material_color_mask != mask) {
        state.fixed_state.material_color_mask = mask;
        state.fixed_state.changed();
    }
}

fn glLightfv(light: Enum, name: Enum, values: [*]const f32) callconv(.c) void {
    const state = current() orelse return;
    if (light < 0x4000 or light > 0x4001) return state.recordError(.invalid_enum);

    const target = &state.fixed_state.lights[light - 0x4000];
    const v = values[0..4].*;

    switch (name) {
        0x1200 => target.ambient = v,
        0x1201 => target.diffuse = v,
        0x1202 => if (v[0] != 0 or v[1] != 0 or v[2] != 0) return state.recordError(.invalid_value),
        0x1203 => { // GL_POSITION, directional lights in the first scope
            if (v[3] != 0) return state.recordError(.invalid_value);
            const eye = matrix.transform(state.matrices.get(.modelview).*, v);
            target.setEyeDirection(eye[0..3].*);
        },
        else => return state.recordError(.invalid_enum),
    }

    state.fixed_state.changed();
}

fn glLightModelfv(name: Enum, values: [*]const f32) callconv(.c) void {
    const state = current() orelse return;
    if (name != 0x0B53) return state.recordError(.invalid_enum); // GL_LIGHT_MODEL_AMBIENT

    state.fixed_state.ambient = values[0..4].*;
    state.fixed_state.changed();
}

fn glNormal3f(x: f32, y: f32, z: f32) callconv(.c) void {
    const state = current() orelse return;
    setAttribute(state, .normal, .{ x, y, z, 1 });
}

fn glShadeModel(mode: Enum) callconv(.c) void {
    const state = current() orelse return;
    if (mode != 0x1D00 and mode != 0x1D01) return state.recordError(.invalid_enum);

    state.fixed_state.flat = mode == 0x1D00;
    state.fixed_state.changed();
}

fn glMultiTexCoord2f(unit: Enum, s: f32, t: f32) callconv(.c) void {
    const state = current() orelse return;
    if (unit < texture0 or unit >= texture0 +
        matrix.texture_units) return state.recordError(.invalid_enum);

    const slot: geometry.Slot = @enumFromInt(@intFromEnum(geometry.Slot.uv) + unit - texture0);
    setAttribute(state, slot, .{ s, t, 0, 1 });
}

fn glTexCoord2f(s: f32, t: f32) callconv(.c) void {
    glMultiTexCoord2f(texture0, s, t);
}

fn glTexEnvi(target: Enum, name: Enum, value: i32) callconv(.c) void {
    const state = current() orelse return;
    if (target != texture_env or name != texture_env_mode) return state.recordError(.invalid_enum);

    const bit = @as(u32, 1) << @as(u5, @intCast(state.matrices.active_texture));
    state.fixed_state.replace_mask = switch (value) {
        0x2100 => state.fixed_state.replace_mask & ~bit, // GL_MODULATE
        0x1E01 => state.fixed_state.replace_mask | bit, // GL_REPLACE
        else => return state.recordError(.invalid_enum),
    };
    state.fixed_state.changed();
}

fn glTexEnvf(target: Enum, name: Enum, value: f32) callconv(.c) void {
    // Valid values of GL_TEXTURE_ENV_MODE are exactly representable as floats.
    glTexEnvi(target, name, if (value == 0x2100) 0x2100 else if (value == 0x1E01) 0x1E01 else 0);
}

fn glTexEnvfv(target: Enum, name: Enum, values: [*]const f32) callconv(.c) void {
    glTexEnvf(target, name, values[0]);
}

fn applyMatrix(state: *Context, op: lists.MatrixCommand) void {
    switch (op) {
        .mode => |mode| state.matrices.mode = mode,
        .identity => state.matrices.get(state.matrices.mode).* = matrix.identity,
        .multiply => |transform| {
            const top = state.matrices.get(state.matrices.mode);
            top.* = matrix.multiply(top.*, transform);
        },
        .push => if (!state.matrices.push()) state.recordError(.stack_overflow),
        .pop => if (!state.matrices.pop()) state.recordError(.stack_underflow),
    }
}

fn changeMatrix(state: *Context, op: lists.MatrixCommand) void {
    if (state.primitive != null) return state.recordError(.invalid_operation);
    if (state.display_lists.recording != null) {
        recordMatrix(state, op);
    } else {
        applyMatrix(state, op);
    }
}

noinline fn recordMatrix(state: *Context, op: lists.MatrixCommand) void {
    submit(state, .{ .matrix = op });
}

fn flushListDraws(state: *Context, batch: *geometry.ListBatch) void {
    if (batch.len == 0) return;

    defer {
        batch.len = 0;
        batch.vertices = 0;
    }
    const renderer = ensureRenderer(state) orelse return;
    const first = batch.draws[0];

    // Rebasing index values can change the effect of an application restart index.
    const primitive_restart = 0x8F9D;

    if (batch.len > 1 and state.backend.glIsEnabled(primitive_restart) == 0) {
        const frame = drawState(state, &first.arrays, &state.constants, first.mode, 0, first.count);
        if (renderer.drawListBatch(batch, frame)) |_| return else |_| {}
    }

    for (batch.draws[0..batch.len]) |draw| {
        render(state, renderer, &draw.arrays, &state.constants, draw.mode, 0, draw.count);
    }
}

fn executeList(state: *Context, name: u32, depth: usize, batch: ?*geometry.ListBatch) void {
    if (depth == max_list_depth) return;
    const list = state.display_lists.entries.get(name) orelse return;
    for (list.items) |*item| execute(state, item, depth + 1, batch);
}

fn execute(
    state: *Context,
    command: *const lists.Command,
    depth: usize,
    batch: ?*geometry.ListBatch,
) void {
    // Nested calls share the current batch. Commands that affect state or
    // replay immediate-mode vertices must see all preceding draws submitted.
    if (batch) |pending| switch (command.*) {
        .draw, .call, .call_offset => {},
        else => flushListDraws(state, pending),
    };

    switch (command.*) {
        .matrix => |op| if (state.primitive == null)
            applyMatrix(state, op)
        else
            state.recordError(.invalid_operation),
        .attribute => |value| applyAttribute(state, value.slot, value.value),
        .draw => |*draw| {
            if (state.primitive != null) return state.recordError(.invalid_operation);
            if (batch) |pending| {
                if (state.program == 0 and draw.batch_offset != null) {
                    if (pending.append(draw)) return;
                    flushListDraws(state, pending);
                    if (pending.append(draw)) return;
                }

                flushListDraws(state, pending);
            }

            const renderer = ensureRenderer(state) orelse return;
            render(state, renderer, &draw.arrays, &state.constants, draw.mode, 0, draw.count);
        },
        .primitive => |primitive| replayPrimitive(state, primitive, depth),
        .call => |name| executeList(state, name, depth, batch),
        .call_offset => |offset| executeList(
            state,
            state.display_lists.base +% offset,
            depth,
            batch,
        ),
        .base => |base| if (state.primitive == null) {
            state.display_lists.base = base;
        } else state.recordError(.invalid_operation),
    }
}

fn submit(state: *Context, command: lists.Command) void {
    if (state.display_lists.recording) |recording| {
        state.display_lists.append(command) catch {
            command.release(if (state.renderer) |*renderer| renderer else null);
            state.recordError(.out_of_memory);
            return;
        };
        if (!recording.execute) return;
    }

    switch (command) {
        .call, .call_offset => {
            var batch: geometry.ListBatch = .{};
            execute(state, &command, 0, &batch);
            flushListDraws(state, &batch);
        },
        else => execute(state, &command, 0, null),
    }
}

fn setAttribute(state: *Context, slot: geometry.Slot, value: [4]f32) void {
    if (state.display_lists.recording != null) {
        recordAttribute(state, slot, value);
    } else {
        applyAttribute(state, slot, value);
    }
}

fn applyAttribute(state: *Context, slot: geometry.Slot, value: [4]f32) void {
    if (state.primitive != null) state.immediate.attributeChanged(slot);
    state.constants[@intFromEnum(slot)] = value;
}

noinline fn recordAttribute(state: *Context, slot: geometry.Slot, value: [4]f32) void {
    const attribute: lists.Attribute = .{ .slot = slot, .value = value };
    if (state.primitive != null) {
        recordPrimitiveStep(state, .{ .attribute = attribute });
    } else {
        submit(state, .{ .attribute = attribute });
    }
}

fn glGenLists(range: i32) callconv(.c) u32 {
    const state = current() orelse return 0;
    if (range < 0) {
        state.recordError(.invalid_value);
        return 0;
    }

    return state.display_lists.reserve(@intCast(range)) orelse 0;
}

fn glNewList(name: u32, mode: Enum) callconv(.c) void {
    const state = current() orelse return;
    if (name == 0) return state.recordError(.invalid_value);
    if (mode != 0x1300 and mode != 0x1301) return state.recordError(.invalid_enum);
    if (state.display_lists.recording != null or
        state.primitive != null) return state.recordError(.invalid_operation);

    state.display_lists.recording = .{ .name = name, .execute = mode == 0x1301 };
}

fn glEndList() callconv(.c) void {
    const state = current() orelse return;
    if (state.display_lists.recording == null or
        state.primitive != null) return state.recordError(.invalid_operation);

    const old = state.display_lists.finish() catch return state.recordError(.out_of_memory);
    if (old) |list| lists.State.free(list, if (state.renderer) |*gpu| gpu else null);
}

fn glCallList(name: u32) callconv(.c) void {
    const state = current() orelse return;
    if (state.primitive != null and state.display_lists.recording != null) {
        recordPrimitiveStep(state, .{ .call = name });
    } else {
        submit(state, .{ .call = name });
    }
}

fn glCallLists(count: i32, kind: Enum, offsets: ?[*]const u8) callconv(.c) void {
    const state = current() orelse return;
    if (count < 0) return state.recordError(.invalid_value);

    const format = std.enums.fromInt(lists.OffsetType, kind) orelse
        return state.recordError(.invalid_enum);
    if (count == 0) return;

    const data = offsets orelse return state.recordError(.invalid_value);
    const length: usize = @intCast(count);
    const width = format.width();

    if (state.display_lists.recording == null) {
        var batch: geometry.ListBatch = .{};
        for (0..length) |i| {
            executeList(state, state.display_lists.base +% format.read(data +
                i * width), 0, &batch);
        }

        flushListDraws(state, &batch);
    } else if (state.primitive != null) {
        for (0..length) |i| recordPrimitiveStep(state, .{ .call_offset = format.read(data +
            i * width) });
    } else {
        for (0..length) |i| submit(state, .{ .call_offset = format.read(data + i * width) });
    }
}

fn glListBase(base: u32) callconv(.c) void {
    const state = current() orelse return;
    if (state.primitive != null) return state.recordError(.invalid_operation);
    submit(state, .{ .base = base });
}

fn glDeleteLists(first: u32, range: i32) callconv(.c) void {
    const state = current() orelse return;
    if (range < 0) return state.recordError(.invalid_value);

    const end = @min(@as(u64, first) + @as(u64, @intCast(range)), @as(u64, std.math.maxInt(u32)) +
        1);

    // Most deletes remove a small contiguous run of generated names.
    for (first..end) |id| {
        if (state.display_lists.entries.fetchRemove(@intCast(id))) |entry| {
            lists.State.free(entry.value, if (state.renderer) |*gpu| gpu else null);
        }
    }
}

fn glBegin(mode: Enum) callconv(.c) void {
    const state = current() orelse return;
    if (state.primitive != null) return state.recordError(.invalid_operation);
    if (mode > 7) return state.recordError(.invalid_enum);

    state.primitive = mode;
    if (state.display_lists.recording != null) {
        state.recorded_steps.clearRetainingCapacity();
        state.primitive_recording_failed = false;
    } else {
        state.immediate.begin(.empty);
    }
}

fn glVertex3f(x: f32, y: f32, z: f32) callconv(.c) void {
    const state = current() orelse return;
    if (state.primitive == null) return state.recordError(.invalid_operation);
    if (state.display_lists.recording != null) {
        recordPrimitiveStep(state, .{ .vertex = .{ x, y, z } });
    } else {
        state.immediate.append(.{ x, y, z }, &state.constants) catch
            state.recordError(.out_of_memory);
    }
}

fn renderImmediate(state: *Context, mode: Enum) void {
    const count = std.math.cast(i32, state.immediate.count) orelse
        return state.recordError(.invalid_value);
    if (count == 0) return;

    const renderer = ensureRenderer(state) orelse return;
    const arrays = state.immediate.arrays();
    render(state, renderer, &arrays, &state.immediate.first, mode, 0, count);
}

fn recordPrimitiveStep(state: *Context, step: lists.PrimitiveStep) void {
    if (state.primitive_recording_failed) return;

    state.recorded_steps.append(std.heap.c_allocator, step) catch {
        state.primitive_recording_failed = true;
        state.recordError(.out_of_memory);
    };
}

fn replayPrimitive(state: *Context, primitive: lists.Primitive, depth: usize) void {
    if (state.primitive != null) return state.recordError(.invalid_operation);

    state.immediate.begin(.empty);
    state.primitive = primitive.mode;
    for (primitive.steps) |step| {
        switch (step) {
            .attribute => |attribute| applyAttribute(state, attribute.slot, attribute.value),
            .call => |name| executeList(state, name, depth, null),
            .call_offset => |offset| executeList(
                state,
                state.display_lists.base +% offset,
                depth,
                null,
            ),
            .vertex => |position| state.immediate.append(position, &state.constants) catch {
                state.recordError(.out_of_memory);
                state.primitive = null;
                return;
            },
        }
    }

    state.primitive = null;
    renderImmediate(state, primitive.mode);
}

fn storePrimitiveSteps(state: *Context, mode: Enum) void {
    const steps = std.heap.c_allocator.dupe(lists.PrimitiveStep, state.recorded_steps.items) catch
        return state.recordError(.out_of_memory);
    submit(state, .{ .primitive = .{ .mode = mode, .steps = steps } });
}

fn storePrimitive(state: *Context, mode: Enum) void {
    if (state.primitive_recording_failed) return;

    var written: immediate.Fields = .empty;
    var vertex_attributes: immediate.Fields = .empty;
    var vertex_count: usize = 0;

    for (state.recorded_steps.items) |step| {
        switch (step) {
            .attribute => |attribute| written.insert(attribute.slot),
            .vertex => {
                if (vertex_count == 0) vertex_attributes = written;
                if (!vertex_attributes.eql(written)) return storePrimitiveSteps(state, mode);
                vertex_count += 1;
            },
            .call, .call_offset => return storePrimitiveSteps(state, mode),
        }
    }

    // Attributes never set before a vertex stay disabled and are read from the caller.
    const count = std.math.cast(i32, vertex_count) orelse return state.recordError(.invalid_value);
    const commands = &state.display_lists.recording.?.commands;
    commands.ensureUnusedCapacity(std.heap.c_allocator, written.count() + @intFromBool(count >
        0)) catch
        return state.recordError(.out_of_memory);
    state.immediate.begin(vertex_attributes);
    var values = state.constants;
    for (state.recorded_steps.items) |step| {
        switch (step) {
            .attribute => |attribute| values[@intFromEnum(attribute.slot)] = attribute.value,
            .vertex => |position| state.immediate.append(position, &values) catch
                return state.recordError(.out_of_memory),
            .call, .call_offset => unreachable,
        }
    }

    if (count > 0) {
        const renderer = ensureRenderer(state) orelse return;
        const arrays = state.immediate.arrays();
        const draw = renderer.store(
            &arrays,
            mode,
            0,
            count,
            state.array_buffer,
            state.copy_read_buffer,
        ) catch
            return state.recordError(.invalid_operation);

        submit(state, .{ .draw = draw });
    }

    var changed = written.iterator();
    while (changed.next()) |slot| {
        submit(state, .{ .attribute = .{ .slot = slot, .value = values[@intFromEnum(slot)] } });
    }
}

fn glEnd() callconv(.c) void {
    const state = current() orelse return;
    const mode = state.primitive orelse return state.recordError(.invalid_operation);
    state.primitive = null;

    if (state.display_lists.recording != null) {
        storePrimitive(state, mode);
    } else {
        renderImmediate(state, mode);
    }
}
