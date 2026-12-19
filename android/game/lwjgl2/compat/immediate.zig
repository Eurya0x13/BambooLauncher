const std = @import("std");
const geometry = @import("geometry.zig");

const allocator = std.heap.c_allocator;
pub const Values = [geometry.slot_count][4]f32;
pub const Fields = std.EnumSet(geometry.Slot);

fn components(slot: geometry.Slot) usize {
    return switch (slot) {
        .position, .normal => 3,
        .color => 4,
        .uv, .light_uv, .aux_uv => 2,
    };
}

const Layout = struct {
    offsets: [geometry.slot_count]usize = @splat(0),
    attributes: Fields = .empty,
    stride: usize = components(.position),

    fn add(self: *Layout, slot: geometry.Slot) void {
        self.offsets[@intFromEnum(slot)] = self.stride;
        self.attributes.insert(slot);
        self.stride += components(slot);
    }

    fn write(self: *const Layout, dest: []f32, values: *const Values, fields: Fields) void {
        var items = fields.iterator();
        while (items.next()) |slot| {
            const index = @intFromEnum(slot);
            const size = components(slot);
            @memcpy(dest[self.offsets[index]..][0..size], values[index][0..size]);
        }
    }
};

pub const Capture = struct {
    data: std.ArrayListUnmanaged(f32) = .empty,
    count: usize = 0,
    first: Values = undefined,
    layout: Layout = .{},
    pending: Fields = .empty,

    pub fn deinit(self: *Capture) void {
        self.data.deinit(allocator);
    }

    pub fn begin(self: *Capture, stored_attributes: Fields) void {
        self.data.clearRetainingCapacity();
        self.count = 0;
        self.layout = .{};
        self.pending = .empty;

        // A static display-list draw owns the attributes explicitly set in the list.
        var attributes = stored_attributes.iterator();

        while (attributes.next()) |slot| self.layout.add(slot);
    }

    pub fn attributeChanged(self: *Capture, slot: geometry.Slot) void {
        if (self.count != 0 and !self.layout.attributes.contains(slot)) self.pending.insert(slot);
    }

    fn promoteFields(self: *Capture, values: *const Values) !void {
        var next = self.layout;
        var added: Fields = .empty;
        var pending = self.pending.iterator();

        while (pending.next()) |slot| {
            const i = @intFromEnum(slot);
            if (std.mem.eql(
                u8,
                std.mem.asBytes(&self.first[i]),
                std.mem.asBytes(&values[i]),
            )) continue;

            next.add(slot);
            added.insert(slot);
        }

        if (next.stride != self.layout.stride) {
            const capacity = std.math.mul(usize, self.count +
                1, next.stride) catch return error.OutOfMemory;
            try self.data.ensureTotalCapacity(allocator, capacity);
            self.data.items.len = self.count * next.stride;

            // Grow in place, preserving the attributes used by earlier vertices.
            var i = self.count;

            while (i > 0) {
                i -= 1;
                const dest = self.data.items[i * next.stride ..][0..next.stride];
                const prior = self.data.items[i * self.layout.stride ..][0..self.layout.stride];

                @memmove(dest[0..prior.len], prior);
                next.write(dest, &self.first, added);
            }

            self.layout = next;
        }

        self.pending = .empty;
    }

    pub fn append(self: *Capture, position: [3]f32, values: *const Values) !void {
        if (self.count == 0) self.first = values.*;
        if (!self.pending.eql(.empty)) try self.promoteFields(values);

        const vertex = try self.data.addManyAsSlice(allocator, self.layout.stride);
        @memcpy(vertex[0..position.len], &position);
        self.layout.write(vertex, values, self.layout.attributes);
        self.count += 1;
    }

    pub fn arrays(self: *const Capture) [geometry.slot_count]geometry.Array {
        var result: [geometry.slot_count]geometry.Array = @splat(.{});
        var fields = self.layout.attributes;
        fields.insert(.position);
        var items = fields.iterator();
        while (items.next()) |slot| {
            const i = @intFromEnum(slot);
            result[i] = .{
                .enabled = true,
                .pointer = .{
                    .components = @intCast(components(slot)),
                    .kind = 0x1406, // GL_FLOAT
                    .stride = @intCast(self.layout.stride * @sizeOf(f32)),
                    .address = @intFromPtr(self.data.items.ptr + self.layout.offsets[i]),
                },
            };
        }

        return result;
    }
};
