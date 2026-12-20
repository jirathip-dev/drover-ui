//! Zero-dependency safe-Rust local timezone offset lookup (RFC 8536 `TZif` + POSIX `TZ`) for scene lighting.

use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::model::config::SceneLight;

/// How long cached local timezone data (`TZ` / `/etc/localtime`) stays fresh before re-checking disk.
const TZ_CACHE_TTL: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
enum CachedTzData {
    Tzif(Vec<u8>),
    Posix(String),
    Utc,
}

#[derive(Debug, Clone)]
struct CachedTzEntry {
    tz_env: Option<String>,
    loaded_at: Instant,
    data: CachedTzData,
}

static TZ_CACHE: LazyLock<Mutex<Option<CachedTzEntry>>> = LazyLock::new(|| Mutex::new(None));

/// Returns whether the Scene view should render night lighting at `unix_secs` for `utc_offset_secs`.
///
/// Matches Web UI `nightNow()` (`web/src/scene.js`): daylight is `07:00..19:00` local time,
/// night is `< 7 || >= 19`.
#[must_use]
pub(crate) fn is_scene_night_at(light: SceneLight, unix_secs: i64, utc_offset_secs: i32) -> bool {
    match light {
        SceneLight::Day => false,
        SceneLight::Night => true,
        SceneLight::Auto => {
            let hour = local_hour_at(unix_secs, utc_offset_secs);
            !(7..19).contains(&hour)
        }
    }
}

/// Returns whether the Scene view should render night lighting right now in the system's local timezone.
#[must_use]
pub(crate) fn is_scene_night_now(light: SceneLight, now_unix: i64) -> bool {
    if light != SceneLight::Auto {
        return is_scene_night_at(light, now_unix, 0);
    }
    is_scene_night_at(light, now_unix, local_utc_offset_secs(now_unix))
}

/// Computes the local clock hour (`0..24`) for `unix_secs` given `utc_offset_secs` east of UTC.
#[must_use]
pub(crate) fn local_hour_at(unix_secs: i64, utc_offset_secs: i32) -> u32 {
    let local_secs = unix_secs.saturating_add(i64::from(utc_offset_secs));
    let secs_in_day = local_secs.rem_euclid(86_400);
    u32::try_from(secs_in_day / 3600).unwrap_or(12)
}

/// Resolves the system's local UTC offset in seconds (positive east of UTC, negative west) at `unix_secs`.
///
/// Honors the `TZ` environment variable (zoneinfo path, IANA zone name, or POSIX `TZ` string) and
/// falls back to `/etc/localtime`, caching loaded timezone bytes for 60 seconds so renders avoid
/// repeated filesystem reads. Returns `0` (UTC) if neither can be read.
#[must_use]
pub(crate) fn local_utc_offset_secs(unix_secs: i64) -> i32 {
    let tz_env = std::env::var("TZ")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let data = {
        let mut cache = TZ_CACHE.lock().unwrap_or_else(PoisonError::into_inner);
        let fresh = cache
            .as_ref()
            .filter(|entry| entry.tz_env == tz_env && entry.loaded_at.elapsed() < TZ_CACHE_TTL);
        if let Some(entry) = fresh {
            entry.data.clone()
        } else {
            let loaded = load_tz_data(tz_env.as_deref());
            *cache = Some(CachedTzEntry {
                tz_env,
                loaded_at: Instant::now(),
                data: loaded.clone(),
            });
            loaded
        }
    };
    match data {
        CachedTzData::Tzif(bytes) => tzif_utc_offset_secs(&bytes, unix_secs).unwrap_or(0),
        CachedTzData::Posix(spec) => parse_posix_tz_offset(&spec, unix_secs).unwrap_or(0),
        CachedTzData::Utc => 0,
    }
}

