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
use super::synonym_map::{Builder, Parser, SynonymMap, read_lines};
use crate::core::analysis::analyzer::Analyzer;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use smallvec::SmallVec;
use std::borrow::Cow;
use std::io::Read;

/// Parses the Solr synonym format, including explicit mappings and
/// comma-separated equivalence groups.
pub struct SolrSynonymParser<'a, A: ?Sized> {
  builder: Builder,
  analyzer: &'a A,
  expand: bool,
}
impl<'a, A: Analyzer + ?Sized> SolrSynonymParser<'a, A> {
  pub fn new(dedup: bool, expand: bool, analyzer: &'a A) -> Result<Self> {
    Ok(Self {
      builder: Builder::with_dedup(dedup)?,
      analyzer,
      expand,
    })
  }
}
impl<A: Analyzer + ?Sized> Parser for SolrSynonymParser<'_, A> {
  type Analysis = A;
  fn analyzer(&self) -> &A {
    self.analyzer
  }
  fn parse<R: Read>(&mut self, input: R) -> Result<()> {
    read_lines(input, |line| self.add_internal(line))?;
    Ok(())
  }
  fn build(self) -> Result<SynonymMap> {
    self.builder.build()
  }
}
impl<A: Analyzer + ?Sized> SolrSynonymParser<'_, A> {
  fn add_internal(&mut self, line: &str) -> Result<()> {
    if line.is_empty() || line.starts_with('#') {
      return Ok(());
    }
    let sides = Self::split(line, "=>");
    if sides.len() > 1 {
      // Explicit mappings replace all inputs with all outputs.
      if sides.len() != 2 {
        return Err(LuceneError::illegal_argument(
          "more than one explicit mapping specified on the same line",
        ));
      }
      let inputs = self.analyze_phrases(sides[0])?;
      let outputs = self.analyze_phrases(sides[1])?;
      for input in &inputs {
        for output in &outputs {
          self.builder.add(input, output, false)?;
        }
      }
    } else {
      let inputs = self.analyze_phrases(line)?;
      if self.expand {
        for (i, input) in inputs.iter().enumerate() {
          for (j, output) in inputs.iter().enumerate() {
            if i != j {
              self.builder.add(input, output, true)?;
            }
          }
        }
      } else {
        for input in &inputs {
          self.builder.add(input, &inputs[0], false)?;
        }
      }
    }
    Ok(())
  }
  fn analyze_phrases(&self, side: &str) -> Result<SmallVec<String, 2>> {
    let parts = Self::split(side, ",");
    let mut phrases = SmallVec::with_capacity(parts.len());
    for part in parts {
      let mut phrase = String::new();
      self.analyze(Self::unescape(part).trim_matches(|c| c <= ' '), &mut phrase)?;
      phrases.push(phrase);
    }
    Ok(phrases)
  }
  fn split<'a>(s: &'a str, separator: &str) -> SmallVec<&'a str, 2> {
    // Both separators and the escape character are ASCII. The original
    // slices retain escapes until the last split has completed.
    let bytes = s.as_bytes();
    let mut list = SmallVec::new();
    let mut start = 0;
    let mut pos = 0;
    while pos < bytes.len() {
      if bytes[pos..].starts_with(separator.as_bytes()) {
        if pos > start {
          list.push(&s[start..pos]);
        }
        pos += separator.len();
        start = pos;
        continue;
      }
      if bytes[pos] == b'\\' && pos + 1 < bytes.len() {
        pos += 1;
      }
      pos += 1;
    }
    if start < s.len() {
      list.push(&s[start..]);
    }
    list
  }
  fn unescape(s: &str) -> Cow<'_, str> {
    if !s.contains('\\') {
      return Cow::Borrowed(s);
    }
    let mut sb = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
      if ch == '\\' {
        sb.push(chars.next().unwrap_or(ch));
      } else {
        sb.push(ch);
      }
    }
    Cow::Owned(sb)
  }
}
