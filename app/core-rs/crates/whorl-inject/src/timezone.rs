//! 时区偏移（Go `timezone.go`）：真实 IANA 库（`chrono-tz`）计算，查不到报错。
//!
//! 三条硬约束：
//! 1. 任意 IANA 时区都要给出正确偏移；
//! 2. 查不到必须报错，绝不静默返回 0；
//! 3. 符号换算只在 [`js_get_timezone_offset`] 一处：Go `Zone()` 返回当地相对 UTC 的秒
//!    （东八区 +28800），JS `getTimezoneOffset()` 返回 (UTC − 当地) 分钟（东八区 −480）。
//!
//! 错误文本逐字复刻 Go：`未知时区 "X": unknown time zone X`，
//! 非法路径形状则是 `time: invalid location name`（Go `time.LoadLocation` 的口径）。

use std::str::FromStr;

use chrono::{DateTime, Offset as _, TimeZone as _, Utc};
use chrono_tz::OffsetName as _;
use chrono_tz::Tz;

use crate::error::InjectError;

/// 现在这个时刻的 unix 秒（不超过 i64 范围；时钟早于 1970 返回 0）。
fn now_unix() -> i64 {
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
        Err(_) => 0,
    }
}

/// Go 的 `isValidLocationName`（src/time/zoneinfo.go）：空、绝对路径、含 `..`、数字开头、
/// 超出 `[A-Za-z0-9+\-_.]` 与 `/` 的一律是 `time: invalid location name`。
fn go_valid_location_name(zone: &str) -> bool {
    if zone.is_empty() || zone.starts_with('/') || zone.contains("..") {
        return false;
    }
    let bytes = zone.as_bytes();
    if bytes[0].is_ascii_digit() || bytes[0] == b'\\' {
        return false;
    }
    bytes
        .iter()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'/' | b'_' | b'+' | b'-' | b'.'))
}

/// 把合法形状的时区名解析成 `chrono_tz::Tz`；`Local` 按 UTC 处理（Go 读宿主时区，
/// 这里无进程级 TZ 状态，记为已知差异）。
fn parse_zone(tz: &str) -> Result<Tz, InjectError> {
    if tz == "Local" || tz == "UTC" {
        return Ok(Tz::UTC);
    }
    Tz::from_str(tz).map_err(|_| InjectError::UnknownTimezone {
        zone: tz.to_string(),
        msg: format!("unknown time zone {tz}"),
    })
}
/// Go `ZoneOffsetSeconds`：某 IANA 时区在 `t`（unix 秒）时刻相对 UTC 的秒偏移。
///
/// # Errors
/// 空串、非法路径形状、未知时区。
pub fn zone_offset_seconds(tz: &str, at_unix: i64) -> Result<i64, InjectError> {
    if tz.is_empty() {
        return Err(InjectError::EmptyTimezone);
    }
    // Go 对 `Local` 特殊处理（读宿主本地时区）；这里按 UTC（见 `parse_zone`）。
    if tz != "Local" && !go_valid_location_name(tz) {
        return Err(InjectError::UnknownTimezone {
            zone: tz.to_string(),
            msg: "time: invalid location name".to_string(),
        });
    }
    let loc = parse_zone(tz)?;
    let dt: DateTime<Utc> = DateTime::from_timestamp(at_unix, 0)
        .unwrap_or_else(|| DateTime::from_timestamp(0, 0).unwrap_or_default());
    let off = loc
        .offset_from_utc_datetime(&dt.naive_utc())
        .fix()
        .local_minus_utc();
    Ok(i64::from(off))
}

/// Go `JSGetTimezoneOffset`：秒偏移换算成 JS `getTimezoneOffset()` 的分钟数（取负）。
///
/// # Errors
/// 同上；秒偏移不是 60 的整数倍时也报错。
pub fn js_get_timezone_offset(tz: &str, at_unix: i64) -> Result<i64, InjectError> {
    let off = zone_offset_seconds(tz, at_unix)?;
    if off % 60 != 0 {
        return Err(InjectError::NonWholeMinuteOffset {
            zone: tz.to_string(),
            off,
        });
    }
    Ok(-(off / 60))
}

/// Go `OffsetForTimezone(tz)`：在 `now` 这个显式时刻上的 JS 语义分钟偏移。
///
/// # Errors
/// 同 [`js_get_timezone_offset`]。
pub fn offset_for_timezone_at(tz: &str, now_unix: i64) -> Result<i64, InjectError> {
    js_get_timezone_offset(tz, now_unix)
}

/// Go `OffsetForTimezone(tz)`：真实时钟版本。
///
/// # Errors
/// 同 [`js_get_timezone_offset`]。
pub fn offset_for_timezone(tz: &str) -> Result<i64, InjectError> {
    js_get_timezone_offset(tz, now_unix())
}

/// Go `MustOffsetForTimezone`：错误时返回 0。
#[must_use]
pub fn must_offset_for_timezone(tz: &str) -> i64 {
    offset_for_timezone(tz).unwrap_or(0)
}

/// Go `ValidateTimezone`：能解析才算合法。
///
/// # Errors
/// 未知或非法时区。
pub fn validate_timezone(tz: &str) -> Result<(), InjectError> {
    zone_offset_seconds(tz, now_unix()).map(|_| ())
}

/// Go `TimezoneExpectation` 的 `dst_name` 部分：该时刻该时区的缩写（如 `CST` / `EST`）。
/// 返回 `(offsetMin, dstName)`；`now` 为 unix 秒。
///
/// # Errors
/// 空串 / 非法 / 未知时区。
pub fn timezone_expectation_at(tz: &str, now_unix: i64) -> Result<(i64, String), InjectError> {
    if tz.is_empty() {
        return Err(InjectError::EmptyTimezone);
    }
    if tz != "Local" && !go_valid_location_name(tz) {
        return Err(InjectError::UnknownTimezone {
            zone: tz.to_string(),
            msg: "time: invalid location name".to_string(),
        });
    }
    let loc = parse_zone(tz)?;
    // 秒级时间戳 → 当地日历（chrono-tz 的 abbreviation 需要 Offset 结果）。
    let dt: DateTime<Utc> = DateTime::from_timestamp(now_unix, 0)
        .unwrap_or_else(|| DateTime::from_timestamp(0, 0).unwrap_or_default());
    let off = loc.offset_from_utc_datetime(&dt.naive_utc());
    let secs = i64::from(off.fix().local_minus_utc());
    let name = match off.abbreviation() {
        Some(ab) if !ab.is_empty() => ab.to_string(),
        // chrono-tz 对纯数字偏移时区（Asia/Bangkok 的 "+07"、Asia/Kathmandu 的 "+0545"、
        // Etc/GMT+5 的 "-05" 等）不给缩写 —— 按 Go `time.Zone()` 的数字时区名格式补：
        // 符号 + 两位小时（分钟非零时再跟两位分钟）。
        _ => {
            let sign = if secs < 0 { '-' } else { '+' };
            let abs = secs.abs();
            let (h, m) = (abs / 3600, (abs % 3600) / 60);
            if m == 0 {
                format!("{sign}{h:02}")
            } else {
                format!("{sign}{h:02}{m:02}")
            }
        }
    };
    Ok((-(secs / 60), name))
}

/// Go `TimezoneExpectation`：真实时钟版本 → `(offsetMin, dstName)`。
///
/// # Errors
/// 同上。
pub fn timezone_expectation(tz: &str) -> Result<(i64, String), InjectError> {
    timezone_expectation_at(tz, now_unix())
}
