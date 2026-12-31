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
use crate::core::util::error::lucene_error::Result;
use crate::facet::{DimConfig, DrillDownTermsIndexing, FacetsConfig};
use crate::test_framework::core::util::lucene_test_case::{at_least, random};
use crate::test_framework::core::util::test_util::TestUtil;

#[allow(dead_code)]
struct TestFacetsConfig;

#[test]
fn test_path_to_string_and_back() -> Result<()> {
  let mut random = random();
  let iters = at_least(&mut random, 1000);
  for _ in 0..iters {
    let num_parts = TestUtil::next_int(&mut random, 1, 6);
    let mut parts = Vec::with_capacity(num_parts as usize);
    for _ in 0..num_parts {
      let s = loop {
        let s = TestUtil::random_unicode_string(&mut random);
        if !s.is_empty() {
          break s;
        }
      };
      parts.push(s);
    }
    let s = FacetsConfig::path_to_string(&parts)?;
    let parts2 = FacetsConfig::string_to_path(&s);
    assert_eq!(parts, parts2);
  }
  Ok(())
}

// LUCENE-5367 builds the facet document once and adds it to the index twice. Both additions used
// to fail. This placeholder awaits the taxonomy indexing path.
#[test]
#[ignore = "Requires FacetsConfig::build, directory taxonomy and taxonomy facet counts"]
fn test_add_same_doc_twice() {}

#[test]
fn test_is_dim_configured() {
  let mut config = FacetsConfig::new();
  config.set_index_field_name("configured1", "name");
  config.set_multi_valued("configured2", true);
  config.set_require_dim_count("configured3", true);
  config.set_hierarchical("configured4", true);
  config.set_drill_down_terms_indexing("configured5", DrillDownTermsIndexing::All);

  assert!(config.is_dim_configured("configured1"));
  assert!(config.is_dim_configured("configured2"));
  assert!(config.is_dim_configured("configured3"));
  assert!(config.is_dim_configured("configured4"));
  assert!(config.is_dim_configured("configured5"));

  assert!(!config.is_dim_configured("unconfigured"));
}

/// LUCENE-5479. An unconfigured dimension must inherit the custom default.
#[test]
fn test_custom_default() {
  let config = FacetsConfig::with_default_dim_config(DimConfig {
    hierarchical: true,
    ..DimConfig::default()
  });

  assert!(config.get_dim_config("foobar").hierarchical);
}
