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
use super::date_recognizer_filter::DateRecognizerFilter;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;
use icu_locid::Locale;
use regex::Regex;
use std::collections::HashMap;

/// Creates a [`DateRecognizerFilter`] using the date pattern for a locale or an explicit
/// `datePattern` such as `yyyy-MM-dd`. Matching tests the shape of a date prefix and does not
/// validate calendar ranges.
#[derive(Debug)]
pub struct DateRecognizerFilterFactory {
  /// Original configuration and compatibility version.
  pub base: AbstractAnalysisFactory,
  date_format: Regex,
}
impl DateRecognizerFilterFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "dateRecognizer";
  /// Optional date pattern. Omit it to use the selected locale's default pattern.
  pub const DATE_PATTERN: &'static str = "datePattern";
  /// Language tag such as `en-US`. An omitted tag selects English and an empty tag selects the
  /// root locale.
  pub const LOCALE: &'static str = "locale";
  /// Parses `locale` and compiles the date pattern once for all streams. Rejects invalid language
  /// tags, unsupported pattern letters, unmatched quotes and unknown parameters.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let locale = Self::get_locale(args.remove(Self::LOCALE))?;
    let date_format = Self::get_data_format(&locale, args.remove(Self::DATE_PATTERN).as_deref())?;
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self { base, date_format })
  }
  /// The no-argument entry point returns an error. Use `new` with an argument map.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
  fn get_locale(locale: Option<String>) -> Result<String> {
    let Some(tag) = locale else {
      return Ok("en".to_owned());
    };
    if tag.is_empty() {
      return Ok("und".to_owned());
    }
    if !tag.contains('_')
      && let Ok(locale) = tag.parse::<Locale>()
    {
      return Ok(locale.to_string());
    }
    Err(LuceneError::illegal_argument(format!(
      "Invalid language tag: {tag}"
    )))
  }

  /// Compiles the pattern into a regular expression anchored at the start of a term. A missing
  /// pattern uses the localized default. An explicitly empty pattern matches nothing.
  pub fn get_data_format(locale: &str, date_pattern: Option<&str>) -> Result<Regex> {
    let data = include_str!("date_recognizer_locales.tsv");
    let mut tag = locale;
    // Try the complete locale tag first, then strip trailing subtags until the root locale is
    // reached.
    let row = loop {
      if let Some(row) = data.lines().find_map(|line| {
        let (tags, row) = line.split_once('\t')?;
        tags
          .split_ascii_whitespace()
          .any(|key| key.eq_ignore_ascii_case(tag))
          .then_some(row)
      }) {
        break row;
      }
      if tag == "und" {
        return Err(LuceneError::illegal_state("Missing root date format"));
      }
      tag = tag.rsplit_once('-').map_or("und", |(parent, _)| parent);
    };
    let mut values = row.split('\t');
    let default_pattern = values.next().unwrap_or_default();
    let [months, days, am_pm, eras] = std::array::from_fn(|_| values.next().unwrap_or_default());
    let pattern = date_pattern.unwrap_or(default_pattern);
    let mut expression = String::from(r"\A");
    let mut quoted = false;
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
      // A doubled apostrophe denotes a literal apostrophe. A single one toggles literal text.
      if c == '\'' {
        if chars.next_if_eq(&'\'').is_some() {
          expression.push('\'')
        } else {
          quoted = !quoted
        }
        continue;
      }
      if quoted || !c.is_ascii_alphabetic() {
        expression.push_str(&regex::escape(&c.to_string()));
        continue;
      }
      let mut width = 1;
      while chars.next_if_eq(&c).is_some() {
        width += 1
      }
      let names = match c {
        'G' => Some(eras),
        'M' | 'L' if width >= 3 => Some(months),
        'E' => Some(days),
        'a' => Some(am_pm),
        'z' | 'Z' => {
          // RFC 822 offsets, GMT offsets, and the names from DateFormatSymbols.
          expression.push_str(r"[ \t]*(?:(?i:GMT)(?:[+-](?:[01]?[0-9]|2[0-3]):[0-5][0-9])?|[+-](?:[01][0-9]|2[0-3])[0-5][0-9]|");
          Self::append_names(
            &mut expression,
            include_str!("date_recognizer_zones.txt").trim_end(),
          );
          expression.push(')');
          continue;
        },
        // One, two or three X letters select hours alone, hours and minutes, or hours and minutes
        // with a colon. All three forms accept UTC as `Z`.
        'X' if width <= 3 => {
          expression.push_str(
            [
              r"(?:Z|[+-](?:[01][0-9]|2[0-3]))",
              r"(?:Z|[+-](?:[01][0-9]|2[0-3])[0-5][0-9])",
              r"(?:Z|[+-](?:[01][0-9]|2[0-3]):[0-5][0-9])",
            ][width - 1],
          );
          continue;
        },
        'y' | 'Y' | 'M' | 'L' | 'w' | 'W' | 'D' | 'd' | 'F' | 'u' | 'H' | 'k' | 'K' | 'h' | 'm'
        | 's' | 'S' => None,
        _ => {
          return Err(LuceneError::illegal_argument(format!(
            "Illegal pattern character '{c}'"
          )));
        },
      };
      expression.push_str(r"[ \t]*");
      if let Some(names) = names {
        Self::append_names(&mut expression, names);
      } else {
        expression.push_str(r"-?[\p{Nd}&&\u0000-\uFFFF]");
        // An adjacent pattern letter fixes the width of this numeric field. Otherwise the field
        // can consume a run of decimal digits.
        if chars.peek().is_some_and(char::is_ascii_alphabetic) {
          expression.push_str(&format!("{{{width}}}"))
        } else {
          expression.push('+')
        }
      }
    }
    if quoted {
      return Err(LuceneError::illegal_argument("Unterminated quote"));
    }
    if pattern.is_empty() {
      // Contradictory boundary assertions prevent an empty pattern from accepting every term.
      expression.push_str(r"\b\B")
    }
    Regex::new(&expression).map_err(|e| LuceneError::illegal_argument(e.to_string()))
  }
  fn append_names(expression: &mut String, names: &str) {
    expression.push_str("(?i:");
    for (i, name) in names.split('|').enumerate() {
      if i > 0 {
        expression.push('|');
      }
      expression.push_str(&regex::escape(name));
    }
    expression.push(')');
  }
}
impl TokenFilterFactory for DateRecognizerFilterFactory {
  type Stream<T: TokenStream> = DateRecognizerFilter<T>;
  type Normalized<T: TokenStream> = T;
  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    DateRecognizerFilter::with_date_format(input, self.date_format.clone())
  }
  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}
