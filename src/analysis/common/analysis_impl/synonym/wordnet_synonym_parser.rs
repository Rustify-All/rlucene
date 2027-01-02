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
use super::synonym_map::{Builder, Parser, SynonymMap, read_lines, rule_error};
use crate::core::analysis::analyzer::Analyzer;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::io::Read;

/// Reads WordNet Prolog synonym sets grouped by their nine-digit identifiers.
pub struct WordnetSynonymParser<'a, A: ?Sized> {
  builder: Builder,
  analyzer: &'a A,
  expand: bool,
}
impl<'a, A: Analyzer + ?Sized> WordnetSynonymParser<'a, A> {
  pub fn new(dedup: bool, expand: bool, analyzer: &'a A) -> Result<Self> {
    Ok(Self {
      builder: Builder::with_dedup(dedup)?,
      analyzer,
      expand,
    })
  }
}
impl<A: Analyzer + ?Sized> Parser for WordnetSynonymParser<'_, A> {
  type Analysis = A;
  fn analyzer(&self) -> &A {
    self.analyzer
  }
  fn parse<R: Read>(&mut self, input: R) -> Result<()> {
    let mut last_syn_set_id = None;
    let mut synset = Vec::with_capacity(8);
    let mut synset_size = 0;
    let number = read_lines(input, |line| {
      // WordNet identifiers occupy the fixed substring [2, 11).
      let mut id = [0u16; 9];
      let mut units = line.encode_utf16().skip(2);
      for unit in &mut id {
        *unit = units
          .next()
          .ok_or_else(|| LuceneError::array_index_out_of_bounds("missing WordNet synset ID"))?;
      }
      if last_syn_set_id != Some(id) {
        self.add_internal(&synset[..synset_size])?;
        synset_size = 0;
      }
      // Reuse the storage of each term across synsets.
      if synset_size == synset.len() {
        synset.push(String::new());
      }
      self.parse_synonym(line, &mut synset[synset_size])?;
      synset_size += 1;
      last_syn_set_id = Some(id);
      Ok(())
    })?;
    self
      .add_internal(&synset[..synset_size])
      .map_err(|e| rule_error(number, e))
  }
  fn build(self) -> Result<SynonymMap> {
    self.builder.build()
  }
}
impl<A: Analyzer + ?Sized> WordnetSynonymParser<'_, A> {
  fn parse_synonym<'a>(&self, line: &str, reuse: &'a mut String) -> Result<&'a str> {
    let start = line.find('\'').map_or(0, |i| i + 1);
    let end = line.rfind('\'').unwrap_or(0);
    let text = line
      .get(start..end)
      .filter(|_| end > 0)
      .ok_or_else(|| LuceneError::array_index_out_of_bounds("missing WordNet synonym quotes"))?;
    if text.contains("''") {
      self.analyze(&text.replace("''", "'"), reuse)
    } else {
      self.analyze(text, reuse)
    }
  }
  fn add_internal(&mut self, synset: &[String]) -> Result<()> {
    if synset.len() <= 1 {
      return Ok(());
    }
    if self.expand {
      for (i, input) in synset.iter().enumerate() {
        for (j, output) in synset.iter().enumerate() {
          if i != j {
            self.builder.add(input, output, true)?;
          }
        }
      }
    } else {
      for input in synset {
        self.builder.add(input, &synset[0], false)?;
      }
    }
    Ok(())
  }
}
