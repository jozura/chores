//! Chore data model, sorting, and JSON persistence.

const std = @import("std");
const Io = std.Io;
const Allocator = std.mem.Allocator;
const date = @import("date.zig");
const Repeat = date.Repeat;

pub const max_priority = 99;
pub const min_priority = 1;
pub const default_priority = 50;

pub const Chore = struct {
    id: u64,
    name: []const u8,
    description: []const u8 = "",
    due: ?i32 = null,
    priority: u8 = default_priority,
    repeat: ?Repeat = null,
};

pub const Done = struct {
    /// Snapshot of the chore at the time it was completed (with its old due date).
    chore: Chore,
    /// Local time, `YYYY-MM-DD HH:MM`.
    completed_at: []const u8,
};

pub const Field = enum { name, description, due, priority, repeat, completed };

pub const Sort = struct {
    field: Field,
    desc: bool,
};

pub const Store = struct {
    /// Owns every string referenced by chores. Never freed individually; the app is small.
    arena: Allocator,
    next_id: u64 = 1,
    chores: std.ArrayList(Chore) = .empty,
    done: std.ArrayList(Done) = .empty,

    pub fn add(s: *Store, c: Chore) !u64 {
        var chore = c;
        chore.id = s.next_id;
        s.next_id += 1;
        try s.chores.append(s.arena, chore);
        return chore.id;
    }

    /// Completes the chore at `index`. Repeating chores stay active with a new
    /// due date counted from `today` (the day it was actually completed).
    pub fn complete(s: *Store, index: usize, today: i32, stamp: []const u8) !void {
        const c = s.chores.items[index];
        try s.done.append(s.arena, .{ .chore = c, .completed_at = try s.arena.dupe(u8, stamp) });
        if (c.repeat) |r| {
            s.chores.items[index].due = r.apply(today);
        } else {
            _ = s.chores.orderedRemove(index);
        }
    }

    /// Reverts the completion record at `index`. If the chore is still active
    /// (it repeats), its due date is restored; otherwise it is re-added.
    /// Returns the id of the restored chore.
    pub fn uncomplete(s: *Store, index: usize) !u64 {
        const d = s.done.orderedRemove(index);
        for (s.chores.items) |*c| {
            if (c.id == d.chore.id) {
                c.due = d.chore.due;
                return c.id;
            }
        }
        try s.chores.append(s.arena, d.chore);
        return d.chore.id;
    }

    pub fn indexOfChore(s: *const Store, id: u64) ?usize {
        for (s.chores.items, 0..) |c, i| if (c.id == id) return i;
        return null;
    }

    pub fn sortChores(s: *Store, sort: Sort) void {
        std.mem.sort(Chore, s.chores.items, sort, choreLess);
    }

    pub fn sortDone(s: *Store, sort: Sort) void {
        std.mem.sort(Done, s.done.items, sort, doneLess);
    }
};

// ---------------------------------------------------------------- sorting

/// Optional values: missing always sorts last, regardless of direction.
fn cmpOpt(comptime T: type, a: ?T, b: ?T, desc: bool) std.math.Order {
    if (a == null and b == null) return .eq;
    if (a == null) return .gt;
    if (b == null) return .lt;
    const o = std.math.order(a.?, b.?);
    return if (desc) o.invert() else o;
}

fn dirOrd(o: std.math.Order, desc: bool) std.math.Order {
    return if (desc) o.invert() else o;
}

fn repeatDays(r: ?Repeat) ?u32 {
    return if (r) |x| x.approxDays() else null;
}

fn cmpChoreField(a: Chore, b: Chore, field: Field, desc: bool) std.math.Order {
    return switch (field) {
        .name => dirOrd(std.ascii.orderIgnoreCase(a.name, b.name), desc),
        .description => blk: {
            // Empty descriptions last.
            const ae = a.description.len == 0;
            const be = b.description.len == 0;
            if (ae != be) break :blk if (ae) .gt else .lt;
            break :blk dirOrd(std.ascii.orderIgnoreCase(a.description, b.description), desc);
        },
        .due => cmpOpt(i32, a.due, b.due, desc),
        .priority => dirOrd(std.math.order(a.priority, b.priority), desc),
        .repeat => cmpOpt(u32, repeatDays(a.repeat), repeatDays(b.repeat), desc),
        .completed => .eq,
    };
}

