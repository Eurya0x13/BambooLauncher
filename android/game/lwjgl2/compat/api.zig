pub const Proc = *const fn () callconv(.c) void;
pub const Resolver = *const fn ([*:0]const u8) callconv(.c) ?Proc;

pub fn load(comptime Table: type, resolve: Resolver) ?Table {
    var table: Table = undefined;
    inline for (@typeInfo(Table).@"struct".fields) |field| {
        @field(table, field.name) = @ptrCast(resolve(field.name) orelse return null);
    }

    return table;
}
