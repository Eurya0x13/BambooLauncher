const std = @import("std");
const api = @import("api.zig");
const fixed = @import("fixed.zig");
const matrix = @import("matrix.zig");
const shader = @import("shader.zig");

pub const array_buffer = 0x8892;
pub const element_array_buffer = 0x8893;
pub const copy_read_buffer = 0x8F36;
const quads = 0x0007;
const triangles = 0x0004;
const stream_draw = 0x88E0;
const static_draw = 0x88E4;
const unsigned_int = 0x1405;
const upload_capacity = 1024 * 1024;
const upload_alignment = 16;
const persistent_write = 0x00C2; // GL_MAP_WRITE_BIT | GL_MAP_PERSISTENT_BIT | GL_MAP_COHERENT_BIT
const list_page_bytes = 128 * 1024;
const max_list_pages = 64;
const max_batch_vertices = list_page_bytes / (2 * @sizeOf(u32));

pub const Slot = enum(usize) { position, color, uv, light_uv, aux_uv, normal };
pub const slot_count = @typeInfo(Slot).@"enum".fields.len;

pub const Pointer = struct {
    components: i32 = 0,
    kind: u32 = 0,
    stride: i32 = 0,
    address: usize = 0,
    buffer: u32 = 0,

    pub fn componentSize(kind: u32) ?usize {
        return switch (kind) {
            0x1400, 0x1401 => 1,
            0x1402, 0x1403 => 2,
            0x1404, 0x1405, 0x1406 => 4,
            else => null,
        };
    }
};

pub const Array = struct { enabled: bool = false, pointer: Pointer = .{} };

const Attribute = struct {
    enabled: bool = false,
    components: i32 = 0,
    kind: u32 = 0,
    relative_offset: u32 = 0,
    binding: u32,
};

const VertexBinding = struct { buffer: u32 = 0, offset: isize = 0, stride: i32 = 0 };
const Upload = struct { address: usize, size: usize, offset: usize };
const SharedBinding = struct { buffer: u32, offset: usize };

const PreparedDraw = struct {
    arrays: [slot_count]Array,
    shared: ?SharedBinding = null,
    uploads: [slot_count]Upload = undefined,
    upload_count: usize = 0,
    bytes: usize = 0,

    fn append(self: *PreparedDraw, address: usize, size: usize) !usize {
        _ = try std.math.add(usize, address, size);
        const offset = std.mem.alignForward(usize, self.bytes, upload_alignment);
        const end = try std.math.add(usize, offset, size);

        if (end > std.math.maxInt(isize)) return error.Overflow;

        self.uploads[self.upload_count] = .{ .address = address, .size = size, .offset = offset };
        self.upload_count += 1;
        self.bytes = end;

        return offset;
    }
};

const InterleavedSpan = struct { base: usize, address: usize, size: usize };

fn interleavedSpan(arrays: *const [slot_count]Array, first: usize, count: usize) !?InterleavedSpan {
    const position = arrays[@intFromEnum(Slot.position)].pointer;
    if (position.stride <= 0 or (position.buffer == 0 and position.address == 0)) return null;

    const stride: usize = @intCast(position.stride);
    var base = position.address;
    var end = base;

    for (arrays) |array| {
        if (!array.enabled or array.pointer.buffer != position.buffer) continue;

        const pointer = array.pointer;
        if (pointer.stride != position.stride or
            (pointer.buffer == 0 and pointer.address == 0)) return null;

        const size = (Pointer.componentSize(pointer.kind) orelse return error.InvalidVertexType) *
            @as(usize, @intCast(pointer.components));
        base = @min(base, pointer.address);
        end = @max(end, try std.math.add(usize, pointer.address, size));

        // GL 4.3 guarantees a relative attribute offset of at least 2047 bytes.
        if (end - base > @min(stride, 2048)) return null;
    }

    return .{
        .base = base,
        .address = try std.math.add(usize, base, try std.math.mul(usize, first, stride)),
        .size = try std.math.add(usize, try std.math.mul(usize, count - 1, stride), end - base),
    };
}

