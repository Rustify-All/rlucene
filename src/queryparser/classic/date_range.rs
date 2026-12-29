/*
 * Licensed to the Apache Software Foundation (ASF) under one or more
 * contributor license agreements.  See the NOTICE file distributed with
 * this work for additional information regarding copyright ownership.
 * The ASF licenses this file to You under the Apache License, Version 2.0
 * (the "License"); you may not use this file except in compliance with
 * the License.  You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */
use crate::core::document::date_tools::{DateTools, Resolution};
use crate::queryparser::flexible::standard::common_query_parser_configuration::{Locale, TimeZone};
use chrono::{
  DateTime, Datelike, FixedOffset, Local, Months, NaiveDate, NaiveDateTime, Offset, TimeDelta,
  TimeZone as ChronoTimeZone, Utc,
};
use chrono_tz::Tz;
use std::borrow::Cow;

pub(super) fn default_locale() -> Locale {
  let name = windows_locale()
    .or_else(|| {
      ["LC_ALL", "LC_TIME", "LANG"]
        .into_iter()
        .filter_map(|key| std::env::var(key).ok())
        .find(|name| !name.is_empty())
    })
    .unwrap_or_else(|| "en-US".to_owned());
  let name = locale_name(&name);
  if name.eq_ignore_ascii_case("c") || name.eq_ignore_ascii_case("posix") {
    Locale("en-US".to_owned())
  } else {
    Locale(name.replace('_', "-"))
  }
}

#[cfg(windows)]
fn windows_locale() -> Option<String> {
  use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;

  // `LOCALE_NAME_MAX_LENGTH` includes the terminating NUL code unit.
  let mut name = [0; 85];
  // SAFETY: name points to 85 writable UTF-16 code units, the supplied capacity.
  let written = unsafe { GetUserDefaultLocaleName(name.as_mut_ptr(), name.len() as i32) };
  let length = usize::try_from(written).ok()?.checked_sub(1)?;
  String::from_utf16(name.get(..length)?).ok()
}

#[cfg(not(windows))]
fn windows_locale() -> Option<String> {
  None
}

pub(super) fn default_time_zone() -> TimeZone {
  let zone = std::env::var("TZ")
    .ok()
    .map(|zone| zone.trim_start_matches(':').to_owned())
    .or_else(|| iana_time_zone::get_timezone().ok());
  let zone = zone.filter(|zone| zone.parse::<Tz>().is_ok() || fixed_offset(zone).is_some());
  TimeZone(zone.unwrap_or_else(|| "local".to_owned()))
}

/// Converts short-date bounds through DateTools. Unsupported formats and unparseable
/// bounds retain their original text.
pub(super) fn convert_bounds<'a>(
  lower: Option<&'a str>,
  upper: Option<&'a str>,
  resolution: Option<Resolution>,
  locale: &Locale,
  time_zone: &TimeZone,
  end_inclusive: bool,
) -> (Option<Cow<'a, str>>, Option<Cow<'a, str>>) {
  let unchanged = || (lower.map(Cow::Borrowed), upper.map(Cow::Borrowed));
  let Some(resolution) = resolution else {
    return unchanged();
  };
  let Some((pattern, year_offset)) = short_date_pattern(&locale.0) else {
    return unchanged();
  };

  let now = Local::now().naive_local();
  let convert = |bound, inclusive_upper| {
    let converted = parse_short_date(bound, pattern, year_offset, now)
      .and_then(|date| resolve_local_datetime(&Local, date.and_hms_opt(0, 0, 0)?))
      .and_then(|date| {
        if inclusive_upper {
          // The query supplies only a date. Include documents through
          // the last possible instant of that day in the configured zone.
          inclusive_end_of_day(&date, time_zone)
        } else {
          Some(date.to_utc())
        }
      })
      .and_then(|date| DateTools::date_to_string(date, resolution).ok());
    match converted {
      Some(date) => Cow::Owned(date),
      None => Cow::Borrowed(bound),
    }
  };
  (
    lower.map(|bound| convert(bound, false)),
    upper.map(|bound| convert(bound, end_inclusive)),
  )
}