fn load_tz_data(tz_spec: Option<&str>) -> CachedTzData {
    if let Some(spec) = tz_spec {
        let raw = spec.strip_prefix(':').unwrap_or(spec);
        if raw.starts_with('/') {
            return std::fs::read(Path::new(raw))
                .ok()
                .map_or(CachedTzData::Utc, CachedTzData::Tzif);
        }
        if !raw.contains("..") && !raw.is_empty() {
            for base in ["/var/db/timezone/zoneinfo", "/usr/share/zoneinfo"] {
                let candidate = PathBuf::from(base).join(raw);
                if let Ok(bytes) = std::fs::read(&candidate) {
                    return CachedTzData::Tzif(bytes);
                }
            }
        }
        return CachedTzData::Posix(raw.to_owned());
    }
    std::fs::read(Path::new("/etc/localtime"))
        .ok()
        .map_or(CachedTzData::Utc, CachedTzData::Tzif)
}

#[derive(Debug, Clone, Copy)]
struct TzifHeader {
    version: u8,
    isutcnt: usize,
    isstdcnt: usize,
    leapcnt: usize,
    timecnt: usize,
    typecnt: usize,
    charcnt: usize,
}

fn read_be_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset.checked_add(4)?)?;
    let arr: [u8; 4] = slice.try_into().ok()?;
    Some(u32::from_be_bytes(arr))
}

fn read_be_i32(bytes: &[u8], offset: usize) -> Option<i32> {
    let slice = bytes.get(offset..offset.checked_add(4)?)?;
    let arr: [u8; 4] = slice.try_into().ok()?;
    Some(i32::from_be_bytes(arr))
}

fn read_be_i64(bytes: &[u8], offset: usize) -> Option<i64> {
    let slice = bytes.get(offset..offset.checked_add(8)?)?;
    let arr: [u8; 8] = slice.try_into().ok()?;
    Some(i64::from_be_bytes(arr))
}

fn parse_tzif_header(bytes: &[u8], offset: usize) -> Option<TzifHeader> {
    if bytes.get(offset..offset.checked_add(4)?)? != b"TZif" {
        return None;
    }
    let version = *bytes.get(offset.checked_add(4)?)?;
    Some(TzifHeader {
        version,
        isutcnt: usize::try_from(read_be_u32(bytes, offset.checked_add(20)?)?).ok()?,
        isstdcnt: usize::try_from(read_be_u32(bytes, offset.checked_add(24)?)?).ok()?,
        leapcnt: usize::try_from(read_be_u32(bytes, offset.checked_add(28)?)?).ok()?,
        timecnt: usize::try_from(read_be_u32(bytes, offset.checked_add(32)?)?).ok()?,
        typecnt: usize::try_from(read_be_u32(bytes, offset.checked_add(36)?)?).ok()?,
        charcnt: usize::try_from(read_be_u32(bytes, offset.checked_add(40)?)?).ok()?,
    })
}

fn tzif_body_len(hdr: TzifHeader, time_width: usize) -> Option<usize> {
    let leap_width = time_width.checked_add(4)?;
    hdr.timecnt
        .checked_mul(time_width)?
        .checked_add(hdr.timecnt)?
        .checked_add(hdr.typecnt.checked_mul(6)?)?
        .checked_add(hdr.charcnt)?
        .checked_add(hdr.leapcnt.checked_mul(leap_width)?)?
        .checked_add(hdr.isstdcnt)?
        .checked_add(hdr.isutcnt)
}

