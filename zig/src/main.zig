//! chores — a small terminal app for household chores.

const std = @import("std");
const Io = std.Io;
const Allocator = std.mem.Allocator;
const posix = std.posix;
const linux = std.os.linux;

const date = @import("date.zig");
const store_mod = @import("store.zig");
const Store = store_mod.Store;
const Chore = store_mod.Chore;
const Done = store_mod.Done;
const Field = store_mod.Field;
const Sort = store_mod.Sort;
const Repeat = date.Repeat;

test {
    _ = date;
    _ = store_mod;
}

// ---------------------------------------------------------------- local time (libc)

const Tm = extern struct {
    sec: c_int,
    min: c_int,
    hour: c_int,
    mday: c_int,
    mon: c_int,
    year: c_int,
    wday: c_int,
    yday: c_int,
    isdst: c_int,
    gmtoff: c_long,
    zone: ?[*:0]const u8,
};
extern "c" fn time(t: ?*i64) i64;
extern "c" fn localtime_r(t: *const i64, result: *Tm) ?*Tm;

const Now = struct {
    today: i32,
    stamp_buf: [16]u8,

    fn get() Now {
        const ts: i64 = time(null);
        var tm: Tm = undefined;
        _ = localtime_r(&ts, &tm);
        var n: Now = .{
            .today = date.daysFromCivil(tm.year + 1900, @intCast(tm.mon + 1), @intCast(tm.mday)),
            .stamp_buf = undefined,
        };
        var db: [10]u8 = undefined;
        _ = std.fmt.bufPrint(&n.stamp_buf, "{s} {d:0>2}:{d:0>2}", .{
            date.format(n.today, &db),
            @as(u32, @intCast(tm.hour)),
            @as(u32, @intCast(tm.min)),
        }) catch unreachable;
        return n;
    }

    fn stamp(n: *const Now) []const u8 {
        return &n.stamp_buf;
    }
};

// ---------------------------------------------------------------- terminal

const Term = struct {
    orig: posix.termios,

    fn enable() !Term {
        const orig = try posix.tcgetattr(posix.STDIN_FILENO);
        var raw = orig;
        raw.iflag.ICRNL = false;
        raw.iflag.IXON = false;
        raw.iflag.BRKINT = false;
        raw.iflag.INPCK = false;
        raw.iflag.ISTRIP = false;
        raw.lflag.ECHO = false;
        raw.lflag.ICANON = false;
        raw.lflag.ISIG = false;
        raw.lflag.IEXTEN = false;
        // Non-blocking-ish reads: return after 100ms so resizes get redrawn.
        raw.cc[@intFromEnum(posix.V.MIN)] = 0;
        raw.cc[@intFromEnum(posix.V.TIME)] = 1;
        try posix.tcsetattr(posix.STDIN_FILENO, .FLUSH, raw);
        return .{ .orig = orig };
    }

    fn restore(t: Term) void {
        posix.tcsetattr(posix.STDIN_FILENO, .FLUSH, t.orig) catch {};
    }
};

const Size = struct { w: usize, h: usize };

fn termSize() Size {
    var ws: posix.winsize = undefined;
    const rc = linux.ioctl(posix.STDOUT_FILENO, linux.T.IOCGWINSZ, @intFromPtr(&ws));
    if (linux.errno(rc) != .SUCCESS or ws.col == 0 or ws.row == 0) return .{ .w = 80, .h = 24 };
    return .{ .w = ws.col, .h = ws.row };
}

// ---------------------------------------------------------------- keys

const Key = union(enum) {
    text: []const u8,
    up,
    down,
    left,
    right,
    home,
    end,
    del,
    enter,
    esc,
    backspace,
    tab,
    backtab,
    ctrl_c,
    ctrl_u,
    ignore,
};