fn prepareDraw(arrays: *const [slot_count]Array, first: usize, count: usize) !PreparedDraw {
    const shared_buffer = arrays[@intFromEnum(Slot.position)].pointer.buffer;
    const shared = try interleavedSpan(arrays, first, count);
    var prepared: PreparedDraw = .{ .arrays = arrays.* };

    if (shared) |span| {
        prepared.shared = .{
            .buffer = shared_buffer,
            .offset = if (shared_buffer == 0)
                try prepared.append(span.address, span.size)
            else
                span.address,
        };
    }

    for (&prepared.arrays) |*array| {
        if (!array.enabled) continue;

        const pointer = &array.pointer;
        if (shared != null and pointer.buffer == shared_buffer) {
            pointer.address -= shared.?.base;
            continue;
        }

        if (pointer.buffer == 0 and pointer.address == 0) return error.MissingVertexData;

        const size = (Pointer.componentSize(pointer.kind) orelse return error.InvalidVertexType) *
            @as(usize, @intCast(pointer.components));
        const stride = if (pointer.stride == 0) size else @as(usize, @intCast(pointer.stride));
        pointer.stride = @intCast(stride);
        pointer.address = try std.math.add(usize, pointer.address, try std.math.mul(
            usize,
            first,
            stride,
        ));

        if (pointer.buffer == 0) {
            const bytes = try std.math.add(usize, try std.math.mul(usize, count - 1, stride), size);
            pointer.address = try prepared.append(pointer.address, bytes);
        }
    }

    return prepared;
}

const UploadSlice = struct { buffer: u32 = 0, offset: usize = 0, temporary: bool = false };

const PersistentMapping = struct {
    glBufferStorage: *const fn (u32, isize, ?*const anyopaque, u32) callconv(.c) void,
    glMapBufferRange: *const fn (u32, isize, isize, u32) callconv(.c) ?[*]u8,

    fn supported(resolve: api.Resolver) ?PersistentMapping {
        const mapping = api.load(PersistentMapping, resolve) orelse return null;
        const getInteger: *const fn (
            u32,
            *i32,
        ) callconv(.c) void = @ptrCast(resolve("glGetIntegerv") orelse return null);
        var major: i32 = 0;
        var minor: i32 = 0;

        getInteger(0x821B, &major); // GL_MAJOR_VERSION
        getInteger(0x821C, &minor); // GL_MINOR_VERSION
        if (major > 4 or (major == 4 and minor >= 4)) return mapping;

        const getString: *const fn (
            u32,
            u32,
        ) callconv(.c) ?[*:0]const u8 = @ptrCast(resolve("glGetStringi") orelse return null);
        var count: i32 = 0;
        getInteger(0x821D, &count); // GL_NUM_EXTENSIONS

        for (0..@intCast(@max(count, 0))) |index| {
            const name = getString(0x1F03, @intCast(index)) orelse continue; // GL_EXTENSIONS
            if (std.mem.eql(u8, std.mem.span(name), "GL_ARB_buffer_storage")) return mapping;
        }

        return null;
    }
};

const Backend = struct {
    glBindBuffer: *const fn (u32, u32) callconv(.c) void,
    glBindVertexArray: *const fn (u32) callconv(.c) void,
    glBindVertexBuffer: *const fn (u32, u32, isize, i32) callconv(.c) void,
    glBufferData: *const fn (u32, isize, ?*const anyopaque, u32) callconv(.c) void,
    glBufferSubData: *const fn (u32, isize, isize, *const anyopaque) callconv(.c) void,
    glCopyBufferSubData: *const fn (u32, u32, isize, isize, isize) callconv(.c) void,
    glDeleteBuffers: *const fn (i32, [*]const u32) callconv(.c) void,
    glDeleteVertexArrays: *const fn (i32, [*]const u32) callconv(.c) void,
    glDisableVertexAttribArray: *const fn (u32) callconv(.c) void,
    glDrawArrays: *const fn (u32, i32, i32) callconv(.c) void,
    glDrawElements: *const fn (u32, i32, u32, ?*const anyopaque) callconv(.c) void,
    glEnableVertexAttribArray: *const fn (u32) callconv(.c) void,
    glGenBuffers: *const fn (i32, [*]u32) callconv(.c) void,
    glGenVertexArrays: *const fn (i32, [*]u32) callconv(.c) void,
    glGetBufferParameteriv: *const fn (u32, u32, *i32) callconv(.c) void,
    glVertexAttrib4f: *const fn (u32, f32, f32, f32, f32) callconv(.c) void,
    glVertexAttribBinding: *const fn (u32, u32) callconv(.c) void,
    glVertexAttribFormat: *const fn (u32, i32, u32, u8, u32) callconv(.c) void,
};