fn locale_name(locale: &str) -> &str {
  locale.split(['.', '@']).next().unwrap_or(locale)
}

/// Numeric short-date patterns for the supported locales.
fn short_date_pattern(locale: &str) -> Option<(&'static str, i32)> {
  let locale = locale_name(locale).to_ascii_lowercase();
  let mut parts = locale.split(['-', '_']);
  let language = parts.next()?;
  let region = parts.find(|part| part.len() == 2 || part.len() == 3);

  let pattern = match (language, region) {
    ("c" | "posix", _) | ("en", None | Some("us" | "ph")) => "m/d/y",
    ("en" | "fr", Some("ca")) | ("sv" | "lt", _) => "y-m-d",
    ("en", Some("za")) | ("zh", None | Some("cn" | "tw")) | ("ja" | "fa", _) => "y/m/d",
    ("es", Some("cl")) | ("nl", None | Some("nl")) => "d-m-y",
    ("bg", _) => "d.m.y\u{202f}г.",
    ("fr", Some("ch"))
    | (
      "cs" | "da" | "de" | "et" | "fi" | "he" | "lv" | "nb" | "nn" | "pl" | "ro" | "ru" | "tr"
      | "uk",
      _,
    ) => "d.m.y",
    ("sk" | "sl", _) => "d. m. y",
    ("hr", _) => "d. m. y.",
    ("sr", _) => "d.m.y.",
    ("hu" | "ko", _) => "y. m. d.",
    ("ar", _) => "d\u{200f}/m\u{200f}/y",
    ("th", None | Some("th")) => return Some(("d/m/y", 543)),
    (
      "bn" | "el" | "en" | "es" | "fr" | "hi" | "id" | "it" | "ms" | "nl" | "pt" | "th" | "vi"
      | "zh",
      _,
    ) => "d/m/y",
    _ => return None,
  };
  Some((pattern, 0))
}

fn parse_short_date(
  mut input: &str,
  pattern: &str,
  year_offset: i32,
  now: NaiveDateTime,
) -> Option<NaiveDate> {
  let mut year = 0;
  let mut month = 0;
  let mut day = 0;
  let mut two_digit_year = false;
  for element in pattern.chars() {
    match element {
      'y' => (year, two_digit_year) = read_number(&mut input)?,
      'm' => month = read_number(&mut input)?.0,
      'd' => day = read_number(&mut input)?.0,
      literal => input = input.strip_prefix(literal)?,
    }
  }

  if !two_digit_year {
    return normalize_date(year.checked_sub(year_offset)?, month, day);
  }
  // DateFormat interprets two-digit years in the window beginning 80 years ago.
  let pivot_date = now.date().checked_sub_months(Months::new(80 * 12))?;
  let pivot = pivot_date.and_time(now.time());
  let pivot_year = pivot.year() + year_offset;
  year += pivot_year.div_euclid(100) * 100;
  if year < pivot_year {
    year += 100;
  }
  let mut date = normalize_date(year - year_offset, month, day)?;
  if year == pivot_year && date.and_hms_opt(0, 0, 0)? < pivot {
    date = normalize_date(year + 100 - year_offset, month, day)?;
  }
  Some(date)
}

fn read_number(input: &mut &str) -> Option<(i32, bool)> {
  let mut text = input.trim_start_matches([' ', '\t']);
  let negative = text.starts_with('-');
  if negative {
    text = &text[1..];
  }
  let mut value = 0i32;
  let mut digits = 0;
  let mut consumed = 0;
  for digit in text.chars() {
    let Some(number) = decimal_digit(digit) else {
      break;
    };
    value = value.checked_mul(10)?.checked_add(number)?;
    digits += 1;
    consumed += digit.len_utf8();
  }
  if digits == 0 {
    return None;
  }
  *input = &text[consumed..];
  Some((
    if negative { -value } else { value },
    !negative && digits == 2,
  ))
}

