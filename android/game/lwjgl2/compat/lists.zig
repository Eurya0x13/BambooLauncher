const std = @import("std");
const geometry = @import("geometry.zig");
const matrix = @import("matrix.zig");

const allocator = std.heap.c_allocator;
const endian = @import("builtin").cpu.arch.endian();

pub const OffsetType = enum(u32) {
    byte = 0x1400,
    unsigned_byte = 0x1401,
    short = 0x1402,
    unsigned_short = 0x1403,
    int = 0x1404,
    unsigned_int = 0x1405,
    float = 0x1406,
    two_bytes = 0x1407,
    three_bytes = 0x1408,
    four_bytes = 0x1409,

    pub fn width(self: OffsetType) usize {
        return switch (self) {
            .byte, .unsigned_byte => 1,
            .short, .unsigned_short, .two_bytes => 2,
            .three_bytes => 3,
            .int, .unsigned_int, .float, .four_bytes => 4,
        };
    }

    pub fn read(self: OffsetType, bytes: [*]const u8) u32 {
        return switch (self) {
            .byte => @bitCast(@as(i32, @as(i8, @bitCast(bytes[0])))),
            .unsigned_byte => bytes[0],
            .short => @bitCast(@as(i32, std.mem.readInt(i16, bytes[0..2], endian))),
            .unsigned_short => std.mem.readInt(u16, bytes[0..2], endian),
            .int, .unsigned_int => std.mem.readInt(u32, bytes[0..4], endian),
            .float => blk: {
                const value: f32 = @bitCast(std.mem.readInt(u32, bytes[0..4], endian));
                if (!(value >= -2147483648 and value < 2147483648)) break :blk 0x80000000;
                break :blk @bitCast(@as(i32, @intFromFloat(value)));
            },
            .two_bytes => std.mem.readInt(u16, bytes[0..2], .big),
            .three_bytes => std.mem.readInt(u24, bytes[0..3], .big),
            .four_bytes => std.mem.readInt(u32, bytes[0..4], .big),
        };
    }
};

pub const MatrixCommand = union(enum) {
    mode: matrix.Mode,
    identity,
    multiply: matrix.Matrix,
    push,
    pop,
};

pub const Attribute = struct { slot: geometry.Slot, value: [4]f32 };

pub const PrimitiveStep = union(enum) {
    attribute: Attribute,
    vertex: [3]f32,
    call: u32,
    call_offset: u32,
};

pub const Primitive = struct {
    mode: u32,
    steps: []const PrimitiveStep,
};

pub const Command = union(enum) {
    matrix: MatrixCommand,
    attribute: Attribute,
    draw: geometry.StoredDraw,
    primitive: Primitive,
    call: u32,
    call_offset: u32,
    base: u32,

    pub fn release(self: Command, renderer: ?*geometry.Renderer) void {
        switch (self) {
            .draw => |draw| draw.release(renderer),
            .primitive => |primitive| allocator.free(primitive.steps),
            else => {},
        }
    }
};

pub const List = std.ArrayListUnmanaged(Command);

pub const Recording = struct {
    name: u32,
    execute: bool,
    commands: List = .empty,
};

pub const State = struct {
    next_name: u64 = 1,
    base: u32 = 0,
    recording: ?Recording = null,
    entries: std.AutoHashMapUnmanaged(u32, List) = .empty,

    pub fn reserve(self: *State, range: u32) ?u32 {
        if (range == 0) return 0;
        if (self.next_name + range - 1 > std.math.maxInt(u32)) return null;

        const first: u32 = @intCast(self.next_name);
        self.next_name += range;
        return first;
    }

    pub fn append(self: *State, command: Command) !void {
        try self.recording.?.commands.append(allocator, command);
    }

    pub fn finish(self: *State) !?List {
        const finished = self.recording.?;
        const slot = try self.entries.getOrPut(allocator, finished.name);
        const old = if (slot.found_existing) slot.value_ptr.* else null;
        slot.value_ptr.* = finished.commands;
        self.next_name = @max(self.next_name, @as(u64, finished.name) + 1);
        self.recording = null;

        return old;
    }

    pub fn free(list: List, renderer: ?*geometry.Renderer) void {
        for (list.items) |command| command.release(renderer);
        var storage = list;
        storage.deinit(allocator);
    }

    // Called as the host retires the EGL Context. EGL frees the buffer objects.
    pub fn deinit(self: *State) void {
        if (self.recording) |pending| free(pending.commands, null);

        var entries = self.entries.valueIterator();
        while (entries.next()) |list| free(list.*, null);

        self.entries.deinit(allocator);
    }
};