pub const Draw = struct {
    arrays: *const [slot_count]Array,
    constants: *const [slot_count][4]f32,
    matrices: *matrix.State,
    fixed_state: *const fixed.State,
    mode: u32,
    first: i32,
    count: i32,
    array_binding: u32,
    program: u32,
    indices: []const u32 = &.{},
};

const ListBufferPage = struct {
    buffer: u32,
    used: usize = 0,
    references: usize = 0,
};

pub const StoredDraw = struct {
    arrays: [slot_count]Array,
    buffer: u32,
    mode: u32,
    count: i32,
    page: ?*ListBufferPage = null,
    batch_offset: ?usize = null,

    fn stride(self: *const StoredDraw) usize {
        return @intCast(self.arrays[@intFromEnum(Slot.position)].pointer.stride);
    }

    fn compatible(self: *const StoredDraw, other: *const StoredDraw) bool {
        if (self.page != other.page or self.mode != other.mode or
            self.stride() != other.stride()) return false;

        const base = self.batch_offset.?;
        const other_base = other.batch_offset.?;
        if (base % self.stride() != other_base % self.stride()) return false;
        for (self.arrays, other.arrays) |a, b| {
            if (a.enabled != b.enabled) return false;
            if (!a.enabled) continue;
            if (a.pointer.components != b.pointer.components or a.pointer.kind != b.pointer.kind or
                a.pointer.address - base != b.pointer.address - other_base) return false;
        }

        return true;
    }

    pub fn release(self: StoredDraw, renderer: ?*Renderer) void {
        if (self.page) |page| {
            page.references -= 1;
            if (page.references != 0) return;
            if (renderer) |gpu| {
                if (gpu.list_page == page) gpu.list_page = null;
                gpu.list_page_count -= 1;
            }

            std.heap.c_allocator.destroy(page);
        }

        if (renderer) |gpu| gpu.deleteBuffer(self.buffer);
    }
};

fn primitiveWidth(mode: u32) ?i32 {
    return switch (mode) {
        0x0000 => 1, // GL_POINTS
        0x0001 => 2, // GL_LINES
        triangles => 3,
        quads => 4,
        else => null,
    };
}

pub const ListBatch = struct {
    draws: [32]*const StoredDraw = undefined,
    len: usize = 0,
    vertices: usize = 0,

    pub fn append(self: *ListBatch, draw: *const StoredDraw) bool {
        const vertices: usize = @intCast(draw.count);
        if (self.len == self.draws.len or vertices >
            max_batch_vertices - self.vertices) return false;

        if (self.len != 0 and !self.draws[0].compatible(draw)) return false;

        self.draws[self.len] = draw;
        self.len += 1;
        self.vertices += vertices;

        return true;
    }
};