/// Parses an RFC 8536 `TZif` binary buffer (v1, v2, v3, or v4) and returns the UTC offset in seconds at `unix_secs`.
#[must_use]
pub(crate) fn tzif_utc_offset_secs(bytes: &[u8], unix_secs: i64) -> Option<i32> {
    let hdr1 = parse_tzif_header(bytes, 0)?;
    let (hdr, body_offset, time_width) = if hdr1.version >= b'2' {
        let v1_body = tzif_body_len(hdr1, 4)?;
        let hdr2_offset = 44_usize.checked_add(v1_body)?;
        let hdr2 = parse_tzif_header(bytes, hdr2_offset)?;
        (hdr2, hdr2_offset.checked_add(44)?, 8_usize)
    } else {
        (hdr1, 44_usize, 4_usize)
    };

    if hdr.typecnt == 0 {
        return None;
    }
    let body_len = tzif_body_len(hdr, time_width)?;
    let footer_offset = body_offset.checked_add(body_len)?;
    let transitions_end = body_offset.checked_add(hdr.timecnt.checked_mul(time_width)?)?;
    let indices_end = transitions_end.checked_add(hdr.timecnt)?;
    let types_end = indices_end.checked_add(hdr.typecnt.checked_mul(6)?)?;
    if types_end > bytes.len() {
        return None;
    }

    let read_utoff = |type_idx: usize| -> Option<i32> {
        if type_idx >= hdr.typecnt {
            return None;
        }
        read_be_i32(bytes, indices_end.checked_add(type_idx.checked_mul(6)?)?)
    };

    let footer_tz = extract_tzif_footer(bytes, footer_offset);
    if hdr.timecnt == 0 {
        return footer_tz
            .and_then(|tz| parse_posix_tz_offset(tz, unix_secs))
            .or_else(|| read_utoff(0));
    }

    let mut transitions = Vec::with_capacity(hdr.timecnt);
    for idx in 0..hdr.timecnt {
        let pos = body_offset.checked_add(idx.checked_mul(time_width)?)?;
        let ts = if time_width == 8 {
            read_be_i64(bytes, pos)?
        } else {
            i64::from(read_be_i32(bytes, pos)?)
        };
        transitions.push(ts);
    }

    let pos = transitions.partition_point(|&t| t <= unix_secs);
    if pos == 0 {
        return read_utoff(0);
    }
    if pos == transitions.len()
        && let Some(tz) = footer_tz
        && let Some(offset) = parse_posix_tz_offset(tz, unix_secs)
    {
        return Some(offset);
    }
    let type_idx = usize::from(*bytes.get(transitions_end.checked_add(pos - 1)?)?);
    read_utoff(type_idx)
}

fn extract_tzif_footer(bytes: &[u8], footer_offset: usize) -> Option<&str> {
    let tail = bytes.get(footer_offset..)?;
    let body = tail.strip_prefix(b"\n")?;
    let end = body.iter().position(|&b| b == b'\n')?;
    let line = std::str::from_utf8(body.get(..end)?).ok()?.trim();
    (!line.is_empty()).then_some(line)
}

/// Parses a POSIX `TZ` string (e.g. `UTC0`, `<+07>-7`, `EST5`, `IST-5:30`, `EST5EDT,M3.2.0,M11.1.0`)
/// and returns the UTC offset in seconds (positive east of UTC) at `unix_secs`.
#[must_use]
pub(crate) fn parse_posix_tz_offset(tz: &str, unix_secs: i64) -> Option<i32> {
    let (_, rest) = parse_tz_name(tz.trim())?;
    let (std_posix_offset, rest) = parse_tz_hms(rest)?;
    let std_utc_offset = std_posix_offset.checked_neg()?;

    let rest = rest.trim();
    if rest.is_empty() {
        return Some(std_utc_offset);
    }

    let (_, after_dst_name) = parse_tz_name(rest)?;
    let (dst_utc_offset, after_dst_off) = if let Some((dst_posix, tail)) = parse_tz_hms(after_dst_name) {
        (dst_posix.checked_neg()?, tail)
    } else {
        (std_utc_offset.checked_add(3600)?, after_dst_name)
    };

    let Some(rules) = after_dst_off.strip_prefix(',') else {
        return Some(std_utc_offset);
    };
    let (start_rule, end_rule) = rules.split_once(',')?;
    let (year, _, _) = super::civil_from_days(unix_secs.div_euclid(86_400));
    let start_ts = parse_m_rule_utc(start_rule, year, std_utc_offset)?;
    let end_ts = parse_m_rule_utc(end_rule, year, dst_utc_offset)?;

    let in_dst = if start_ts < end_ts {
        unix_secs >= start_ts && unix_secs < end_ts
    } else {
        unix_secs >= start_ts || unix_secs < end_ts
    };
    Some(if in_dst { dst_utc_offset } else { std_utc_offset })
}

