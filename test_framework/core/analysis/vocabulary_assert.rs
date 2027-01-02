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
use crate::core::analysis::analyzer::Analyzer;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::check_one_term;
use crate::test_framework::core::util::lucene_test_case::random;
use std::io::{BufRead, BufReader, Cursor};
use zip::ZipArchive;

/// Compares an analyzer with a reference stemming vocabulary.
pub struct VocabularyAssert;
impl VocabularyAssert {
  /// Reads a word and its expected result from corresponding UTF-8 lines. Each input must produce
  /// exactly one term. A missing output line fails the test.
  pub fn assert_vocabulary<A: Analyzer, V: BufRead, O: BufRead>(
    a: &A,
    voc: V,
    out: O,
  ) -> Result<()> {
    let mut rng = random();
    let mut output_reader = out.lines();
    for word in voc.lines() {
      let input_word = word?;
      let expected_word = output_reader.next().expect("missing vocabulary output")?;
      check_one_term(&mut rng, a, &input_word, &expected_word)?;
    }
    Ok(())
  }

  /// Opens the named input and expected-output entries in a ZIP archive and checks them in
  /// lockstep without extracting files to disk.
  pub fn assert_vocabulary_zip<A: Analyzer>(
    a: &A,
    zip_file: &[u8],
    voc: &str,
    out: &str,
  ) -> Result<()> {
    let mut archive = ZipArchive::new(Cursor::new(zip_file)).map_err(std::io::Error::from)?;
    // Independent cursors share the archive bytes and directory while both entries stream.
    let mut outputs = archive.clone();
    let input = archive.by_name(voc).map_err(std::io::Error::from)?;
    let output = outputs.by_name(out).map_err(std::io::Error::from)?;
    Self::assert_vocabulary(a, BufReader::new(input), BufReader::new(output))
  }
}
