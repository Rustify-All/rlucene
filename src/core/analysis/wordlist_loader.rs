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
use super::char_array_set::CharArraySet;
use super::reader::Reader;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::io_utils::IOUtils;
use std::io::{BufRead, BufReader, Read};

/// Reads word lists, Snowball stop words and line-based factory resources.
pub struct WordlistLoader;

impl WordlistLoader {
  /// Reads one word per line into a case-sensitive set and closes the reader. Trims leading and
  /// trailing characters through U+0020, skips blank lines and treats comment markers as literal
  /// text.
  pub fn get_word_set<R: Reader>(reader: &mut R) -> Result<CharArraySet> {
    let mut result = CharArraySet::new(false);
    let mut word = String::new();
    let mut buf = ['\0'; 4096];
    let read = (|| -> Result<()> {
      loop {
        let n = reader.read_buf(&mut buf)?;
        if n == -1 {
          // Keep the final word even if the input has no trailing line break.
          Self::add_word(&word, &mut result);
          break;
        }
        for &ch in &buf[..n as usize] {
          if ch == '\n' || ch == '\r' {
            Self::add_word(&word, &mut result);
            word.clear();
          } else {
            word.push(ch);
          }
        }
      }
      Ok(())
    })();
    IOUtils::use_or_suppress_result(read, reader.close())?;
    Ok(result)
  }

  fn add_word(word: &str, result: &mut CharArraySet) {
    let word = word.trim_matches(|c| c <= ' ');
    if !word.is_empty() {
      result.add_str(word);
    }
  }

  /// Adds UTF-8 Snowball stop words to the supplied set. Each line may contain several words
  /// separated by ASCII whitespace. The first vertical bar starts a comment that extends to the
  /// end of the line.
  pub fn get_snowball_word_set<R: Read>(stream: R, result: &mut CharArraySet) -> Result<()> {
    Self::read_lines(stream, |line| {
      let line = line.split_once('|').map_or(line, |(words, _)| words);
      for word in line.split([' ', '\t', '\n', '\u{b}', '\u{c}', '\r']) {
        if !word.is_empty() {
          result.add_str(word);
        }
      }
    })
  }

  /// Reads trimmed, nonblank lines from a UTF-8 resource. Lines starting with `#` are skipped
  /// before trimming, so a space before `#` makes it part of the data.
  pub fn get_lines<R: Read>(stream: R) -> Result<Vec<String>> {
    let mut lines = Vec::new();
    Self::read_lines(stream, |mut word| {
      // Skip an initial byte order mark before testing for comments.
      if lines.is_empty() {
        word = word.strip_prefix('\u{feff}').unwrap_or(word);
      }
      // Recognize comments only at the start of the line.
      if word.starts_with('#') {
        return;
      }
      let word = word.trim_matches(|c| c <= ' ');
      // Discard lines that are empty after trimming.
      if !word.is_empty() {
        lines.push(word.to_owned());
      }
    })?;
    Ok(lines)
  }

  fn read_lines<R: Read, F: FnMut(&str)>(stream: R, mut visit: F) -> Result<()> {
    let mut input = BufReader::new(stream);
    let mut line = String::new();
    while input.read_line(&mut line)? != 0 {
      // BufferedReader also accepts an isolated carriage return.
      for part in line.trim_end_matches('\n').split('\r') {
        visit(part);
      }
      line.clear();
    }
    Ok(())
  }
}
