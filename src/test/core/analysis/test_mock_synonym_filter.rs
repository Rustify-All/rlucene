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
//! Tests for the mock synonym filter.

use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_analyzes_to4;
use crate::test_framework::core::analysis::mock_synonym_analyzer::MockSynonymAnalyzer;
use crate::test_framework::core::util::lucene_test_case::random;

/// Checks the mock synonym filter's output.
#[test]
fn test_mock_synonym_filter() -> Result<()> {
  let mut random = random();
  let analyzer = MockSynonymAnalyzer::new(&mut random);

  assert_analyzes_to4(
    &mut random,
    &analyzer,
    "dogs",
    &["dogs", "dog"],
    Some(&[0, 0]), // start offset
    Some(&[4, 4]), // end offset
    Some(&["word", "SYNONYM"]),
    Some(&[1, 0]), // position increment
    Some(&[1, 1]), // position length
    true,          // check that offsets are correct
  )?;

  assert_analyzes_to4(
    &mut random,
    &analyzer,
    "small dogs",
    &["small", "dogs", "dog"],
    Some(&[0, 6, 6]),   // start offset
    Some(&[5, 10, 10]), // end offset
    Some(&["word", "word", "SYNONYM"]),
    Some(&[1, 1, 0]), // position increment
    Some(&[1, 1, 1]), // position length
    true,             // check that offsets are correct
  )?;

  assert_analyzes_to4(
    &mut random,
    &analyzer,
    "dogs running",
    &["dogs", "dog", "running"],
    Some(&[0, 0, 5]),  // start offset
    Some(&[4, 4, 12]), // end offset
    Some(&["word", "SYNONYM", "word"]),
    Some(&[1, 0, 1]), // position increment
    Some(&[1, 1, 1]), // position length
    true,             // check that offsets are correct
  )?;

  assert_analyzes_to4(
    &mut random,
    &analyzer,
    "small dogs running",
    &["small", "dogs", "dog", "running"],
    Some(&[0, 6, 6, 11]),   // start offset
    Some(&[5, 10, 10, 18]), // end offset
    Some(&["word", "word", "SYNONYM", "word"]),
    Some(&[1, 1, 0, 1]), // position increment
    Some(&[1, 1, 1, 1]), // position length
    true,                // check that offsets are correct
  )?;

  assert_analyzes_to4(
    &mut random,
    &analyzer,
    "guinea",
    &["guinea"],
    Some(&[0]), // start offset
    Some(&[6]), // end offset
    Some(&["word"]),
    Some(&[1]), // position increment
    Some(&[1]), // position length
    true,       // check that offsets are correct
  )?;

  assert_analyzes_to4(
    &mut random,
    &analyzer,
    "pig",
    &["pig"],
    Some(&[0]), // start offset
    Some(&[3]), // end offset
    Some(&["word"]),
    Some(&[1]), // position increment
    Some(&[1]), // position length
    true,       // check that offsets are correct
  )?;

  assert_analyzes_to4(
    &mut random,
    &analyzer,
    "guinea pig",
    &["guinea", "cavy", "pig"],
    Some(&[0, 0, 7]),   // start offset
    Some(&[6, 10, 10]), // end offset
    Some(&["word", "SYNONYM", "word"]),
    Some(&[1, 0, 1]), // position increment
    Some(&[1, 2, 1]), // position length
    true,             // check that offsets are correct
  )?;

  assert_analyzes_to4(
    &mut random,
    &analyzer,
    "guinea dogs",
    &["guinea", "dogs", "dog"],
    Some(&[0, 7, 7]),   // start offset
    Some(&[6, 11, 11]), // end offset
    Some(&["word", "word", "SYNONYM"]),
    Some(&[1, 1, 0]), // position increment
    Some(&[1, 1, 1]), // position length
    true,             // check that offsets are correct
  )?;

  assert_analyzes_to4(
    &mut random,
    &analyzer,
    "dogs guinea",
    &["dogs", "dog", "guinea"],
    Some(&[0, 0, 5]),  // start offset
    Some(&[4, 4, 11]), // end offset
    Some(&["word", "SYNONYM", "word"]),
    Some(&[1, 0, 1]), // position increment
    Some(&[1, 1, 1]), // position length
    true,             // check that offsets are correct
  )?;

  assert_analyzes_to4(
    &mut random,
    &analyzer,
    "dogs guinea pig",
    &["dogs", "dog", "guinea", "cavy", "pig"],
    Some(&[0, 0, 5, 5, 12]),   // start offset
    Some(&[4, 4, 11, 15, 15]), // end offset
    Some(&["word", "SYNONYM", "word", "SYNONYM", "word"]),
    Some(&[1, 0, 1, 0, 1]), // position increment
    Some(&[1, 1, 1, 2, 1]), // position length
    true,                   // check that offsets are correct
  )?;

  assert_analyzes_to4(
    &mut random,
    &analyzer,
    "guinea pig dogs",
    &["guinea", "cavy", "pig", "dogs", "dog"],
    Some(&[0, 0, 7, 11, 11]),   // start offset
    Some(&[6, 10, 10, 15, 15]), // end offset
    Some(&["word", "SYNONYM", "word", "word", "SYNONYM"]),
    Some(&[1, 0, 1, 1, 0]), // position increment
    Some(&[1, 2, 1, 1, 1]), // position length
    true,                   // check that offsets are correct
  )?;

  assert_analyzes_to4(
    &mut random,
    &analyzer,
    "small dogs and guinea pig running",
    &[
      "small", "dogs", "dog", "and", "guinea", "cavy", "pig", "running",
    ],
    Some(&[0, 6, 6, 11, 15, 15, 22, 26]),   // start offset
    Some(&[5, 10, 10, 14, 21, 25, 25, 33]), // end offset
    Some(&[
      "word", "word", "SYNONYM", "word", "word", "SYNONYM", "word", "word",
    ]),
    Some(&[1, 1, 0, 1, 1, 0, 1, 1]), // position increment
    Some(&[1, 1, 1, 1, 1, 2, 1, 1]), // position length
    true,                            // check that offsets are correct
  )?;

  assert_analyzes_to4(
    &mut random,
    &analyzer,
    "small guinea pig and dogs running",
    &[
      "small", "guinea", "cavy", "pig", "and", "dogs", "dog", "running",
    ],
    Some(&[0, 6, 6, 13, 17, 21, 21, 26]),   // start offset
    Some(&[5, 12, 16, 16, 20, 25, 25, 33]), // end offset
    Some(&[
      "word", "word", "SYNONYM", "word", "word", "word", "SYNONYM", "word",
    ]),
    Some(&[1, 1, 0, 1, 1, 1, 0, 1]), // position increment
    Some(&[1, 1, 2, 1, 1, 1, 1, 1]), // position length
    true,                            // check that offsets are correct
  )?;
  Ok(())
}