const KeyParser = struct {
    buf: []const u8,
    i: usize = 0,

    fn next(p: *KeyParser) ?Key {
        const b = p.buf;
        if (p.i >= b.len) return null;
        const c = b[p.i];
        switch (c) {
            27 => {
                if (p.i + 1 < b.len and (b[p.i + 1] == '[' or b[p.i + 1] == 'O')) {
                    var j = p.i + 2;
                    while (j < b.len and !(b[j] >= 0x40 and b[j] <= 0x7e)) j += 1;
                    if (j >= b.len) {
                        p.i = b.len;
                        return .ignore;
                    }
                    const params = b[p.i + 2 .. j];
                    const final = b[j];
                    p.i = j + 1;
                    const eql = std.mem.eql;
                    return switch (final) {
                        'A' => .up,
                        'B' => .down,
                        'C' => .right,
                        'D' => .left,
                        'H' => .home,
                        'F' => .end,
                        'Z' => .backtab,
                        '~' => if (eql(u8, params, "3"))
                            .del
                        else if (eql(u8, params, "1") or eql(u8, params, "7"))
                            .home
                        else if (eql(u8, params, "4") or eql(u8, params, "8"))
                            .end
                        else
                            .ignore,
                        else => .ignore,
                    };
                }
                p.i += 1;
                return .esc;
            },
            '\r', '\n' => {
                p.i += 1;
                return .enter;
            },
            127, 8 => {
                p.i += 1;
                return .backspace;
            },
            9 => {
                p.i += 1;
                return .tab;
            },
            3 => {
                p.i += 1;
                return .ctrl_c;
            },
            21 => {
                p.i += 1;
                return .ctrl_u;
            },
            else => {
                if (c < 32) {
                    p.i += 1;
                    return .ignore;
                }
                const len = std.unicode.utf8ByteSequenceLength(c) catch 1;
                const end = @min(p.i + len, b.len);
                const s = b[p.i..end];
                p.i = end;
                if (!std.unicode.utf8ValidateSlice(s)) return .ignore;
                return .{ .text = s };
            },
        }
    }
};

fn isText(k: Key, s: []const u8) bool {
    return k == .text and std.mem.eql(u8, k.text, s);
}

// ---------------------------------------------------------------- line editor

const LineEdit = struct {
    buf: [1024]u8 = undefined,
    len: usize = 0,
    cur: usize = 0,

    fn text(e: *const LineEdit) []const u8 {
        return e.buf[0..e.len];
    }

    fn set(e: *LineEdit, s: []const u8) void {
        var n = @min(s.len, e.buf.len);
        while (n > 0 and n < s.len and s[n] & 0xC0 == 0x80) n -= 1;
        @memcpy(e.buf[0..n], s[0..n]);
        e.len = n;
        e.cur = n;
    }

    fn insert(e: *LineEdit, s: []const u8) void {
        if (e.len + s.len > e.buf.len) return;
        std.mem.copyBackwards(u8, e.buf[e.cur + s.len .. e.len + s.len], e.buf[e.cur..e.len]);
        @memcpy(e.buf[e.cur..][0..s.len], s);
        e.len += s.len;
        e.cur += s.len;
    }

    fn prev(e: *const LineEdit, i: usize) usize {
        var j = i;
        while (j > 0) {
            j -= 1;
            if (e.buf[j] & 0xC0 != 0x80) break;
        }
        return j;
    }

    fn next(e: *const LineEdit, i: usize) usize {
        var j = i + 1;
        while (j < e.len and e.buf[j] & 0xC0 == 0x80) j += 1;
        return @min(j, e.len);
    }

    fn remove(e: *LineEdit, a: usize, b: usize) void {
        std.mem.copyForwards(u8, e.buf[a..], e.buf[b..e.len]);
        e.len -= b - a;
        e.cur = a;
    }

    fn handle(e: *LineEdit, k: Key) void {
        switch (k) {
            .text => |s| e.insert(s),
            .backspace => if (e.cur > 0) e.remove(e.prev(e.cur), e.cur),
            .del => if (e.cur < e.len) e.remove(e.cur, e.next(e.cur)),
            .left => if (e.cur > 0) {
                e.cur = e.prev(e.cur);
            },
            .right => if (e.cur < e.len) {
                e.cur = e.next(e.cur);
            },
            .home => e.cur = 0,
            .end => e.cur = e.len,
            .ctrl_u => {
                e.len = 0;
                e.cur = 0;
            },
            else => {},
        }
    }
};

