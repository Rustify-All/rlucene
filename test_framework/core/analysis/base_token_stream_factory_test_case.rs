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
//! Build analysis factories in tests from typed constructors and key-value pairs. For example,
//! use a character filter factory to strip HTML, pass its reader to a tokenizer, then add
//! lowercase and ASCII folding filters before checking the resulting terms.
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::tokenizer_factory::TokenizerFactory;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::resource_loader::ResourceLoader;
use crate::core::util::resource_loader_aware::ResourceLoaderAware;
use crate::core::util::version::{LATEST, Version};
use std::collections::HashMap;

#[allow(dead_code)] // for quick search
struct BaseTokenStreamFactoryTestCase;

fn analysis_factory<F, C>(
  constructor: C,
  match_version: Option<&Version>,
  keys_and_values: &[&str],
) -> Result<F>
where
  C: FnOnce(&mut HashMap<String, String>) -> Result<F>,
{
  let (pairs, remainder) = keys_and_values.as_chunks::<2>();
  if !remainder.is_empty() {
    return Err(LuceneError::illegal_argument("invalid keysAndValues map"));
  }
  let mut args = HashMap::new();
  for &[key, value] in pairs {
    let previous = args.insert(key.to_owned(), value.to_owned());
    assert!(previous.is_none(), "duplicate values for key: {key}");
  }
  if let Some(version) = match_version {
    let previous = args.insert("luceneMatchVersion".to_owned(), version.to_string());
    assert!(
      previous.is_none(),
      "duplicate values for key: luceneMatchVersion"
    );
  }
  // Propagate the constructor error directly so tests can check invalid parameters.
  constructor(&mut args)
}

/// Builds a character filter factory from alternating keys and values using the latest match
/// version.
pub fn char_filter_factory<F, C>(constructor: C, keys_and_values: &[&str]) -> Result<F>
where
  C: FnOnce(&mut HashMap<String, String>) -> Result<F>,
{
  analysis_factory(constructor, Some(&LATEST), keys_and_values)
}

/// Builds a tokenizer factory from alternating keys and values using the latest match version.
pub fn tokenizer_factory<F, C>(constructor: C, keys_and_values: &[&str]) -> Result<F>
where
  F: TokenizerFactory,
  C: FnOnce(&mut HashMap<String, String>) -> Result<F>,
{
  analysis_factory(constructor, Some(&LATEST), keys_and_values)
}

/// Builds a token filter factory from alternating keys and values using the latest match version.
pub fn token_filter_factory<
  F: TokenFilterFactory,
  C: FnOnce(&mut HashMap<String, String>) -> Result<F>,
>(
  constructor: C,
  keys_and_values: &[&str],
) -> Result<F> {
  analysis_factory(constructor, Some(&LATEST), keys_and_values)
}

/// Validates the arguments, then loads the token filter factory’s resources through the supplied
/// test loader. Some factories select a concrete stream type after loading their resources.
pub fn token_filter_factory_with_loader<
  F: ResourceLoaderAware,
  L: ResourceLoader + ?Sized,
  C: FnOnce(&mut HashMap<String, String>) -> Result<F>,
>(
  constructor: C,
  loader: &L,
  keys_and_values: &[&str],
) -> Result<F::Loaded> {
  analysis_factory(constructor, Some(&LATEST), keys_and_values)?.inform(loader)
}
