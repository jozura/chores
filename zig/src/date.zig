//! Calendar date arithmetic. Dates are represented as days since 1970-01-01.

const std = @import("std");

pub const Civil = struct { y: i32, m: u32, d: u32 };

/// Howard Hinnant's days_from_civil.
pub fn daysFromCivil(y0: i32, m: u32, d: u32) i32 {
    const y = if (m <= 2) y0 - 1 else y0;
    const era = @divFloor(y, 400);
    const yoe = y - era * 400;
    const mi: i32 = @intCast(m);
    const mp: i32 = if (mi > 2) mi - 3 else mi + 9;
    const doy = @divFloor(153 * mp + 2, 5) + @as(i32, @intCast(d)) - 1;
    const doe = yoe * 365 + @divFloor(yoe, 4) - @divFloor(yoe, 100) + doy;
    return era * 146097 + doe - 719468;
}

/// Howard Hinnant's civil_from_days.
pub fn civilFromDays(z0: i32) Civil {
    const z = z0 + 719468;
    const era = @divFloor(z, 146097);
    const doe = z - era * 146097;
    const yoe = @divFloor(doe - @divFloor(doe, 1460) + @divFloor(doe, 36524) - @divFloor(doe, 146096), 365);
    const doy = doe - (365 * yoe + @divFloor(yoe, 4) - @divFloor(yoe, 100));
    const mp = @divFloor(5 * doy + 2, 153);
    const d = doy - @divFloor(153 * mp + 2, 5) + 1;
    const m = if (mp < 10) mp + 3 else mp - 9;
    const y = yoe + era * 400;
    return .{ .y = if (m <= 2) y + 1 else y, .m = @intCast(m), .d = @intCast(d) };
}

pub fn isLeap(y: i32) bool {
    return (@mod(y, 4) == 0 and @mod(y, 100) != 0) or @mod(y, 400) == 0;
}

pub fn daysInMonth(y: i32, m: u32) u32 {
    return switch (m) {
        1, 3, 5, 7, 8, 10, 12 => 31,
        4, 6, 9, 11 => 30,
        2 => if (isLeap(y)) 29 else 28,
        else => unreachable,
    };
}

fn allDigits(s: []const u8) bool {
    for (s) |c| if (!std.ascii.isDigit(c)) return false;
    return s.len > 0;
}

/// Parses a strict ISO date `YYYY-MM-DD`.
pub fn parse(s: []const u8) error{InvalidDate}!i32 {
    if (s.len != 10 or s[4] != '-' or s[7] != '-') return error.InvalidDate;
    if (!allDigits(s[0..4]) or !allDigits(s[5..7]) or !allDigits(s[8..10])) return error.InvalidDate;
    const y = std.fmt.parseInt(i32, s[0..4], 10) catch return error.InvalidDate;
    const m = std.fmt.parseInt(u32, s[5..7], 10) catch return error.InvalidDate;
    const d = std.fmt.parseInt(u32, s[8..10], 10) catch return error.InvalidDate;
    if (m < 1 or m > 12 or d < 1 or d > daysInMonth(y, m)) return error.InvalidDate;
    return daysFromCivil(y, m, d);
}

/// Formats as `YYYY-MM-DD` into `buf`.
pub fn format(days: i32, buf: *[10]u8) []const u8 {
    const c = civilFromDays(days);
    const y: u32 = @intCast(std.math.clamp(c.y, 0, 9999));
    return std.fmt.bufPrint(buf, "{d:0>4}-{d:0>2}-{d:0>2}", .{ y, c.m, c.d }) catch unreachable;
}

pub fn addMonths(days: i32, n: i32) i32 {
    const c = civilFromDays(days);
    const total = c.y * 12 + @as(i32, @intCast(c.m - 1)) + n;
    const ny = @divFloor(total, 12);
    const nm: u32 = @intCast(@mod(total, 12) + 1);
    return daysFromCivil(ny, nm, @min(c.d, daysInMonth(ny, nm)));
}

pub const Repeat = struct {
    n: u16,
    unit: Unit,

    pub const Unit = enum { day, week, month, year };

    /// Parses `<n><d|w|m|y>`, e.g. `3d`, `2w`, `1m`, `1y`.
    pub fn parse(s: []const u8) error{InvalidRepeat}!Repeat {
        if (s.len < 2) return error.InvalidRepeat;
        const unit: Unit = switch (std.ascii.toLower(s[s.len - 1])) {
            'd' => .day,
            'w' => .week,
            'm' => .month,
            'y' => .year,
            else => return error.InvalidRepeat,
        };
        const digits = s[0 .. s.len - 1];
        if (!allDigits(digits)) return error.InvalidRepeat;
        const n = std.fmt.parseInt(u16, digits, 10) catch return error.InvalidRepeat;
        if (n == 0 or n > 9999) return error.InvalidRepeat;
        return .{ .n = n, .unit = unit };
    }

    pub fn format(r: Repeat, buf: *[8]u8) []const u8 {
        const c: u8 = switch (r.unit) {
            .day => 'd',
            .week => 'w',
            .month => 'm',
            .year => 'y',
        };
        return std.fmt.bufPrint(buf, "{d}{c}", .{ r.n, c }) catch unreachable;
    }

    pub fn apply(r: Repeat, days: i32) i32 {
        const n: i32 = r.n;
        return switch (r.unit) {
            .day => days + n,
            .week => days + 7 * n,
            .month => addMonths(days, n),
            .year => addMonths(days, 12 * n),
        };
    }

    /// Approximate length in days, used for sorting.
    pub fn approxDays(r: Repeat) u32 {
        const mult: u32 = switch (r.unit) {
            .day => 1,
            .week => 7,
            .month => 30,
            .year => 365,
        };
        return mult * r.n;
    }
};

const t = std.testing;

test "round trip" {
    var d: i32 = -800_000;
    while (d < 800_000) : (d += 37) {
        const c = civilFromDays(d);
        try t.expectEqual(d, daysFromCivil(c.y, c.m, c.d));
    }
    try t.expectEqual(@as(i32, 0), daysFromCivil(1970, 1, 1));
}

test "parse and format" {
    var buf: [10]u8 = undefined;
    const d = try parse("2026-12-14");
    try t.expectEqualStrings("2026-12-14", format(d, &buf));
    try t.expectError(error.InvalidDate, parse("2026-02-30"));
    try t.expectError(error.InvalidDate, parse("2026-1-01"));
    try t.expectError(error.InvalidDate, parse("+026-01-01"));
    _ = try parse("2024-02-29");
    try t.expectError(error.InvalidDate, parse("2023-02-29"));
}

test "repeat" {
    var buf: [10]u8 = undefined;
    const jan31 = try parse("2027-01-31");
    try t.expectEqualStrings("2027-02-28", format((try Repeat.parse("1m")).apply(jan31), &buf));
    try t.expectEqualStrings("2027-02-14", format((try Repeat.parse("2w")).apply(jan31), &buf));
    try t.expectEqualStrings("2028-01-31", format((try Repeat.parse("1Y")).apply(jan31), &buf));
    try t.expectEqualStrings("2027-12-31", format((try Repeat.parse("11m")).apply(jan31), &buf));
    try t.expectError(error.InvalidRepeat, Repeat.parse("0d"));
    try t.expectError(error.InvalidRepeat, Repeat.parse("d"));
    try t.expectError(error.InvalidRepeat, Repeat.parse("3x"));
    var rb: [8]u8 = undefined;
    try t.expectEqualStrings("3d", (try Repeat.parse("3d")).format(&rb));
}