// ---------------------------------------------------------------- text helpers

fn cpCount(s: []const u8) usize {
    var n: usize = 0;
    var i: usize = 0;
    while (i < s.len) : (n += 1) i += std.unicode.utf8ByteSequenceLength(s[i]) catch 1;
    return n;
}

/// Writes `s` into exactly `width` columns: truncated with "…" or padded with spaces.
fn writeCell(w: *Io.Writer, s: []const u8, width: usize) !void {
    if (width == 0) return;
    const total = cpCount(s);
    const shown = if (total <= width) total else width - 1;
    var i: usize = 0;
    var n: usize = 0;
    while (n < shown and i < s.len) : (n += 1) {
        const len = @min(std.unicode.utf8ByteSequenceLength(s[i]) catch 1, s.len - i);
        const ch = s[i .. i + len];
        if (len == 1 and (ch[0] < 32 or ch[0] == 127)) try w.writeByte(' ') else try w.writeAll(ch);
        i += len;
    }
    if (total > width) try w.writeAll("…") else try w.splatByteAll(' ', width - total);
}

// ---------------------------------------------------------------- app

const View = enum { active, done };

const active_cols = [_]Field{ .name, .due, .priority, .repeat, .description };
/// Order in which `a` prompts for fields.
const add_fields = [_]Field{ .name, .description, .due, .priority, .repeat };
const done_cols = [_]Field{ .name, .completed, .due, .priority, .repeat };
const ncols = 5;

fn columns(v: View) []const Field {
    return switch (v) {
        .active => &active_cols,
        .done => &done_cols,
    };
}

fn title(f: Field) []const u8 {
    return switch (f) {
        .name => "Name",
        .description => "Description",
        .due => "Due",
        .priority => "Pri",
        .repeat => "Repeat",
        .completed => "Completed",
    };
}

fn widths(v: View, total: usize) [ncols]usize {
    // One leading column for the row marker plus one space between columns.
    switch (v) {
        .active => {
            const avail = total -| (10 + 5 + 8 + 5);
            const name = @min(30, @max(@min(avail, 8), avail * 2 / 5));
            return .{ name, 10, 5, 8, avail - name };
        },
        .done => return .{ total -| (16 + 10 + 5 + 8 + 5), 16, 10, 5, 8 },
    }
}

const Mode = enum { normal, help, confirm_delete, input };

const InputError = error{ EmptyName, InvalidDate, InvalidPriority, InvalidRepeat, OutOfMemory };

