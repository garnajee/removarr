//! Exact timestamp formatting. Stored instants are UTC unix milliseconds.

use std::sync::OnceLock;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use time::OffsetDateTime;
use time::macros::format_description;

/// `2026-11-12T08:30:00.123Z`. Out-of-range values give `invalid-time` instead of failing.
#[must_use]
pub fn iso(ms: i64) -> String {
    let fmt =
        format_description!("[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:3]Z");
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000)
        .ok()
        .and_then(|t| t.format(&fmt).ok())
        .unwrap_or_else(|| "invalid-time".to_string())
}

/// Time zone of the process (`TZ`, else `/etc/localtime`, else UTC), resolved once.
fn zone() -> &'static TimeZone {
    static ZONE: OnceLock<TimeZone> = OnceLock::new();
    ZONE.get_or_init(TimeZone::system)
}

/// Name of the time zone used by [`local`] (`Europe/Paris`, `UTC`), for the startup log.
#[must_use]
pub fn zone_name() -> String {
    zone().iana_name().unwrap_or("unnamed").to_string()
}

/// `2026-12-24 13:42:19 CET`: the instant in the process time zone, for display only (machine
/// formats keep [`iso`]). Out-of-range values give `invalid-time`.
#[must_use]
pub fn local(ms: i64) -> String {
    format_in(ms, zone())
}

/// [`local`] of an [`iso`] text; a text that is not such an instant is returned unchanged.
#[must_use]
pub fn local_of_iso(text: &str) -> String {
    text.parse::<Timestamp>()
        .map_or_else(|_| text.to_string(), |t| local(t.as_millisecond()))
}

fn format_in(ms: i64, tz: &TimeZone) -> String {
    Timestamp::from_millisecond(ms)
        .ok()
        .and_then(|t| {
            jiff::fmt::strtime::format("%Y-%m-%d %H:%M:%S %Z", &t.to_zoned(tz.clone())).ok()
        })
        .unwrap_or_else(|| "invalid-time".to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn formats_exact_utc_milliseconds() {
        assert_eq!(iso(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso(1_700_000_000_123), "2023-11-14T22:13:20.123Z");
        assert_eq!(iso(i64::MAX), "invalid-time");
    }

    #[test]
    fn formats_local_time_in_a_given_zone() {
        // Europe/Paris as a POSIX rule: no dependency on the machine's tz database.
        let paris = TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap();
        // Winter (UTC+1) and summer (UTC+2).
        assert_eq!(
            format_in(1_798_116_139_833, &paris),
            "2026-12-24 13:42:19 CET"
        );
        assert_eq!(
            format_in(1_783_513_800_000, &paris),
            "2026-07-08 14:30:00 CEST"
        );
        assert_eq!(format_in(0, &TimeZone::UTC), "1970-01-01 00:00:00 UTC");
        assert_eq!(format_in(i64::MAX, &paris), "invalid-time");
    }

    #[test]
    fn local_of_iso_keeps_other_text() {
        assert_eq!(local_of_iso("not a time"), "not a time");
        assert_eq!(local_of_iso("invalid-time"), "invalid-time");
        assert_eq!(
            local_of_iso("2023-11-14T22:13:20.000Z"),
            local(1_700_000_000_000)
        );
    }
}