fn parse_tz_name(input: &str) -> Option<(&str, &str)> {
    if let Some(after_lt) = input.strip_prefix('<') {
        let close = after_lt.find('>')?;
        let name = after_lt.get(..close)?;
        let rest = after_lt.get(close + 1..)?;
        return (!name.is_empty()).then_some((name, rest));
    }
    let end = input.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(input.len());
    if end < 3 {
        return None;
    }
    Some((input.get(..end)?, input.get(end..)?))
}

fn parse_tz_hms(input: &str) -> Option<(i32, &str)> {
    let (sign, rest) = if let Some(r) = input.strip_prefix('-') {
        (-1_i32, r)
    } else if let Some(r) = input.strip_prefix('+') {
        (1_i32, r)
    } else {
        (1_i32, input)
    };
    let (hours, rest) = parse_uint_prefix(rest)?;
    let (mins, rest) = if let Some(r) = rest.strip_prefix(':') {
        parse_uint_prefix(r)?
    } else {
        (0_i32, rest)
    };
    let (secs, rest) = if let Some(r) = rest.strip_prefix(':') {
        parse_uint_prefix(r)?
    } else {
        (0_i32, rest)
    };
    if hours > 167 || mins >= 60 || secs >= 60 {
        return None;
    }
    let total = hours
        .checked_mul(3600)?
        .checked_add(mins.checked_mul(60)?)?
        .checked_add(secs)?;
    Some((sign.checked_mul(total)?, rest))
}

fn parse_uint_prefix(input: &str) -> Option<(i32, &str)> {
    let end = input.find(|c: char| !c.is_ascii_digit()).unwrap_or(input.len());
    if end == 0 {
        return None;
    }
    let val = input.get(..end)?.parse::<i32>().ok()?;
    Some((val, input.get(end..)?))
}

fn parse_m_rule_utc(rule: &str, year: i64, active_utc_offset: i32) -> Option<i64> {
    let (date_part, time_secs) = match rule.split_once('/') {
        Some((d, t)) => {
            let (secs, rem) = parse_tz_hms(t)?;
            if !rem.is_empty() {
                return None;
            }
            (d, i64::from(secs))
        }
        None => (rule, 2 * 3600),
    };
    let body = date_part.strip_prefix('M')?;
    let mut parts = body.split('.');
    let month: u32 = parts.next()?.parse().ok()?;
    let week: u32 = parts.next()?.parse().ok()?;
    let weekday: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=5).contains(&week) || weekday > 6 {
        return None;
    }
    let day = nth_weekday_of_month(year, month, week, weekday)?;
    let local_midnight = days_from_civil(year, month, day).checked_mul(86_400)?;
    Some(
        local_midnight
            .saturating_add(time_secs)
            .saturating_sub(i64::from(active_utc_offset)),
    )
}

fn nth_weekday_of_month(year: i64, month: u32, week: u32, target_wday: u32) -> Option<u32> {
    let dim = days_in_month(year, month);
    let first_days = days_from_civil(year, month, 1);
    // 1970-01-01 was Thursday (4, where Sunday = 0).
    let first_wday = u32::try_from((first_days + 4).rem_euclid(7)).ok()?;
    let delta = (target_wday + 7 - first_wday) % 7;
    let mut day = 1 + delta + (week - 1) * 7;
    if day > dim {
        day = day.saturating_sub(7);
    }
    (1..=dim).contains(&day).then_some(day)
}

const fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

const fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

/// Howard Hinnant's civil-to-days algorithm (days since 1970-01-01).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = i64::from(month);
    let d = i64::from(day);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}