/// Primary key from `sort`, then: due (soonest first), priority (highest first), name, id.
fn cmpChore(a: Chore, b: Chore, sort: Sort) std.math.Order {
    const keys = [_]Sort{
        sort,
        .{ .field = .due, .desc = false },
        .{ .field = .priority, .desc = true },
        .{ .field = .name, .desc = false },
    };
    for (keys) |k| {
        const o = cmpChoreField(a, b, k.field, k.desc);
        if (o != .eq) return o;
    }
    return std.math.order(a.id, b.id);
}

fn choreLess(sort: Sort, a: Chore, b: Chore) bool {
    return cmpChore(a, b, sort) == .lt;
}

fn doneLess(sort: Sort, a: Done, b: Done) bool {
    const o = if (sort.field == .completed)
        dirOrd(std.mem.order(u8, a.completed_at, b.completed_at), sort.desc)
    else
        cmpChoreField(a.chore, b.chore, sort.field, sort.desc);
    if (o != .eq) return o == .lt;
    // Tiebreak: most recently completed first.
    return std.mem.order(u8, a.completed_at, b.completed_at) == .gt;
}

// ---------------------------------------------------------------- persistence

const FileChore = struct {
    id: u64,
    name: []const u8,
    description: []const u8 = "",
    due: ?[]const u8 = null,
    priority: u8 = default_priority,
    repeat: ?[]const u8 = null,
};

const FileDone = struct {
    chore: FileChore,
    completed_at: []const u8,
};

const FileDb = struct {
    version: u32 = 1,
    next_id: u64 = 1,
    chores: []const FileChore = &.{},
    completed: []const FileDone = &.{},
};

fn toFile(a: Allocator, c: Chore) !FileChore {
    var fc: FileChore = .{
        .id = c.id,
        .name = c.name,
        .description = c.description,
        .priority = c.priority,
    };
    if (c.due) |d| {
        var buf: [10]u8 = undefined;
        fc.due = try a.dupe(u8, date.format(d, &buf));
    }
    if (c.repeat) |r| {
        var buf: [8]u8 = undefined;
        fc.repeat = try a.dupe(u8, r.format(&buf));
    }
    return fc;
}

fn fromFile(fc: FileChore) !Chore {
    if (fc.priority < min_priority or fc.priority > max_priority) return error.CorruptFile;
    return .{
        .id = fc.id,
        .name = fc.name,
        .description = fc.description,
        .priority = fc.priority,
        .due = if (fc.due) |d| date.parse(d) catch return error.CorruptFile else null,
        .repeat = if (fc.repeat) |r| Repeat.parse(r) catch return error.CorruptFile else null,
    };
}

/// Loads the store from `path`. A missing file yields an empty store.
pub fn load(io: Io, arena: Allocator, path: []const u8) !Store {
    var s: Store = .{ .arena = arena };
    const data = Io.Dir.cwd().readFileAlloc(io, path, arena, .limited(64 * 1024 * 1024)) catch |err| switch (err) {
        error.FileNotFound => return s,
        else => return err,
    };
    const db = std.json.parseFromSliceLeaky(FileDb, arena, data, .{
        .ignore_unknown_fields = true,
        .allocate = .alloc_always,
    }) catch return error.CorruptFile;
    var max_id: u64 = 0;
    for (db.chores) |fc| {
        try s.chores.append(arena, try fromFile(fc));
        max_id = @max(max_id, fc.id);
    }
    for (db.completed) |fd| {
        try s.done.append(arena, .{ .chore = try fromFile(fd.chore), .completed_at = fd.completed_at });
        max_id = @max(max_id, fd.chore.id);
    }
    s.next_id = @max(db.next_id, max_id + 1);
    return s;
}

/// Atomically writes the store to `path` (write to `path.tmp`, then rename).
pub fn save(io: Io, gpa: Allocator, s: *const Store, path: []const u8) !void {
    var tmp_arena = std.heap.ArenaAllocator.init(gpa);
    defer tmp_arena.deinit();
    const a = tmp_arena.allocator();

    const chores = try a.alloc(FileChore, s.chores.items.len);
    for (s.chores.items, chores) |c, *out| out.* = try toFile(a, c);
    const done = try a.alloc(FileDone, s.done.items.len);
    for (s.done.items, done) |d, *out| out.* = .{ .chore = try toFile(a, d.chore), .completed_at = d.completed_at };

    const db: FileDb = .{ .next_id = s.next_id, .chores = chores, .completed = done };
    const json = try std.json.Stringify.valueAlloc(a, db, .{ .whitespace = .indent_2 });

    const cwd = Io.Dir.cwd();
    if (std.fs.path.dirname(path)) |dir| try cwd.createDirPath(io, dir);
    const tmp = try std.fmt.allocPrint(a, "{s}.tmp", .{path});
    try cwd.writeFile(io, .{ .sub_path = tmp, .data = json });
    try Io.Dir.rename(cwd, tmp, cwd, path, io);
}

