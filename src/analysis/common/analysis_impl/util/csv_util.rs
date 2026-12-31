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
use std::borrow::Cow;

/// CSV escaping and parsing for analysis dictionaries.
pub struct CSVUtil;

impl CSVUtil {
  const QUOTE: char = '"';
  const COMMA: char = ',';
  const ESCAPED_QUOTE: &'static str = "\"\"";

  /// Splits one CSV line on commas outside quotes. Returns no fields if the number of quotes is
  /// odd.
  pub fn parse(line: &str) -> Vec<String> {
    let mut inside_quote = false;
    let mut result = Vec::new();
    let mut start = 0;
    for (i, c) in line.char_indices() {
      if c == Self::QUOTE {
        inside_quote = !inside_quote;
      }
      if c == Self::COMMA && !inside_quote {
        result.push(Self::un_quote_un_escape(&line[start..i]));
        start = i + 1;
      }
    }
    // Lucene appends the last field without unquoting it.
    result.push(line[start..].to_owned());
    if inside_quote {
      return Vec::new();
    }
    result
  }

  fn un_quote_un_escape(original: &str) -> String {
    let mut result = original;
    if result.contains(Self::QUOTE) {
      // Unquote a nonempty field containing no inner quotes.
      if let Some(inner) = original
        .strip_prefix(Self::QUOTE)
        .and_then(|s| s.strip_suffix(Self::QUOTE))
        && !inner.is_empty()
        && !inner.contains(Self::QUOTE)
      {
        result = inner;
      }
      // Unescape each doubled quote after checking for enclosing quotes.
      if result.contains(Self::ESCAPED_QUOTE) {
        return result.replace(Self::ESCAPED_QUOTE, "\"");
      }
    }
    result.to_owned()
  }

  /// Doubles quotes and surrounds any value containing a comma with quotes.
  pub fn quote_escape(original: &str) -> Cow<'_, str> {
    let mut result = Cow::Borrowed(original);
    if result.contains(Self::QUOTE) {
      result = Cow::Owned(result.replace(Self::QUOTE, Self::ESCAPED_QUOTE));
    }
    if result.contains(Self::COMMA) {
      result = Cow::Owned(format!("\"{result}\""));
    }
    result
  }
}
