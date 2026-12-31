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
use crate::core::util::error::lucene_error::{LuceneError, Result};
use fancy_regex::{Captures, Expander, Input, Match, Regex, RegexOptionsBuilder};
use std::sync::Arc;

/// Compiled pattern shared by analysis factories and streams. Uses fancy-regex
/// for look-around and backreferences. Offsets are bytes until the caller
/// converts a matched range to Lucene's UTF-16 offsets.
#[derive(Clone, Debug)]
pub struct Pattern(Arc<Regex>);

impl Pattern {
  /// Translates the supported Java character classes and quoted literals before compiling the
  /// expression.
  pub fn compile(expression: &str) -> Result<Self> {
    RegexOptionsBuilder::new()
      .build(java_pattern(expression))
      .map(|re| Self(Arc::new(re)))
      .map_err(|e| LuceneError::illegal_argument(e.to_string()))
  }

  /// Counts explicit capturing groups, excluding the whole match at index zero.
  pub fn group_count(&self) -> usize {
    self.0.captures_len() - 1
  }

  // Matcher.find accepts an empty match just after a nonempty one.
  // fancy-regex's iterators skip it, so advance the search position ourselves.
  fn next_position(text: &str, found: Match<'_>) -> usize {
    if found.start() == found.end() {
      text.advance_position(found.end())
    } else {
      found.end()
    }
  }

  pub(crate) fn find<'a>(&self, text: &'a str, from: &mut usize) -> Result<Option<Match<'a>>> {
    let found = self
      .0
      .find_from_pos(text, *from)
      .map_err(|e| LuceneError::illegal_state(e.to_string()))?;
    if let Some(m) = found {
      *from = Self::next_position(text, m);
    }
    Ok(found)
  }

  pub(crate) fn captures<'a>(
    &self,
    text: &'a str,
    from: &mut usize,
  ) -> Result<Option<(Match<'a>, Captures<'a, str>)>> {
    let Some(groups) = self
      .0
      .captures_from_pos(text, *from)
      .map_err(|e| LuceneError::illegal_state(e.to_string()))?
    else {
      return Ok(None);
    };
    let found = groups
      .get(0)
      .ok_or_else(|| LuceneError::illegal_state("Missing regex match"))?;
    *from = Self::next_position(text, found);
    Ok(Some((found, groups)))
  }

  // Replace the first or all matches. Return false and leave the output empty when there is no
  // match so the caller can keep the original term.
  pub(crate) fn replace(
    &self,
    text: &str,
    replacement: &str,
    all: bool,
    output: &mut String,
  ) -> Result<bool> {
    output.clear();
    let mut from = 0;
    let mut end = 0;
    let mut matched = false;
    while let Some((found, groups)) = self.captures(text, &mut from)? {
      output.push_str(&text[end..found.start()]);
      self.append_replacement(output, &groups, replacement)?;
      end = found.end();
      matched = true;
      if !all {
        break;
      }
    }
    if matched {
      output.push_str(&text[end..]);
    }
    Ok(matched)
  }

  // Matcher.appendReplacement parses escapes and references only on a match.
  // Java reads the longest valid group number: with one group, $12 means ${1}2.
  pub(crate) fn append_replacement(
    &self,
    output: &mut String,
    groups: &Captures<'_, str>,
    replacement: &str,
  ) -> Result<()> {
    let mut rest = replacement;
    while let Some(index) = rest.find(['\\', '$']) {
      output.push_str(&rest[..index]);
      let reference = &rest[index..];
      rest = &reference[1..];
      if reference.starts_with('\\') {
        let next = rest
          .chars()
          .next()
          .ok_or_else(|| LuceneError::illegal_argument("character to be escaped is missing"))?;
        output.push(next);
        rest = &rest[next.len_utf8()..];
        continue;
      }
      if let Some(named) = rest.strip_prefix('{') {
        let (name, tail) = named.split_once('}').ok_or_else(|| {
          LuceneError::illegal_argument("named capturing group is missing trailing '}'")
        })?;
        // name() returns None for both a missing group and an unmatched optional
        // group. Validate only this reference, not the rest of the Java template.
        let reference = &reference[..reference.len() - tail.len()];
        if let Some(value) = groups.name(name) {
          output.push_str(value.as_str());
        } else if name.starts_with(|c: char| c.is_ascii_digit())
          || Expander::default().check(reference, &self.0).is_err()
        {
          return Err(LuceneError::illegal_argument(format!(
            "No group with name {{{name}}}"
          )));
        }
        rest = tail;
        continue;
      }
      let Some(&first) = rest.as_bytes().first().filter(|b| b.is_ascii_digit()) else {
        return Err(LuceneError::illegal_argument("Illegal group reference"));
      };
      let mut group = usize::from(first - b'0');
      rest = &rest[1..];
      while let Some(&digit) = rest.as_bytes().first().filter(|b| b.is_ascii_digit()) {
        let next = group * 10 + usize::from(digit - b'0');
        if next >= groups.len() {
          break;
        }
        group = next;
        rest = &rest[1..];
      }
      if group >= groups.len() {
        return Err(LuceneError::illegal_argument(format!("No group {group}")));
      }
      if let Some(value) = groups.get(group) {
        output.push_str(value.as_str());
      }
    }
    output.push_str(rest);
    Ok(())
  }
}

