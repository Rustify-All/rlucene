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
use crate::core::util::attribute::Attribute;

/// Internal [`Attribute`] for the boost of the current term. The
/// [`TermsEnum`](crate::core::index::terms_enum::TermsEnum) returned by
/// [`MultiTermQuery::get_terms_enum`](crate::core::search::multi_term_query::MultiTermQuery::get_terms_enum)
/// supplies the attribute and updates it as terms are returned. The rewrite reads each
/// boost through the cursor for
/// [`SCORING_BOOLEAN_REWRITE`](crate::core::search::multi_term_query::SCORING_BOOLEAN_REWRITE)
/// or a top-terms rewrite. For example,
/// [`FuzzyQuery`](crate::core::search::fuzzy_query::FuzzyQuery) uses edit distance to
/// assign different boosts to matching terms.
pub trait BoostAttribute: Attribute {
  #[cfg(any(test, debug_assertions))]
  const ATTRIBUTE_NAME: &'static str = NAME;

  /// Sets the boost in this attribute.
  fn set_boost(&mut self, boost: f32);

  /// Retrieves the boost, default is `1.0`.
  fn get_boost(&self) -> f32;
}
/// Default term boost used when the cursor supplies no boost.
pub(crate) const DEFAULT_BOOST: f32 = 1.0;

pub const NAME: &str = "BoostAttribute";
