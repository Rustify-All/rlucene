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
use crate::core::codecs::Codecs;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::codecs::asserting_codec::AssertingCodec;
use crate::test_framework::core::index::base_index_file_format_test_case::BaseIndexFileFormatTestCase;
use crate::test_framework::core::index::base_norms_format_test_case::BaseNormsFormatTestCase;
use crate::test_framework::core::util::lucene_test_case::random;
use rand::Rng;
use rand::prelude::StdRng;

/// Runs the shared norms format tests through `AssertingCodec`.
#[allow(dead_code)] // Retain the Lucene test name on the Rust fixture.
struct TestAssertingNormsFormat {
  codec: AssertingCodec,
}

impl TestAssertingNormsFormat {
  fn new() -> Self {
    Self {
      codec: AssertingCodec::new(),
    }
  }
}

impl BaseIndexFileFormatTestCase for TestAssertingNormsFormat {
  type Defaults = crate::test_framework::core::index::base_norms_format_test_case::BaseNormsFormatTestCaseDefaults;

  fn get_codec(&self) -> Result<Codecs> {
    Ok(self.codec.clone().into())
  }
}

impl BaseNormsFormatTestCase for TestAssertingNormsFormat {}

fn run_case<F>(f: F) -> Result<()>
where
  F: FnOnce(&TestAssertingNormsFormat, &mut StdRng) -> Result<()>,
{
  let mut random = random();
  let case = TestAssertingNormsFormat::new();
  let codec_guard = case.set_up()?;
  let result = f(&case, &mut random);
  case.tear_down(codec_guard);
  result
}

mod base_norms_format_test_case_tests {
  use crate::core::util::error::lucene_error::Result;
  use crate::test::core::codecs::asserting::test_asserting_norms_format::run_case;
  use crate::test_framework::core::index::base_norms_format_test_case::BaseNormsFormatTestCase;

  #[test]
  fn test_byte_range() -> Result<()> {
    run_case(|case, random| case.test_byte_range(random))
  }

  #[test]
  fn test_sparse_byte_range() -> Result<()> {
    run_case(|case, random| case.test_sparse_byte_range(random))
  }

  #[test]
  fn test_short_range() -> Result<()> {
    run_case(|case, random| case.test_short_range(random))
  }

  #[test]
  fn test_sparse_short_range() -> Result<()> {
    run_case(|case, random| case.test_sparse_short_range(random))
  }

  #[test]
  fn test_long_range() -> Result<()> {
    run_case(|case, random| case.test_long_range(random))
  }

  #[test]
  fn test_sparse_long_range() -> Result<()> {
    run_case(|case, random| case.test_sparse_long_range(random))
  }

  #[test]
  fn test_full_long_range() -> Result<()> {
    run_case(|case, random| case.test_full_long_range(random))
  }

  #[test]
  fn test_sparse_full_long_range() -> Result<()> {
    run_case(|case, random| case.test_sparse_full_long_range(random))
  }

  #[test]
  fn test_few_values() -> Result<()> {
    run_case(|case, random| case.test_few_values(random))
  }

  #[test]
  fn test_few_sparse_values() -> Result<()> {
    run_case(|case, random| case.test_few_sparse_values(random))
  }

  #[test]
  fn test_few_large_values() -> Result<()> {
    run_case(|case, random| case.test_few_large_values(random))
  }

  #[test]
  fn test_few_sparse_large_values() -> Result<()> {
    run_case(|case, random| case.test_few_sparse_large_values(random))
  }

  #[test]
  fn test_all_zeros() -> Result<()> {
    run_case(|case, random| case.test_all_zeros(random))
  }

  #[test]
  fn test_sparse_all_zeros() -> Result<()> {
    run_case(|case, random| case.test_sparse_all_zeros(random))
  }

  #[test]
  fn test_most_zeros() -> Result<()> {
    run_case(|case, random| case.test_most_zeros(random))
  }

  #[test]
  fn test_outliers() -> Result<()> {
    run_case(|case, random| case.test_outliers(random))
  }

  #[test]
  fn test_sparse_outliers() -> Result<()> {
    run_case(|case, random| case.test_sparse_outliers(random))
  }

  #[test]
  fn test_outliers2() -> Result<()> {
    run_case(|case, random| case.test_outliers2(random))
  }

  #[test]
  fn test_sparse_outliers2() -> Result<()> {
    run_case(|case, random| case.test_sparse_outliers2(random))
  }

  #[test]
  fn test_n_common() -> Result<()> {
    run_case(|case, random| case.test_n_common(random))
  }

  #[test]
  fn test_sparse_n_common() -> Result<()> {
    run_case(|case, random| case.test_sparse_n_common(random))
  }

  #[cfg(feature = "nightly")]
  #[test]
  #[ignore = "nightly"]
  fn test_n_common_big() -> Result<()> {
    run_case(|case, random| case.test_n_common_big(random))
  }

  #[cfg(feature = "nightly")]
  #[test]
  #[ignore = "nightly"]
  fn test_sparse_n_common_big() -> Result<()> {
    run_case(|case, random| case.test_sparse_n_common_big(random))
  }

  #[test]
  #[ignore = "MockRandom postings randomizes content on the fly"]
  fn test_merge_stability() -> Result<()> {
    // MockRandom generates postings on demand, so the shared merge stability check is skipped.
    Ok(())
  }

  #[test]
  fn test_undead_norms() -> Result<()> {
    run_case(|case, random| case.test_undead_norms(random))
  }

  #[test]
  fn test_threads() -> Result<()> {
    run_case(|case, random| case.test_threads(random))
  }

  #[test]
  fn test_independant_iterators() -> Result<()> {
    run_case(|case, random| case.test_independant_iterators(random))
  }

  #[test]
  fn test_independant_sparse_iterators() -> Result<()> {
    run_case(|case, random| case.test_independant_sparse_iterators(random))
  }
}

mod base_index_file_format_test_case_test {
  use super::run_case;
  use crate::core::util::error::lucene_error::Result;
  use crate::test_framework::core::index::base_index_file_format_test_case::BaseIndexFileFormatTestCase;

  #[test]
  fn test_multi_close() -> Result<()> {
    run_case(|case, random| case.test_multi_close(random))
  }

  #[test]
  fn test_random_exceptions() -> Result<()> {
    run_case(|case, random| case.test_random_exceptions(random))
  }

  #[test]
  fn test_check_integrity_reads_all_bytes() -> Result<()> {
    run_case(|case, random| case.test_check_integrity_reads_all_bytes(random))
  }
}
