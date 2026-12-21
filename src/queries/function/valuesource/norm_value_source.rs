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
use crate::core::index::BytesRef;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::numeric_doc_values::NumericDocValues;
use crate::core::search::collection_statistics::CollectionStatistics;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::{SimScorer, Similarity};
use crate::core::search::similarities_impl::tf_idf_similarity::{TFIDFScorer, TFIDFSimilarity};
use crate::core::search::term_statistics::TermStatistics;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::number::format_java_float;
use crate::queries::function::docvalues::float_doc_values::FloatDocValues;
use crate::queries::function::function_values::{FloatRange, FunctionValues, ValueFiller};
use crate::queries::function::value_source::ValueSource;
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use std::fmt::{self, Display};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Returns the decoded norm for every document.
///
/// The configured similarity for the field must be a [`TFIDFSimilarity`].
/// The TF contribution must be 1 when freq is 1, and the IDF contribution
/// must be 1 when docFreq and docCount are both 1.
#[derive(Clone)]
pub struct NormValueSource {
  field: Arc<str>,
  similarity: Option<TFIDFSimilarity>,
}

impl NormValueSource {
  pub fn new<F: Into<Arc<str>>>(field: F) -> Self {
    Self {
      field: field.into(),
      similarity: None,
    }
  }

  pub fn name(&self) -> &'static str {
    "norm"
  }
}

impl ValueSource for NormValueSource {
  type Values<LR: LeafReader> = NormValues<LR::NormNumericDocValues>;

  fn description(&self) -> String {
    format!("{}({})", self.name(), self.field)
  }

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &mut self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<()> {
    // The weight's copy of the source holds the similarity in place of Java's searcher context.
    self.similarity = searcher.get_similarity().as_tfidf(&self.field);
    Ok(())
  }

  fn get_values<LR: LeafReader>(
    &self,
    reader_context: &LeafReaderContext<LR>,
  ) -> Result<Self::Values<LR>> {
    let similarity = self.similarity.as_ref().ok_or_else(|| {
      LuceneError::unsupported_operation("requires a TFIDFSimilarity (such as ClassicSimilarity)")
    })?;
    // This only works if tf(1) and idf(1, 1) both contribute 1.
    let sim_scorer = similarity.scorer(
      1.0,
      &CollectionStatistics::new(self.field.as_ref(), 1, 1, 1, 1)?,
      &[TermStatistics::new(BytesRef::from_string("bogus"), 1, 1)?],
    )?;
    let norms = reader_context.reader().get_norm_values(&self.field)?;

    Ok(NormValues {
      sim_scorer,
      norms,
      last_doc_id: -1,
      description: self.description(),
    })
  }
}

/// The [`FloatDocValues`] returned by [`NormValueSource::get_values`].
pub struct NormValues<N> {
  sim_scorer: TFIDFScorer,
  norms: Option<N>,
  last_doc_id: i32,
  description: String,
}

impl<N: NumericDocValues> FloatDocValues for NormValues<N> {
  fn float_val(values: &mut Self, doc_id: i32) -> Result<f32> {
    assert!(
      doc_id >= values.last_doc_id,
      "docs out of order: lastDocID={} docID={doc_id}",
      values.last_doc_id
    );
    values.last_doc_id = doc_id;
    let mut norm = 1;
    if let Some(norms) = &mut values.norms
      && norms.advance_exact(doc_id)?
    {
      norm = norms.long_value()?;
    }
    Ok(values.sim_scorer.score(1.0, norm))
  }
}

impl<N: NumericDocValues> FunctionValues for NormValues<N> {
  type Object = f32;
  type RangeScorer = ValueSourceScorer<Self, FloatRange>;

  fn byte_val(&mut self, doc: i32) -> Result<i8> {
    Ok(self.float_val(doc)? as i32 as i8)
  }

  fn short_val(&mut self, doc: i32) -> Result<i16> {
    Ok(self.float_val(doc)? as i32 as i16)
  }

  fn float_val(&mut self, doc: i32) -> Result<f32> {
    FloatDocValues::float_val(self, doc)
  }

  fn int_val(&mut self, doc: i32) -> Result<i32> {
    Ok(self.float_val(doc)? as i32)
  }

  fn long_val(&mut self, doc: i32) -> Result<i64> {
    Ok(self.float_val(doc)? as i64)
  }

  fn bool_val(&mut self, doc: i32) -> Result<bool> {
    Ok(self.float_val(doc)? != 0.0)
  }

  fn double_val(&mut self, doc: i32) -> Result<f64> {
    Ok(self.float_val(doc)? as f64)
  }

  fn str_val(&mut self, doc: i32) -> Result<Option<String>> {
    Ok(Some(format_java_float(self.float_val(doc)?)))
  }

  fn object_val(&mut self, doc: i32) -> Result<Option<f32>> {
    if self.exists(doc)? {
      Ok(Some(self.float_val(doc)?))
    } else {
      Ok(None)
    }
  }

  fn to_string(&mut self, doc: i32) -> Result<String> {
    let val = self.str_val(doc)?;
    Ok(format!(
      "{}={}",
      self.description,
      val.as_deref().unwrap_or("null")
    ))
  }

  fn get_range_scorer<LR: LeafReader>(
    self,
    reader_context: &LeafReaderContext<LR>,
    lower_val: Option<&str>,
    upper_val: Option<&str>,
    include_lower: bool,
    include_upper: bool,
  ) -> Result<Self::RangeScorer> {
    FloatRange::get_range_scorer(
      self,
      reader_context,
      lower_val,
      upper_val,
      include_lower,
      include_upper,
    )
  }

  fn get_value_filler(&mut self) -> impl ValueFiller {
    FloatDocValues::get_value_filler(self)
  }
}

impl PartialEq for NormValueSource {
  fn eq(&self, other: &Self) -> bool {
    self.field == other.field
  }
}

impl Eq for NormValueSource {}

impl Hash for NormValueSource {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.field.hash(state)
  }
}

impl fmt::Debug for NormValueSource {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    Display::fmt(self, f)
  }
}

impl Display for NormValueSource {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}
