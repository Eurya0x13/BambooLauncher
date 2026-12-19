const std = @import("std");
const gl = @import("legacy_gl");

const Void = *const fn () callconv(.c) void;
const EnumProc = *const fn (u32) callconv(.c) void;
const VectorProc = *const fn (f32, f32, f32) callconv(.c) void;
const QueryMatrix = *const fn (u32, [*]f32) callconv(.c) void;
const QueryInt = *const fn (u32, [*]i32) callconv(.c) void;
const GetError = *const fn () callconv(.c) u32;

const identity: [16]f32 = .{
    1, 0, 0, 0,
    0, 1, 0, 0,
    0, 0, 1, 0,
    0, 0, 0, 1,
};

var fail_float_query = false;
var lookups: usize = 0;
var active_texture: u32 = 0;
var backend_error: u32 = 0;

fn fakeActiveTexture(unit: u32) callconv(.c) void {
    active_texture = unit;
}

fn fakeGetError() callconv(.c) u32 {
    const previous = backend_error;
    backend_error = 0;
    return previous;
}

fn fakeGetFloat(_: u32, values: [*]f32) callconv(.c) void {
    values[0] = 8;
}

fn fakeGetInt(_: u32, values: [*]i32) callconv(.c) void {
    values[0] = 42;
}

fn fakeClear(_: u32) callconv(.c) void {}

fn fakeBindBuffer(_: u32, _: u32) callconv(.c) void {}

fn fakeGenBuffers(_: i32, _: [*]u32) callconv(.c) void {}

fn fakeDeleteBuffers(_: i32, _: [*]const u32) callconv(.c) void {}

fn fakeFramebufferTexture(_: u32, _: u32, _: u32, _: u32, _: i32) callconv(.c) void {}

fn fakeTextureParameteri(_: u32, _: u32, _: i32) callconv(.c) void {}

fn fakeTextureParameterf(_: u32, _: u32, _: f32) callconv(.c) void {}

fn fakeIsEnabled(_: u32) callconv(.c) u8 {
    return 0;
}

fn fakeResolver(name: [*:0]const u8) callconv(.c) ?gl.Proc {
    lookups += 1;
    const symbol = std.mem.span(name);
    if (std.mem.eql(u8, symbol, "glActiveTexture")) return @ptrCast(&fakeActiveTexture);
    if (std.mem.eql(u8, symbol, "glGetError")) return @ptrCast(&fakeGetError);
    if (std.mem.eql(u8, symbol, "glGetFloatv") and
        !fail_float_query) return @ptrCast(&fakeGetFloat);

    if (std.mem.eql(u8, symbol, "glGetIntegerv")) return @ptrCast(&fakeGetInt);
    if (std.mem.eql(u8, symbol, "glBindBuffer")) return @ptrCast(&fakeBindBuffer);
    if (std.mem.eql(u8, symbol, "glBindTexture")) return @ptrCast(&fakeBindBuffer);
    if (std.mem.eql(u8, symbol, "glGenTextures")) return @ptrCast(&fakeGenBuffers);
    if (std.mem.eql(u8, symbol, "glDeleteTextures")) return @ptrCast(&fakeDeleteBuffers);
    if (std.mem.eql(u8, symbol, "glDeleteBuffers")) return @ptrCast(&fakeDeleteBuffers);
    if (std.mem.eql(u8, symbol, "glFramebufferTexture2D")) return @ptrCast(&fakeFramebufferTexture);
    if (std.mem.eql(u8, symbol, "glTexParameteri")) return @ptrCast(&fakeTextureParameteri);
    if (std.mem.eql(u8, symbol, "glTexParameterf")) return @ptrCast(&fakeTextureParameterf);
    if (std.mem.eql(u8, symbol, "glIsEnabled")) return @ptrCast(&fakeIsEnabled);
    if (std.mem.eql(u8, symbol, "glEnable")) return @ptrCast(&fakeClear);
    if (std.mem.eql(u8, symbol, "glDisable")) return @ptrCast(&fakeClear);
    if (std.mem.eql(u8, symbol, "glUseProgram")) return @ptrCast(&fakeClear);
    if (std.mem.eql(u8, symbol, "glClear")) return @ptrCast(&fakeClear);
    if (std.mem.eql(u8, symbol, "glGenBuffers")) return @ptrCast(&fakeGenBuffers);

    return null;
}

fn proc(comptime T: type, name: [*:0]const u8) !T {
    return @ptrCast(gl.bambooLegacyGlGetProcAddress(name) orelse return error.MissingEntryPoint);
}

