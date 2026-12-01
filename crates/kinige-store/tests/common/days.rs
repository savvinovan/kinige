//! Moments of past years for the "On this day" and replies tests: date and time in Moscow (UTC+3 all year round since 2014).

#![allow(dead_code)]

use super::moscow;
use jiff::civil::Date;
use jiff::tz::Offset;
use kinige_store::Now;

/// UTC milliseconds for Moscow local time.
pub fn ms(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> i64 {
    Offset::UTC
        .to_timestamp(Date::new(year as i16, month as i8, day as i8).unwrap().at(
            hour as i8,
            minute as i8,
            0,
            0,
        ))
        .unwrap()
        .as_millisecond()
        - 3 * 3_600_000
}

/// "Now" in Moscow.
pub fn at(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> Now {
    moscow(ms(year, month, day, hour, minute))
}