pub const Renderer = struct {
    gl: Backend,
    programs: shader.Cache,
    vao: u32,
    indices: u32,
    index_capacity: usize = 0,
    mapping: ?PersistentMapping,
    upload_buffer: u32 = 0,
    upload_cursor: usize = upload_capacity,
    mapped_upload: ?[*]u8 = null,
    list_page: ?*ListBufferPage = null,
    list_page_count: usize = 0,
    list_indices: std.ArrayListUnmanaged(u32) = .empty,
    layout: [slot_count]Attribute,
    bindings: [slot_count]VertexBinding = @splat(.{}),
    vao_bound: bool = false,
    last_constants: [slot_count]?[4]f32 = @splat(null),

    pub fn init(resolve: api.Resolver) !Renderer {
        const gl = api.load(Backend, resolve) orelse return error.MissingDrawFunction;
        const programs = try shader.Cache.init(resolve);
        var vao: [1]u32 = .{0};
        var indices: [1]u32 = .{0};
        var layout: [slot_count]Attribute = undefined;

        for (&layout, 0..) |*attr, i| attr.* = .{ .binding = @intCast(i) };

        gl.glGenVertexArrays(1, &vao);
        gl.glGenBuffers(1, &indices);

        if (vao[0] == 0 or indices[0] == 0) {
            gl.glDeleteBuffers(1, &indices);
            gl.glDeleteVertexArrays(1, &vao);
            return error.VertexResourceAllocation;
        }

        return .{
            .gl = gl,
            .programs = programs,
            .vao = vao[0],
            .indices = indices[0],
            .mapping = PersistentMapping.supported(resolve),
            .layout = layout,
        };
    }

    fn ensureIndices(self: *Renderer, count: usize) !void {
        if (count <= self.index_capacity) return;

        // Geometric growth avoids resubmitting a larger index buffer for each new chunk.
        const capacity = @max(count, @max(64, self.index_capacity * 2));
        const data = try std.heap.c_allocator.alloc(u32, capacity * 6);
        defer std.heap.c_allocator.free(data);

        for (0..capacity) |i| {
            const base: u32 = @intCast(i * 4);
            // Keep the fourth vertex as the flat color source for both triangles.
            data[i * 6 ..][0..6].* = quadIndices(base);
        }

        if (self.index_capacity == 0) self.gl.glBindBuffer(element_array_buffer, self.indices);

        self.gl.glBufferData(
            element_array_buffer,
            @intCast(data.len * @sizeOf(u32)),
            data.ptr,
            static_draw,
        );
        self.index_capacity = capacity;
    }

    fn quadIndices(base: u32) [6]u32 {
        return .{ base, base + 1, base + 3, base + 1, base + 2, base + 3 };
    }

    pub fn deinit(self: *Renderer) void {
        self.list_indices.deinit(std.heap.c_allocator);
    }

    fn bindArrayBuffer(self: *Renderer, binding: *u32, buffer: u32) void {
        if (binding.* != buffer) {
            self.gl.glBindBuffer(array_buffer, buffer);
            binding.* = buffer;
        }
    }

    fn newBuffer(self: *Renderer) !u32 {
        var buffer: [1]u32 = .{0};
        self.gl.glGenBuffers(1, &buffer);
        return if (buffer[0] != 0) buffer[0] else error.VertexResourceAllocation;
    }

    fn renewUploadStorage(self: *Renderer, binding: *u32) !void {
        if (self.upload_buffer == 0 or self.mapped_upload != null) {
            const next = try self.newBuffer();

            // A mapped slice is never overwritten. GL keeps retired storage alive for queued draws.
            if (self.upload_buffer != 0) self.deleteBuffer(self.upload_buffer);

            self.upload_buffer = next;
            self.mapped_upload = null;
        }

        self.bindArrayBuffer(binding, self.upload_buffer);

        if (self.mapping) |mapping| {
            mapping.glBufferStorage(array_buffer, upload_capacity, null, persistent_write);
            self.mapped_upload = mapping.glMapBufferRange(
                array_buffer,
                0,
                upload_capacity,
                persistent_write,
            );

            if (self.mapped_upload == null) {
                // Immutable storage cannot be redefined when the mapping fails.
                self.mapping = null;
                self.deleteBuffer(self.upload_buffer);
                self.upload_buffer = 0;
                binding.* = 0;
                self.upload_buffer = try self.newBuffer();

                self.bindArrayBuffer(binding, self.upload_buffer);
            }
        }

        if (self.mapped_upload == null) {
            self.gl.glBufferData(array_buffer, upload_capacity, null, stream_draw);
        }

        self.upload_cursor = 0;
    }

    fn upload(self: *Renderer, draw_data: *const PreparedDraw, binding: *u32) !UploadSlice {
        if (draw_data.bytes == 0) return .{};

        const uploads = draw_data.uploads[0..draw_data.upload_count];
        if (draw_data.bytes > upload_capacity) {
            const buffer = try self.newBuffer();
            self.bindArrayBuffer(binding, buffer);
            const data: ?*const anyopaque = if (uploads.len == 1)
                @ptrFromInt(uploads[0].address)
            else
                null;
            self.gl.glBufferData(array_buffer, @intCast(draw_data.bytes), data, stream_draw);

            if (data == null) {
                for (uploads) |region| {
                    self.gl.glBufferSubData(
                        array_buffer,
                        @intCast(region.offset),
                        @intCast(region.size),
                        @ptrFromInt(region.address),
                    );
                }
            }

            return .{ .buffer = buffer, .temporary = true };
        }

        // Reserve the entire draw before writing any attributes so a rollover cannot split it.
        if (draw_data.bytes >
            upload_capacity - self.upload_cursor) try self.renewUploadStorage(binding);

        const offset = self.upload_cursor;
        self.upload_cursor = std.mem.alignForward(usize, offset +
            draw_data.bytes, upload_alignment);

        if (self.mapped_upload) |mapped| {
            for (uploads) |region| {
                const source: [*]const u8 = @ptrFromInt(region.address);
                @memcpy(mapped[offset + region.offset ..][0..region.size], source[0..region.size]);
            }
        } else {
            self.bindArrayBuffer(binding, self.upload_buffer);

            for (uploads) |region| {
                self.gl.glBufferSubData(array_buffer, @intCast(offset +
                    region.offset), @intCast(region.size), @ptrFromInt(region.address));
            }
        }

        return .{ .buffer = self.upload_buffer, .offset = offset };
    }

    fn listPage(self: *Renderer, size: usize, binding: *u32) ?*ListBufferPage {
        // Large snapshots have their own store. Cap page memory even when
        // a long-lived list pins a page whose other slices have been freed.
        if (size > list_page_bytes / 4) return null;

        const reserved = std.mem.alignForward(usize, size, upload_alignment);
        if (self.list_page) |page| {
            if (reserved <= list_page_bytes - page.used) return page;
        }

        if (self.list_page_count == max_list_pages) return null;

        const page = std.heap.c_allocator.create(ListBufferPage) catch return null;
        const buffer = self.newBuffer() catch {
            std.heap.c_allocator.destroy(page);
            return null;
        };
        self.bindArrayBuffer(binding, buffer);
        self.gl.glBufferData(array_buffer, list_page_bytes, null, static_draw);
        var capacity: i32 = 0;
        self.gl.glGetBufferParameteriv(array_buffer, 0x8764, &capacity); // GL_BUFFER_SIZE

        if (capacity != list_page_bytes) {
            self.deleteBuffer(buffer);
            binding.* = 0;
            std.heap.c_allocator.destroy(page);
            return null;
        }

        page.* = .{ .buffer = buffer };
        self.list_page = page;
        self.list_page_count += 1;

        return page;
    }

    pub fn store(
        self: *Renderer,
        arrays: *const [slot_count]Array,
        mode: u32,
        first: i32,
        count: i32,
        array_binding: u32,
        copy_binding: u32,
    ) !StoredDraw {
        const Span = struct { buffer: u32, source: usize, size: usize, offset: usize };
        const gl = self.gl;
        var spans: [slot_count]Span = undefined;
        var span_count: usize = 0;
        var total: usize = 0;
        var result: StoredDraw = .{ .arrays = arrays.*, .buffer = 0, .mode = mode, .count = count };
        const shared_buffer = arrays[@intFromEnum(Slot.position)].pointer.buffer;
        const shared = try interleavedSpan(arrays, @intCast(first), @intCast(count));

        if (shared) |span| {
            if (span.size > std.math.maxInt(isize) - 3) return error.Overflow;

            spans[span_count] = .{
                .buffer = shared_buffer,
                .source = span.address,
                .size = span.size,
                .offset = 0,
            };
            span_count += 1;
            total = std.mem.alignForward(usize, span.size, 4);
        }

        for (&result.arrays) |*array| {
            if (!array.enabled) continue;

            const ptr = &array.pointer;
            if (shared != null and ptr.buffer == shared_buffer) {
                ptr.address -= shared.?.base;
                continue;
            }

            if (ptr.address == 0 and ptr.buffer == 0) return error.MissingVertexData;

            const size = (Pointer.componentSize(ptr.kind) orelse return error.InvalidVertexType) *
                @as(usize, @intCast(ptr.components));
            const stride = if (ptr.stride == 0) size else @as(usize, @intCast(ptr.stride));
            const source = try std.math.add(usize, ptr.address, try std.math.mul(
                usize,
                @intCast(first),
                stride,
            ));
            const bytes = try std.math.add(usize, size, try std.math.mul(
                usize,
                @intCast(count - 1),
                stride,
            ));
            spans[span_count] = .{
                .buffer = ptr.buffer,
                .source = source,
                .size = bytes,
                .offset = total,
            };
            span_count += 1;
            ptr.address = total;
            ptr.stride = @intCast(stride);
            const end = try std.math.add(usize, total, bytes);

            if (end > std.math.maxInt(isize) - 3) return error.Overflow;

            total = std.mem.alignForward(usize, end, 4);
        }

        for (spans[0..span_count]) |span| {
            const end = try std.math.add(usize, span.source, span.size);
            if (span.buffer != 0 and end > std.math.maxInt(isize)) return error.Overflow;
        }

        var binding = array_binding;
        defer self.bindArrayBuffer(&binding, array_binding);
        result.page = self.listPage(total, &binding);
        const base = if (result.page) |page| blk: {
            // Append only. A deleted list's slice can still be in a queued draw.
            const offset = page.used;
            page.used += std.mem.alignForward(usize, total, upload_alignment);
            page.references += 1;
            result.buffer = page.buffer;

            break :blk offset;
        } else blk: {
            result.buffer = try self.newBuffer();
            break :blk 0;
        };

        for (&result.arrays) |*array| {
            if (array.enabled) {
                array.pointer.buffer = result.buffer;
                array.pointer.address += base;
            }
        }

        if (result.page != null and span_count == 1 and
            result.stride() <= 2048 and count <= max_batch_vertices)
        {
            if (primitiveWidth(mode)) |width| {
                if (@rem(count, width) == 0) result.batch_offset = base;
            }
        }

        self.bindArrayBuffer(&binding, result.buffer);

        if (result.page == null) {
            if (span_count == 1 and spans[0].buffer == 0) {
                gl.glBufferData(
                    array_buffer,
                    @intCast(spans[0].size),
                    @ptrFromInt(spans[0].source),
                    static_draw,
                );
                return result;
            }

            gl.glBufferData(array_buffer, @intCast(total), null, static_draw);
        }

        var read_binding = copy_binding;
        defer if (read_binding != copy_binding) gl.glBindBuffer(copy_read_buffer, copy_binding);

        for (spans[0..span_count]) |span| {
            const destination: isize = @intCast(base + span.offset);
            if (span.buffer == 0) {
                gl.glBufferSubData(
                    array_buffer,
                    destination,
                    @intCast(span.size),
                    @ptrFromInt(span.source),
                );
            } else {
                if (read_binding != span.buffer) {
                    gl.glBindBuffer(copy_read_buffer, span.buffer);
                    read_binding = span.buffer;
                }

                gl.glCopyBufferSubData(
                    copy_read_buffer,
                    array_buffer,
                    @intCast(span.source),
                    destination,
                    @intCast(span.size),
                );
            }
        }

        return result;
    }

    pub fn deleteBuffer(self: *Renderer, buffer: u32) void {
        self.gl.glDeleteBuffers(1, &.{buffer});
        self.invalidateDeletedBuffers(&.{buffer});
    }

    pub fn invalidateDeletedBuffers(self: *Renderer, deleted: []const u32) void {
        for (&self.bindings) |*entry| {
            if (entry.buffer != 0 and std.mem.indexOfScalar(u32, deleted, entry.buffer) != null) {
                // Force one rebind if the backend later recycles this buffer name.
                entry.buffer = 0;
            }
        }
    }

    pub fn restoreVertexArray(self: *Renderer) void {
        if (self.vao_bound) {
            self.gl.glBindVertexArray(0);
            self.vao_bound = false;
        }
    }

    pub fn drawListBatch(self: *Renderer, batch: *const ListBatch, frame: Draw) !void {
        const draws = batch.draws[0..batch.len];
        const first = draws[0];
        const stride = first.stride();
        const start = first.batch_offset.?;
        var base = start;
        var next = start;
        var contiguous = true;

        for (draws) |entry| {
            const offset = entry.batch_offset.?;
            if (offset != next) contiguous = false;

            base = @min(base, offset);
            next = offset + @as(usize, @intCast(entry.count)) * stride;
        }

        var merged = frame;
        if (contiguous) {
            merged.count = @intCast(batch.vertices);
            return self.draw(merged);
        }

        // One vertex binding for the page. Index ranges follow list order even
        // when the snapshots were stored in a different order or have gaps.
        var arrays = first.arrays;
        for (&arrays) |*array| {
            if (array.enabled) array.pointer.address -= start - base;
        }

        merged.arrays = &arrays;
        const index_count = if (frame.mode == quads) batch.vertices / 4 * 6 else batch.vertices;
        try self.list_indices.resize(std.heap.c_allocator, index_count);
        var cursor: usize = 0;
        for (draws) |entry| {
            const vertex: u32 = @intCast((entry.batch_offset.? - base) / stride);
            const count: usize = @intCast(entry.count);

            if (frame.mode == quads) {
                for (0..count / 4) |i| {
                    self.list_indices.items[cursor..][0..6].* = quadIndices(vertex + @as(
                        u32,
                        @intCast(i * 4),
                    ));
                    cursor += 6;
                }
            } else {
                for (self.list_indices.items[cursor..][0..count], 0..) |*index, i| {
                    index.* = vertex + @as(u32, @intCast(i));
                }

                cursor += count;
            }
        }

        if (frame.mode == quads) merged.mode = triangles;

        merged.indices = self.list_indices.items;
        return self.draw(merged);
    }

    pub fn draw(self: *Renderer, frame: Draw) !void {
        const gl = self.gl;
        if (!self.vao_bound) {
            gl.glBindVertexArray(self.vao);
            self.vao_bound = true;
        }

        var array_binding = frame.array_binding;
        defer self.bindArrayBuffer(&array_binding, frame.array_binding);

        var prepared = try prepareDraw(frame.arrays, @intCast(frame.first), @intCast(frame.count));
        const index_offset = if (frame.indices.len == 0) 0 else try prepared.append(
            @intFromPtr(frame.indices.ptr),
            frame.indices.len * @sizeOf(u32),
        );
        const slice = try self.upload(&prepared, &array_binding);

        defer if (slice.temporary) self.deleteBuffer(slice.buffer);

        for (prepared.arrays, &self.layout, 0..) |next, *previous, i| {
            if (next.enabled) {
                const ptr = next.pointer;
                const shared = prepared.shared != null and ptr.buffer == prepared.shared.?.buffer;
                const slot = if (shared) @intFromEnum(Slot.position) else i;
                const relative: u32 = if (shared) @intCast(ptr.address) else 0;

                if (ptr.components != previous.components or
                    ptr.kind != previous.kind or relative != previous.relative_offset)
                {
                    const normalize = i == @intFromEnum(Slot.color) or
                        i == @intFromEnum(Slot.normal);
                    gl.glVertexAttribFormat(
                        @intCast(i),
                        ptr.components,
                        ptr.kind,
                        @intFromBool(normalize),
                        relative,
                    );
                    previous.components = ptr.components;
                    previous.kind = ptr.kind;
                    previous.relative_offset = relative;
                }

                if (previous.binding != slot) {
                    gl.glVertexAttribBinding(@intCast(i), @intCast(slot));
                    previous.binding = @intCast(slot);
                }

                if (i == slot) {
                    const buffer = if (ptr.buffer != 0) ptr.buffer else slice.buffer;
                    const base = if (shared) prepared.shared.?.offset else ptr.address;
                    const address = if (ptr.buffer != 0) base else slice.offset + base;
                    const offset = std.math.cast(isize, address) orelse return error.Overflow;
                    const binding = &self.bindings[slot];

                    if (binding.buffer != buffer or
                        binding.offset != offset or binding.stride != ptr.stride)
                    {
                        gl.glBindVertexBuffer(@intCast(slot), buffer, offset, ptr.stride);
                        binding.* = .{ .buffer = buffer, .offset = offset, .stride = ptr.stride };
                    }
                }
            }

            if (next.enabled != previous.enabled) {
                if (next.enabled) {
                    gl.glEnableVertexAttribArray(@intCast(i));
                } else {
                    gl.glDisableVertexAttribArray(@intCast(i));
                    self.last_constants[i] = null;
                }

                previous.enabled = next.enabled;
            }
        }

        for (frame.constants, frame.arrays, &self.last_constants, 0..) |value, array, *prev, i| {
            if (array.enabled or (prev.* != null and
                std.mem.eql(f32, &prev.*.?, &value))) continue;

            gl.glVertexAttrib4f(@intCast(i), value[0], value[1], value[2], value[3]);
            prev.* = value;
        }

        if (frame.program == 0) try self.programs.use(frame.matrices, frame.fixed_state);

        if (frame.indices.len != 0) {
            gl.glBindBuffer(element_array_buffer, slice.buffer);
            defer gl.glBindBuffer(element_array_buffer, self.indices);
            gl.glDrawElements(
                frame.mode,
                @intCast(frame.indices.len),
                unsigned_int,
                @ptrFromInt(slice.offset + index_offset),
            );
        } else if (frame.mode == quads) {
            const quad_count: usize = @intCast(@divTrunc(frame.count, 4));
            if (quad_count == 0) return;

            const index_count = std.math.cast(i32, quad_count * 6) orelse return error.Overflow;
            try self.ensureIndices(quad_count);
            gl.glDrawElements(triangles, index_count, unsigned_int, null);
        } else {
            gl.glDrawArrays(frame.mode, 0, frame.count);
        }
    }
};