const App = struct {
    io: Io,
    gpa: Allocator,
    path: []const u8,
    store: Store,
    out: *Io.Writer,

    view: View = .active,
    row: [2]usize = .{ 0, 0 },
    col: [2]usize = .{ 0, 0 },
    scroll: [2]usize = .{ 0, 0 },
    sort: [2]Sort = .{
        .{ .field = .due, .desc = false },
        .{ .field = .completed, .desc = true },
    },

    mode: Mode = .normal,
    // Input state.
    input_field: Field = .name,
    adding: bool = false,
    edit_id: u64 = 0,
    draft: Chore = .{ .id = 0, .name = "" },
    line: LineEdit = .{},

    msg_buf: [256]u8 = undefined,
    msg_len: usize = 0,
    msg_err: bool = false,
    quit: bool = false,

    fn vi(a: *const App) usize {
        return @intFromEnum(a.view);
    }

    fn rowCount(a: *const App) usize {
        return switch (a.view) {
            .active => a.store.chores.items.len,
            .done => a.store.done.items.len,
        };
    }

    fn setMsg(a: *App, err: bool, comptime fmt: []const u8, args: anytype) void {
        const s = std.fmt.bufPrint(&a.msg_buf, fmt, args) catch blk: {
            break :blk a.msg_buf[0..a.msg_buf.len];
        };
        a.msg_len = s.len;
        a.msg_err = err;
    }

    fn clampRow(a: *App) void {
        const n = a.rowCount();
        const i = a.vi();
        if (n == 0) a.row[i] = 0 else if (a.row[i] >= n) a.row[i] = n - 1;
    }

    fn persist(a: *App) void {
        store_mod.save(a.io, a.gpa, &a.store, a.path) catch |e| {
            a.setMsg(true, "Could not save {s}: {s}", .{ a.path, @errorName(e) });
        };
    }

    /// Re-sorts both lists, keeping the cursor on the chore with `focus_id` (active view) if given.
    fn resort(a: *App, focus_id: ?u64) void {
        // Keep the done-view cursor on the same record.
        const done_sel: ?[*]const u8 = if (a.store.done.items.len > 0 and a.row[1] < a.store.done.items.len)
            a.store.done.items[a.row[1]].completed_at.ptr
        else
            null;
        const active_id: ?u64 = focus_id orelse if (a.row[0] < a.store.chores.items.len)
            a.store.chores.items[a.row[0]].id
        else
            null;

        a.store.sortChores(a.sort[0]);
        a.store.sortDone(a.sort[1]);

        if (active_id) |id| if (a.store.indexOfChore(id)) |i| {
            a.row[0] = i;
        };
        if (done_sel) |p| for (a.store.done.items, 0..) |d, i| {
            if (d.completed_at.ptr == p) a.row[1] = i;
        };
        const v = a.view;
        a.view = .active;
        a.clampRow();
        a.view = .done;
        a.clampRow();
        a.view = v;
    }

    // ------------------------------------------------------------ input

    fn label(f: Field) []const u8 {
        return switch (f) {
            .name => "Name: ",
            .description => "Description (optional): ",
            .due => "Due date YYYY-MM-DD (empty = none): ",
            .priority => "Priority 1-99 (99 = highest): ",
            .repeat => "Repeat, e.g. 3d 2w 1m 1y (empty = none): ",
            .completed => "",
        };
    }

    fn fieldValue(c: Chore, f: Field, buf: *[16]u8) []const u8 {
        return switch (f) {
            .name => c.name,
            .description => c.description,
            .due => if (c.due) |d| date.format(d, buf[0..10]) else "",
            .priority => std.fmt.bufPrint(buf, "{d}", .{c.priority}) catch unreachable,
            .repeat => if (c.repeat) |r| r.format(buf[0..8]) else "",
            .completed => "",
        };
    }

    fn beginInput(a: *App, f: Field, initial: []const u8) void {
        a.mode = .input;
        a.input_field = f;
        a.line.set(initial);
    }

    fn startAdd(a: *App) void {
        a.adding = true;
        a.draft = .{ .id = 0, .name = "", .due = Now.get().today };
        var buf: [16]u8 = undefined;
        a.beginInput(.name, fieldValue(a.draft, .name, &buf));
    }

    fn startEdit(a: *App) void {
        if (a.store.chores.items.len == 0) return;
        const c = a.store.chores.items[a.row[0]];
        const f = active_cols[a.col[0]];
        a.adding = false;
        a.edit_id = c.id;
        var buf: [16]u8 = undefined;
        a.beginInput(f, fieldValue(c, f, &buf));
    }

    fn applyField(a: *App, c: *Chore, f: Field, raw: []const u8) InputError!void {
        const s = std.mem.trim(u8, raw, " \t");
        switch (f) {
            .name => {
                if (s.len == 0) return error.EmptyName;
                c.name = try a.store.arena.dupe(u8, s);
            },
            .description => c.description = try a.store.arena.dupe(u8, s),
            .due => c.due = if (s.len == 0) null else try date.parse(s),
            .priority => {
                const p = std.fmt.parseInt(u8, s, 10) catch return error.InvalidPriority;
                if (p < store_mod.min_priority or p > store_mod.max_priority) return error.InvalidPriority;
                c.priority = p;
            },
            .repeat => c.repeat = if (s.len == 0) null else try Repeat.parse(s),
            .completed => {},
        }
    }

    fn commitInput(a: *App) !void {
        const f = a.input_field;
        if (a.adding) {
            a.applyField(&a.draft, f, a.line.text()) catch |e| return a.inputError(e);
            const idx = std.mem.indexOfScalar(Field, &add_fields, f).?;
            if (idx + 1 < add_fields.len) {
                const nf = add_fields[idx + 1];
                var buf: [16]u8 = undefined;
                a.beginInput(nf, fieldValue(a.draft, nf, &buf));
                a.msg_len = 0;
                return;
            }
            const id = try a.store.add(a.draft);
            a.mode = .normal;
            a.view = .active;
            a.resort(id);
            a.setMsg(false, "Added \"{s}\"", .{a.draft.name});
            a.persist();
        } else {
            const i = a.store.indexOfChore(a.edit_id) orelse {
                a.mode = .normal;
                return;
            };
            var c = a.store.chores.items[i];
            a.applyField(&c, f, a.line.text()) catch |e| return a.inputError(e);
            a.store.chores.items[i] = c;
            a.mode = .normal;
            a.resort(c.id);
            a.setMsg(false, "Updated {s} of \"{s}\"", .{ title(f), c.name });
            a.persist();
        }
    }

    fn inputError(a: *App, e: InputError) !void {
        switch (e) {
            error.EmptyName => a.setMsg(true, "Name cannot be empty", .{}),
            error.InvalidDate => a.setMsg(true, "Invalid date: use YYYY-MM-DD, e.g. 2026-12-31", .{}),
            error.InvalidPriority => a.setMsg(true, "Priority must be a whole number from 1 to 99", .{}),
            error.InvalidRepeat => a.setMsg(true, "Invalid repeat: use a number and d/w/m/y, e.g. 2w", .{}),
            error.OutOfMemory => return error.OutOfMemory,
        }
    }

    // ------------------------------------------------------------ actions

    fn complete(a: *App) !void {
        if (a.store.chores.items.len == 0) return;
        const i = a.row[0];
        const c = a.store.chores.items[i];
        const now = Now.get();
        try a.store.complete(i, now.today, now.stamp());
        if (c.repeat) |r| {
            var buf: [10]u8 = undefined;
            a.setMsg(false, "Completed \"{s}\", next due {s}", .{ c.name, date.format(r.apply(now.today), &buf) });
        } else {
            a.setMsg(false, "Completed \"{s}\"", .{c.name});
        }
        // Keep the cursor at the same row position rather than following a repeating chore.
        const next_id: ?u64 = if (i < a.store.chores.items.len) a.store.chores.items[i].id else null;
        a.resort(next_id);
        if (next_id == null) a.clampRow();
        a.persist();
    }

    fn uncomplete(a: *App) !void {
        if (a.store.done.items.len == 0) return;
        const name = a.store.done.items[a.row[1]].chore.name;
        const id = try a.store.uncomplete(a.row[1]);
        a.clampRow();
        a.resort(id);
        a.setMsg(false, "Restored \"{s}\" to active chores", .{name});
        a.persist();
    }

    fn delete(a: *App) void {
        switch (a.view) {
            .active => {
                const c = a.store.chores.orderedRemove(a.row[0]);
                a.setMsg(false, "Deleted \"{s}\"", .{c.name});
            },
            .done => {
                const d = a.store.done.orderedRemove(a.row[1]);
                a.setMsg(false, "Deleted completion record of \"{s}\"", .{d.chore.name});
            },
        }
        a.clampRow();
        a.persist();
    }

    fn sortByColumn(a: *App) void {
        const i = a.vi();
        const f = columns(a.view)[a.col[i]];
        if (a.sort[i].field == f) {
            a.sort[i].desc = !a.sort[i].desc;
        } else {
            // Sensible first direction: highest priority / newest first.
            a.sort[i] = .{ .field = f, .desc = (f == .priority or f == .completed) };
        }
        a.resort(null);
        a.setMsg(false, "Sorted by {s} {s}", .{ title(f), if (a.sort[i].desc) "descending" else "ascending" });
    }

    // ------------------------------------------------------------ key handling

    fn handle(a: *App, k: Key) !void {
        switch (a.mode) {
            .help => a.mode = .normal,
            .confirm_delete => {
                a.mode = .normal;
                if (isText(k, "y") or isText(k, "Y")) a.delete() else a.setMsg(false, "Delete cancelled", .{});
            },
            .input => switch (k) {
                .esc, .ctrl_c => {
                    a.mode = .normal;
                    a.setMsg(false, "{s} cancelled", .{if (a.adding) "Add" else "Edit"});
                },
                .enter => try a.commitInput(),
                else => a.line.handle(k),
            },
            .normal => try a.handleNormal(k),
        }
    }

    fn handleNormal(a: *App, k: Key) !void {
        const i = a.vi();
        const n = a.rowCount();
        if (k != .ignore) a.msg_len = 0;
        switch (k) {
            .ctrl_c => a.quit = true,
            .down => a.row[i] = @min(a.row[i] + 1, n -| 1),
            .up => a.row[i] -|= 1,
            .left => a.col[i] -|= 1,
            .right => a.col[i] = @min(a.col[i] + 1, ncols - 1),
            .home => a.row[i] = 0,
            .end => a.row[i] = n -| 1,
            .tab, .backtab => a.view = if (a.view == .active) .done else .active,
            .text => |s| {
                if (s.len != 1) return;
                switch (s[0]) {
                    'q' => a.quit = true,
                    'j' => return a.handleNormal(.down),
                    'k' => return a.handleNormal(.up),
                    'h' => return a.handleNormal(.left),
                    'l' => return a.handleNormal(.right),
                    'g' => return a.handleNormal(.home),
                    'G' => return a.handleNormal(.end),
                    '?' => a.mode = .help,
                    's' => a.sortByColumn(),
                    'd' => if (n > 0) {
                        a.mode = .confirm_delete;
                    },
                    'a' => {
                        a.view = .active;
                        a.startAdd();
                    },
                    'e' => if (a.view == .active)
                        a.startEdit()
                    else
                        a.setMsg(true, "Completed records can't be edited (u restores the chore)", .{}),
                    'c', ' ' => if (a.view == .active)
                        try a.complete()
                    else
                        a.setMsg(true, "Already completed; press u to restore", .{}),
                    'u' => if (a.view == .done)
                        try a.uncomplete()
                    else
                        a.setMsg(true, "Press Tab to see completed chores, then u to restore", .{}),
                    else => {},
                }
            },
            else => {},
        }
    }

    // ------------------------------------------------------------ rendering

    fn render(a: *App) !void {
        const o = a.out;
        const sz = termSize();
        const w = sz.w;
        const h = sz.h;
        const vi_ = a.vi();
        const body_h = h -| 4;

        try o.writeAll("\x1b[?25l\x1b[H\x1b[0m");

        // Title bar.
        {
            var buf: [256]u8 = undefined;
            const s = a.sort[vi_];
            const t = std.fmt.bufPrint(&buf, " Chores   {s}Active ({d}){s}   {s}Completed ({d}){s}   sort: {s} {s}", .{
                if (a.view == .active) "[" else " ",
                a.store.chores.items.len,
                if (a.view == .active) "]" else " ",
                if (a.view == .done) "[" else " ",
                a.store.done.items.len,
                if (a.view == .done) "]" else " ",
                title(s.field),
                if (s.desc) "↓" else "↑",
            }) catch "";
            try o.writeAll("\x1b[1;1H\x1b[7;1m");
            try writeCell(o, t, w);
            try o.writeAll("\x1b[0m");
        }

        const cols = columns(a.view);
        const ws = widths(a.view, w);

        // Header.
        try o.writeAll("\x1b[2;1H\x1b[1;4m ");
        for (cols, 0..) |f, j| {
            if (j > 0) try o.writeByte(' ');
            var buf: [32]u8 = undefined;
            const s = a.sort[vi_];
            const t = if (s.field == f)
                std.fmt.bufPrint(&buf, "{s} {s}", .{ title(f), if (s.desc) "↓" else "↑" }) catch title(f)
            else
                title(f);
            try writeCell(o, t, ws[j]);
        }
        try o.writeAll("\x1b[0m\x1b[K");

        // Body.
        const n = a.rowCount();
        if (a.row[vi_] < a.scroll[vi_]) a.scroll[vi_] = a.row[vi_];
        if (body_h > 0 and a.row[vi_] >= a.scroll[vi_] + body_h) a.scroll[vi_] = a.row[vi_] + 1 - body_h;
        const today = Now.get().today;

        var line: usize = 0;
        while (line < body_h) : (line += 1) {
            try o.print("\x1b[{d};1H", .{line + 3});
            if (a.mode == .help) {
                if (line < help_lines.len) try writeCell(o, help_lines[line], w);
                if (line == help_lines.len) {
                    var buf: [600]u8 = undefined;
                    try writeCell(o, std.fmt.bufPrint(&buf, "  Data file: {s}", .{a.path}) catch "", w);
                }
                try o.writeAll("\x1b[K");
                continue;
            }
            const r = a.scroll[vi_] + line;
            if (r >= n) {
                if (n == 0 and line == 1) {
                    try o.writeAll("\x1b[2m");
                    try writeCell(o, switch (a.view) {
                        .active => "   No chores. Press a to add one.",
                        .done => "   No completed chores yet.",
                    }, w);
                    try o.writeAll("\x1b[0m");
                }
                try o.writeAll("\x1b[K");
                continue;
            }
            const selected = r == a.row[vi_];
            const chore = switch (a.view) {
                .active => a.store.chores.items[r],
                .done => a.store.done.items[r].chore,
            };
            try o.writeAll(if (selected) "\x1b[1m›\x1b[0m" else " ");
            for (cols, 0..) |f, j| {
                if (j > 0) try o.writeByte(' ');
                if (a.view == .active and f == .due) if (chore.due) |d| {
                    if (d < today) try o.writeAll("\x1b[31m") else if (d == today) try o.writeAll("\x1b[33m");
                };
                if (selected) try o.writeAll(if (j == a.col[vi_]) "\x1b[7;1m" else "\x1b[1m");
                var buf: [16]u8 = undefined;
                const t = if (f == .completed) a.store.done.items[r].completed_at else fieldValue(chore, f, &buf);
                try writeCell(o, t, ws[j]);
                try o.writeAll("\x1b[0m");
            }
            try o.writeAll("\x1b[K");
        }

        // Message line.
        try o.print("\x1b[{d};1H", .{h -| 1});
        if (a.msg_len > 0) {
            try o.writeAll(if (a.msg_err) "\x1b[31m" else "\x1b[32m");
            try writeCell(o, a.msg_buf[0..a.msg_len], w);
            try o.writeAll("\x1b[0m");
        }
        try o.writeAll("\x1b[K");

        // Bottom line: prompt or key hints.
        try o.print("\x1b[{d};1H\x1b[K", .{h});
        switch (a.mode) {
            .input => {
                var buf: [64]u8 = undefined;
                const prefix = if (a.adding)
                    std.fmt.bufPrint(&buf, "New chore [{d}/5] ", .{std.mem.indexOfScalar(Field, &add_fields, a.input_field).? + 1}) catch ""
                else
                    std.fmt.bufPrint(&buf, "Edit ", .{}) catch "";
                const lbl = label(a.input_field);
                try o.writeAll("\x1b[1m");
                try o.writeAll(prefix);
                try o.writeAll(lbl);
                try o.writeAll("\x1b[0m");
                try o.writeAll(a.line.text());
                const cx = cpCount(prefix) + cpCount(lbl) + cpCount(a.line.text()[0..a.line.cur]) + 1;
                try o.print("\x1b[{d};{d}H\x1b[?25h", .{ h, @min(cx, w) });
            },
            .confirm_delete => {
                const name = switch (a.view) {
                    .active => a.store.chores.items[a.row[0]].name,
                    .done => a.store.done.items[a.row[1]].chore.name,
                };
                var buf: [600]u8 = undefined;
                try o.writeAll("\x1b[1;33m");
                try writeCell(o, std.fmt.bufPrint(&buf, "Delete \"{s}\"? (y/n)", .{name}) catch "Delete? (y/n)", w);
                try o.writeAll("\x1b[0m");
            },
            .help => try writeCell(o, "Press any key to close help", w),
            .normal => {
                try o.writeAll("\x1b[2m");
                try writeCell(o, switch (a.view) {
                    .active => " a add  e edit  c complete  d delete  s sort  Tab completed  ? help  q quit",
                    .done => " u uncomplete  d delete  s sort  Tab active  ? help  q quit",
                }, w);
                try o.writeAll("\x1b[0m");
            },
        }
        try o.flush();
    }
};