// Translate Java's default ASCII predefined classes once at construction.
// Leave Unicode properties intact and respect escapes and quoted literals.
fn java_pattern(expression: &str) -> String {
  if !expression.contains(['\\', '.']) && !expression.contains("(?U)") {
    return expression.to_owned();
  }
  let mut output = String::with_capacity(expression.len());
  let mut chars = expression.chars();
  let mut unicode = false;
  let mut dot_all = false;
  let mut depth = 0usize;
  while let Some(ch) = chars.next() {
    if ch != '\\' {
      match ch {
        '(' if depth == 0 && chars.as_str().starts_with("?U)") => {
          unicode = true;
          chars = chars.as_str()[3..].chars();
          continue;
        },
        '(' if depth == 0 && chars.as_str().starts_with("?s)") => dot_all = true,
        '[' => depth += 1,
        ']' => depth = depth.saturating_sub(1),
        '.' if depth == 0 && !dot_all => {
          output.push_str(r"[^\n\r\u{85}\u{2028}\u{2029}]");
          continue;
        },
        _ => {},
      }
      output.push(ch);
      continue;
    }
    let Some(escaped) = chars.next() else {
      output.push('\\');
      break;
    };
    if !unicode
      && (escaped == 'p' || escaped == 'P')
      && let Some((property, tail)) = chars
        .as_str()
        .strip_prefix('{')
        .and_then(|s| s.split_once('}'))
      && [
        "Space", "Digit", "Alpha", "Lower", "Upper", "Alnum", "XDigit", "Punct", "Graph", "Print",
        "Blank", "Cntrl",
      ]
      .contains(&property)
    {
      output.push_str(if escaped == 'P' { "[[:^" } else { "[[:" });
      let start = output.len();
      output.push_str(property);
      output[start..].make_ascii_lowercase();
      output.push_str(":]]");
      chars = tail.chars();
      continue;
    }
    match escaped {
      'Q' => {
        let quoted = chars.as_str();
        let (literal, tail) = quoted.split_once(r"\E").unwrap_or((quoted, ""));
        if depth == 0 {
          output.push_str(&fancy_regex::escape(literal));
        } else {
          // Inside a character class, '-' and set operators must also be escaped.
          output.push_str(&regex::escape(literal));
        }
        chars = tail.chars();
      },
      'd' if !unicode => output.push_str("[0-9]"),
      'D' if !unicode => output.push_str("[^0-9]"),
      'w' if !unicode => output.push_str("[a-zA-Z_0-9]"),
      'W' if !unicode => output.push_str("[^a-zA-Z_0-9]"),
      's' if !unicode => output.push_str(r"[ \t\n\x0b\x0c\r]"),
      'S' if !unicode => output.push_str(r"[^ \t\n\x0b\x0c\r]"),
      'h' => output.push_str(r"[\t\p{Zs}\u{180e}]"),
      'H' => output.push_str(r"[^\t\p{Zs}\u{180e}]"),
      'v' => output.push_str(r"[\n\x0b\x0c\r\u{85}\u{2028}\u{2029}]"),
      'V' => output.push_str(r"[^\n\x0b\x0c\r\u{85}\u{2028}\u{2029}]"),
      _ => {
        output.push('\\');
        output.push(escaped);
      },
    }
  }
  output
}