test "backend forwards GL functions and refuses an incomplete table" {
    var token: u8 = 0;
    defer gl.bambooLegacyGlDestroy(&token);
    fail_float_query = true;
    try std.testing.expect(!gl.bambooLegacyGlBind(&token, fakeResolver));
    try std.testing.expectEqual(null, gl.bambooLegacyGlGetProcAddress("glClear"));
    fail_float_query = false;
    try std.testing.expect(gl.bambooLegacyGlBind(&token, fakeResolver));

    try std.testing.expectEqual(@as(
        gl.Proc,
        @ptrCast(&fakeClear),
    ), gl.bambooLegacyGlGetProcAddress("glClear"));
    try std.testing.expectEqual(@as(
        gl.Proc,
        @ptrCast(&fakeGenBuffers),
    ), gl.bambooLegacyGlGetProcAddress("glGenBuffersARB"));
    try std.testing.expectEqual(null, gl.bambooLegacyGlGetProcAddress("glUnknown"));
    const query_int = try proc(QueryInt, "glGetIntegerv");
    var integer: [1]i32 = undefined;
    query_int(0x0D33, &integer); // GL_MAX_TEXTURE_SIZE
    try std.testing.expectEqual(42, integer[0]);

    const before = lookups;
    for (0..8) |_| query_int(0x0BA0, &integer); // GL_MATRIX_MODE

    try std.testing.expectEqual(0x1700, integer[0]);
    try std.testing.expectEqual(before, lookups);
}

test "modelview and projection use OpenGL column-major post multiplication" {
    var token: u8 = 0;
    defer gl.bambooLegacyGlDestroy(&token);
    try std.testing.expect(gl.bambooLegacyGlBind(&token, fakeResolver));
    const translate = try proc(VectorProc, "glTranslatef");
    const scale = try proc(VectorProc, "glScalef");
    const model = try proc(QueryMatrix, "glGetFloatv");
    const set_mode = try proc(EnumProc, "glMatrixMode");
    const ortho = try proc(*const fn (f64, f64, f64, f64, f64, f64) callconv(.c) void, "glOrtho");
    const rotate = try proc(*const fn (f32, f32, f32, f32) callconv(.c) void, "glRotatef");

    translate(5, 6, 7);
    scale(2, 3, 4);
    rotate(90, 0, 0, 2);
    var state: [16]f32 = undefined;
    model(0x0BA6, &state);
    const expected: [16]f32 = .{ 0, 3, 0, 0, -2, 0, 0, 0, 0, 0, 4, 0, 5, 6, 7, 1 };
    for (expected, state) |want, got| try std.testing.expectApproxEqAbs(want, got, 0.00001);

    set_mode(0x1701);
    ortho(0, 8, 0, 4, -2, 2);
    model(0x0BA7, &state);
    try std.testing.expectEqual(
        [16]f32{ 0.25, 0, 0, 0, 0, 0.5, 0, 0, 0, 0, -0.5, 0, -1, -1, 0, 1 },
        state,
    );
    ortho(3, 3, 0, 4, -2, 2);
    const get_error = try proc(GetError, "glGetError");
    try std.testing.expectEqual(0x0501, get_error());
    try std.testing.expectEqual(0, get_error());
    model(0x0BA6, &state);
    try std.testing.expectEqualSlices(f32, expected[12..16], state[12..16]);
}

test "matrix stacks, texture units and retained state across surface detaches" {
    var token: u8 = 0;
    var replacement: u8 = 0;
    defer gl.bambooLegacyGlDestroy(&replacement);
    defer gl.bambooLegacyGlDestroy(&token);
    try std.testing.expect(gl.bambooLegacyGlBind(&token, fakeResolver));
    const set_mode = try proc(EnumProc, "glMatrixMode");
    const active = try proc(EnumProc, "glActiveTextureARB");
    const push = try proc(Void, "glPushMatrix");
    const pop = try proc(Void, "glPopMatrix");
    const translate = try proc(VectorProc, "glTranslatef");
    const get_error = try proc(GetError, "glGetError");
    const query = try proc(QueryMatrix, "glGetFloatv");

    set_mode(0x1702);
    active(0x84C2);
    try std.testing.expectEqual(0x84C2, active_texture);
    translate(0, 2, 0);
    push();
    translate(0, 1, 0);
    push();
    try std.testing.expectEqual(0x0503, get_error());
    pop();
    pop();
    try std.testing.expectEqual(0x0504, get_error());
    backend_error = 0x0502;
    set_mode(0);
    try std.testing.expectEqual(0x0500, get_error());
    try std.testing.expectEqual(0x0502, get_error());

    var values: [16]f32 = undefined;
    active(0x84C0);
    query(0x0BA8, &values);
    try std.testing.expectEqual(identity, values);
    active(0x84C2);
    try std.testing.expect(gl.bambooLegacyGlBind(null, null));
    try std.testing.expectEqual(null, gl.bambooLegacyGlGetProcAddress("glTranslatef"));
    try std.testing.expect(!gl.bambooLegacyGlBind(&replacement, fakeResolver));
    try std.testing.expect(gl.bambooLegacyGlBind(&token, null));
    query(0x0BA8, &values);
    try std.testing.expectEqual(2, values[13]);
    gl.bambooLegacyGlDestroy(&token);
    try std.testing.expect(gl.bambooLegacyGlBind(&replacement, fakeResolver));
    query(0x0BA8, &values);
    try std.testing.expectEqual(identity, values);
}