const help_lines = [_][]const u8{
    "  Navigation",
    "    h j k l / arrows    move between cells;  g / G  first / last row",
    "    Tab                 switch between active and completed chores",
    "  Active chores",
    "    a                   add a chore (Enter accepts each default, Esc cancels)",
    "    e                   edit the cell under the cursor",
    "    c / Space           complete; repeating chores come back due <repeat> from today",
    "    d                   delete",
    "  Completed chores",
    "    u                   uncomplete (restore the chore and its old due date)",
    "    d                   delete the record",
    "  Everywhere",
    "    s                   sort by the current column (again to reverse)",
    "    ?                   this help;  q / Ctrl-C  quit",
};

// ---------------------------------------------------------------- main

const usage =
    \\Usage: chores [--file PATH]
    \\
    \\A terminal app for household chores.
    \\
    \\Options:
    \\  -f, --file PATH   data file (default: $CHORES_FILE, or ~/.chores.json)
    \\  -h, --help        show this help
    \\
;

pub fn main(init: std.process.Init) !void {
    const arena = init.arena.allocator();
    const io = init.io;
    const eql = std.mem.eql;

    const args = try init.minimal.args.toSlice(arena);
    var path: ?[]const u8 = null;
    var i: usize = 1;
    while (i < args.len) : (i += 1) {
        const arg = args[i];
        if (eql(u8, arg, "-h") or eql(u8, arg, "--help")) {
            std.debug.print("{s}", .{usage});
            return;
        } else if (eql(u8, arg, "-f") or eql(u8, arg, "--file")) {
            i += 1;
            if (i >= args.len) {
                std.debug.print("error: {s} needs a path\n\n{s}", .{ arg, usage });
                std.process.exit(2);
            }
            path = args[i];
        } else if (std.mem.startsWith(u8, arg, "--file=")) {
            path = arg["--file=".len..];
        } else {
            std.debug.print("error: unknown argument '{s}'\n\n{s}", .{ arg, usage });
            std.process.exit(2);
        }
    }
    if (path == null) path = init.environ_map.get("CHORES_FILE");
    if (path == null) {
        const home = init.environ_map.get("HOME") orelse {
            std.debug.print("error: $HOME is not set; use --file PATH\n", .{});
            std.process.exit(1);
        };
        path = try std.fs.path.join(arena, &.{ home, ".chores.json" });
    }

    const store = store_mod.load(io, arena, path.?) catch |e| {
        std.debug.print("error: could not read {s}: {s}\n", .{ path.?, @errorName(e) });
        std.process.exit(1);
    };

    const term = Term.enable() catch {
        std.debug.print("error: chores must be run in an interactive terminal\n", .{});
        std.process.exit(1);
    };
    defer term.restore();

    var out_buf: [1 << 16]u8 = undefined;
    var fw: Io.File.Writer = .init(.stdout(), io, &out_buf);
    const out = &fw.interface;

    try out.writeAll("\x1b[?1049h");
    defer {
        out.writeAll("\x1b[0m\x1b[?25h\x1b[?1049l") catch {};
        out.flush() catch {};
    }

    var app: App = .{ .io = io, .gpa = init.gpa, .path = path.?, .store = store, .out = out };
    app.resort(null);
    try app.render();

    var last = termSize();
    while (!app.quit) {
        var buf: [256]u8 = undefined;
        const n = posix.read(posix.STDIN_FILENO, &buf) catch |e| switch (e) {
            error.WouldBlock => 0,
            else => return e,
        };
        if (n == 0) {
            const sz = termSize();
            if (sz.w != last.w or sz.h != last.h) {
                last = sz;
                try app.render();
            }
            continue;
        }
        var p: KeyParser = .{ .buf = buf[0..n] };
        while (p.next()) |k| {
            try app.handle(k);
            if (app.quit) break;
        }
        if (!app.quit) try app.render();
    }
}
