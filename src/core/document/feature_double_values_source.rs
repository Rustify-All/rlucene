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
use crate::core::document::feature_field::FeatureField;
use crate::core::index::BytesRef;
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::postings_enum::{FREQS, PostingsEnum};
use crate::core::index::terms::{Terms, TermsPosting, get_terms};
use crate::core::index::terms_enum::TermsEnum;
use crate::core::search::double_values::DoubleValues;
use crate::core::search::double_values_source::DoubleValuesSource;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::Result;
use std::fmt::{self, Display};

/// Reads a [`FeatureField`] from its term frequencies without using scores.
/// A leaf without the term yields `None`. Within a leaf, request documents
/// in nondecreasing order and check `advance_exact` before reading a value.
/// The decoded `f32` is widened to `f64`.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct FeatureDoubleValuesSource {
  feature_name: BytesRef<Vec<u8>>,
  field: String,
}

impl FeatureDoubleValuesSource {
  /// Creates a value source for the named feature in the given field.
  pub(crate) fn new<F: Into<String>, N: AsRef<str>>(field: F, feature_name: N) -> Self {
    Self {
      field: field.into(),
      feature_name: BytesRef::from_string(feature_name.as_ref()),
    }
  }
}

impl<IRC: IndexReaderContext> SegmentCacheable<IRC> for FeatureDoubleValuesSource {
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(true)
  }
}

impl DoubleValuesSource for FeatureDoubleValuesSource {
  type Values<LR: LeafReader> = Option<FeatureDoubleValues<TermsPosting<LR::Terms>>>;

  fn get_values<LR: LeafReader>(
    &self,
    ctx: &LeafReaderContext<LR>,
    _scores: Option<&mut dyn DoubleValues>,
  ) -> Result<Self::Values<LR>> {
    let terms = get_terms(ctx.reader(), &self.field)?;
    let mut terms_enum = terms.iterator()?;
    if terms_enum.seek_exact(&self.feature_name)? {
      let current_reader_postings_values =
        terms_enum.postings_with_flags(None, i32::from(FREQS))?;
      Ok(Some(FeatureDoubleValues {
        current_reader_postings_values,
      }))
    } else {
      Ok(None)
    }
  }

  fn needs_scores(&self) -> bool {
    false
  }

  type Rewritten = Self;

  fn rewrite<IRC: IndexReaderContext, SIM: Similarity>(
    &self,
    _reader: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self> {
    Ok(self.clone())
  }
}

impl Display for FeatureDoubleValuesSource {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let name = std::str::from_utf8(self.feature_name.as_byte_slice()).map_err(|_| fmt::Error)?;
    write!(f, "FeatureDoubleValuesSource({}, {name})", self.field)
  }
}

pub struct FeatureDoubleValues<P> {
  current_reader_postings_values: P,
}

impl<P: PostingsEnum> DoubleValues for FeatureDoubleValues<P> {
  fn double_value(&mut self, _scores: Option<&mut dyn DoubleValues>) -> Result<f64> {
    let freq = self.current_reader_postings_values.freq()?;
    Ok(f64::from(FeatureField::decode_feature_value(freq as f32)))
  }

  fn advance_exact(&mut self, doc: i32) -> Result<bool> {
    let current = self.current_reader_postings_values.doc_id();
    Ok(
      doc >= current
        && (current == doc || self.current_reader_postings_values.advance(doc)? == doc),
    )
  }
}