// ---------------------------------------------------------------- tests

const t = std.testing;

test "complete repeating and non-repeating, then uncomplete" {
    var arena_state = std.heap.ArenaAllocator.init(t.allocator);
    defer arena_state.deinit();
    var s: Store = .{ .arena = arena_state.allocator() };

    const today = try date.parse("2026-12-14");
    const once = try s.add(.{ .id = 0, .name = "Clean oven", .due = try date.parse("2026-12-01") });
    const weekly = try s.add(.{ .id = 0, .name = "Vacuum", .due = try date.parse("2026-12-01"), .repeat = try Repeat.parse("1w") });

    // Repeating: new due counts from completion day, not the old due date.
    try s.complete(s.indexOfChore(weekly).?, today, "2026-12-14 10:00");
    try t.expectEqual(@as(usize, 2), s.chores.items.len);
    try t.expectEqual(try date.parse("2026-12-21"), s.chores.items[s.indexOfChore(weekly).?].due.?);

    // Non-repeating: removed from the active list.
    try s.complete(s.indexOfChore(once).?, today, "2026-12-14 10:05");
    try t.expectEqual(@as(usize, 1), s.chores.items.len);
    try t.expectEqual(@as(usize, 2), s.done.items.len);

    // Uncomplete both: due dates restored.
    _ = try s.uncomplete(1);
    try t.expectEqual(try date.parse("2026-12-01"), s.chores.items[s.indexOfChore(once).?].due.?);
    _ = try s.uncomplete(0);
    try t.expectEqual(@as(usize, 2), s.chores.items.len);
    try t.expectEqual(try date.parse("2026-12-01"), s.chores.items[s.indexOfChore(weekly).?].due.?);
    try t.expectEqual(@as(usize, 0), s.done.items.len);
}

test "sorting puts missing due dates last in both directions" {
    var arena_state = std.heap.ArenaAllocator.init(t.allocator);
    defer arena_state.deinit();
    var s: Store = .{ .arena = arena_state.allocator() };
    _ = try s.add(.{ .id = 0, .name = "b" });
    _ = try s.add(.{ .id = 0, .name = "a", .due = 5 });
    _ = try s.add(.{ .id = 0, .name = "c", .due = 9 });
    s.sortChores(.{ .field = .due, .desc = false });
    try t.expectEqualStrings("a", s.chores.items[0].name);
    try t.expectEqualStrings("b", s.chores.items[2].name);
    s.sortChores(.{ .field = .due, .desc = true });
    try t.expectEqualStrings("c", s.chores.items[0].name);
    try t.expectEqualStrings("b", s.chores.items[2].name);
}

test "save and load round trip" {
    const io = t.io;
    var arena_state = std.heap.ArenaAllocator.init(t.allocator);
    defer arena_state.deinit();
    const arena = arena_state.allocator();

    var tmp = t.tmpDir(.{});
    defer tmp.cleanup();
    const dir_path = try tmp.dir.realPathFileAlloc(io, ".", arena);
    const path = try std.fs.path.join(arena, &.{ dir_path, "chores.json" });

    var s: Store = .{ .arena = arena };
    _ = try s.add(.{ .id = 0, .name = "Dishes", .description = "All of them \"now\"", .due = 20000, .priority = 99, .repeat = try Repeat.parse("1d") });
    try s.complete(0, 20000, "2024-10-04 12:00");
    try save(io, t.allocator, &s, path);

    const l = try load(io, arena, path);
    try t.expectEqual(@as(usize, 1), l.chores.items.len);
    try t.expectEqualStrings("All of them \"now\"", l.chores.items[0].description);
    try t.expectEqual(@as(?i32, 20001), l.chores.items[0].due);
    try t.expectEqual(@as(u8, 99), l.chores.items[0].priority);
    try t.expectEqual(@as(usize, 1), l.done.items.len);
    try t.expectEqual(@as(u64, 2), l.next_id);
}