fn decimal_digit(character: char) -> Option<i32> {
  if let Some(digit) = character.to_digit(10) {
    return Some(digit as i32);
  }
  let code = character as u32;
  // Decimal digit sets used by the supported non-Latin locale patterns.
  [0x0660, 0x06f0, 0x0966, 0x09e6, 0x0e50, 0xff10]
    .into_iter()
    .find_map(|zero| code.checked_sub(zero).filter(|digit| *digit < 10))
    .map(|digit| digit as i32)
}

fn normalize_date(year: i32, month: i32, day: i32) -> Option<NaiveDate> {
  // Lenient parsing rolls overflow in month and day into the next date.
  let month = month.checked_sub(1)?;
  let year = year.checked_add(month.div_euclid(12))?;
  let date = NaiveDate::from_ymd_opt(year, month.rem_euclid(12) as u32 + 1, 1)?;
  date.checked_add_signed(TimeDelta::try_days(i64::from(day) - 1)?)
}

fn inclusive_end_of_day(date: &DateTime<Local>, zone: &TimeZone) -> Option<DateTime<Utc>> {
  fn in_zone<T: ChronoTimeZone>(date: &DateTime<Local>, zone: &T) -> Option<DateTime<Utc>> {
    let utc = date.naive_utc();
    let offset = zone.offset_from_utc_datetime(&utc).fix();
    let end = utc
      .checked_add_offset(offset)?
      .date()
      .and_hms_milli_opt(23, 59, 59, 999)?;
    Some(resolve_local_datetime(zone, end)?.to_utc())
  }

  if zone.0 == "local" {
    return in_zone(date, &Local);
  }
  if let Ok(zone) = zone.0.parse::<Tz>() {
    return in_zone(date, &zone);
  }
  in_zone(date, &fixed_offset(&zone.0)?)
}

fn resolve_local_datetime<T: ChronoTimeZone>(
  zone: &T,
  datetime: NaiveDateTime,
) -> Option<DateTime<T>> {
  if let Some(resolved) = zone.from_local_datetime(&datetime).latest() {
    return Some(resolved);
  }
  // A lenient Calendar interprets a time skipped by a clock change using
  // the old offset, moving it forward by the size of the gap.
  let previous = datetime.checked_sub_signed(TimeDelta::days(1))?;
  let previous = zone.from_local_datetime(&previous).latest()?;
  let offset = i64::from(previous.offset().fix().local_minus_utc());
  let utc = datetime.checked_sub_signed(TimeDelta::seconds(offset))?;
  Some(utc.and_utc().with_timezone(zone))
}

fn fixed_offset(zone: &str) -> Option<FixedOffset> {
  let zone = zone
    .strip_prefix("GMT")
    .or_else(|| zone.strip_prefix("UTC"))
    .unwrap_or(zone);
  let (negative, digits) = match zone.as_bytes().first()? {
    b'+' => (false, &zone[1..]),
    b'-' => (true, &zone[1..]),
    _ => return None,
  };
  let (hours, minutes) = if let Some((hours, minutes)) = digits.split_once(':') {
    (hours, minutes)
  } else if digits.len() <= 2 {
    (digits, "00")
  } else {
    digits.split_at_checked(digits.len() - 2)?
  };
  if !(1..=2).contains(&hours.len())
    || minutes.len() != 2
    || !hours
      .bytes()
      .chain(minutes.bytes())
      .all(|digit| digit.is_ascii_digit())
  {
    return None;
  }
  let hours = i32::from(hours.parse::<u8>().ok()?);
  let minutes = i32::from(minutes.parse::<u8>().ok()?);
  if minutes >= 60 {
    return None;
  }
  let seconds = 3600 * hours + 60 * minutes;
  FixedOffset::east_opt(if negative { -seconds } else { seconds })
}
