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
use super::term_freq_value_source::TermFreqValueSource;
use crate::core::index::BytesRef;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::postings_enum::PostingsEnum;
use crate::core::index::term::Term;
use crate::core::index::terms::{Terms, TermsEnum2Type, TermsPosting, get_terms};
use crate::core::index::terms_enum::TermsEnum;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::similarities_impl::tf_idf_similarity::TFIDFSimilarity;
use crate::core::util::error::UncheckedIOError;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::number::format_java_float;
use crate::queries::function::docvalues::float_doc_values::FloatDocValues;
use crate::queries::function::function_values::{FloatRange, FunctionValues, ValueFiller};
use crate::queries::function::value_source::ValueSource;
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use std::fmt::{self, Display};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Returns [`TFIDFSimilarity::tf`] for every document.
///
/// The similarity configured for the field must be a TFIDFSimilarity.
#[derive(Clone)]
pub struct TFValueSource {
  term_freq: TermFreqValueSource,
  similarity: Option<TFIDFSimilarity>,
}

impl TFValueSource {
  pub fn new<F: Into<Arc<str>>, V: Into<Arc<str>>, I: Into<String>>(
    field: F,
    val: V,
    indexed_field: I,
    indexed_bytes: BytesRef<Vec<u8>>,
  ) -> Self {
    Self {
      term_freq: TermFreqValueSource::new(field, val, indexed_field, indexed_bytes),
      similarity: None,
    }
  }

  pub fn name(&self) -> &'static str {
    "tf"
  }
}

impl ValueSource for TFValueSource {
  type Values<LR: LeafReader> = TFValues<LR::Terms>;

  fn description(&self) -> String {
    let source = &self.term_freq.source;
    format!("{}({},{})", self.name(), source.field, source.val)
  }

  fn get_values<LR: LeafReader>(
    &self,
    reader_context: &LeafReaderContext<LR>,
  ) -> Result<Self::Values<LR>> {
    let term = &self.term_freq.source.term;
    let terms = get_terms(reader_context.reader(), term.field())?;
    let similarity = self.similarity.clone().ok_or_else(|| {
      LuceneError::unsupported_operation("requires a TFIDFSimilarity (such as ClassicSimilarity)")
    })?;

    let mut values = TFValues {
      term: term.clone(),
      description: self.description(),
      terms,
      similarity,
      docs: None,
      at_doc: -1,
      last_doc_requested: -1,
    };
    values.reset()?;
    Ok(values)
  }

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &mut self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<()> {
    // The weight's copy of the source holds the similarity in place of Java's searcher context.
    let indexed_field = self.term_freq.source.term.field();
    self.similarity = searcher.get_similarity().as_tfidf(indexed_field);
    Ok(())
  }
}

/// The [`FloatDocValues`] returned by [`TFValueSource::get_values`].
pub struct TFValues<T: Terms> {
  term: Arc<Term>,
  description: String,
  terms: TermsEnum2Type<T>,
  similarity: TFIDFSimilarity,
  docs: Option<TermsPosting<T>>,
  at_doc: i32,
  last_doc_requested: i32,
}

impl<T: Terms> TFValues<T> {
  fn reset(&mut self) -> Result<()> {
    // No one should call us for deleted docs?
    let mut terms_enum = self.terms.iterator()?;
    self.docs = if terms_enum.seek_exact(self.term.bytes())? {
      Some(terms_enum.postings(None)?)
    } else {
      // None represents Java's empty postings iterator.
      None
    };
    self.at_doc = -1;
    Ok(())
  }
}

impl<T: Terms> FloatDocValues for TFValues<T> {
  fn float_val(values: &mut Self, doc: i32) -> Result<f32> {
    let result = (|| -> Result<f32> {
      if doc < values.last_doc_requested {
        // Out-of-order access: reset.
        values.reset()?;
      }
      values.last_doc_requested = doc;

      let Some(docs) = &mut values.docs else {
        values.at_doc = NO_MORE_DOCS;
        return Ok(values.similarity.tf(0.0));
      };
      if values.at_doc < doc {
        values.at_doc = docs.advance(doc)?;
      }

      if values.at_doc > doc {
        // The term does not match this document. We reached the end or the
        // next document containing the term is after the requested one.
        return Ok(values.similarity.tf(0.0));
      }

      // A match!
      Ok(values.similarity.tf(docs.freq()? as f32))
    })();

    result.map_err(|cause| {
      if cause.is_io_error() {
        UncheckedIOError {
          message: format!(
            "caught exception in function {} : doc={doc}",
            values.description
          ),
          source: Some(cause),
        }
        .into()
      } else {
        cause
      }
    })
  }
}

impl<T: Terms> FunctionValues for TFValues<T> {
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

impl PartialEq for TFValueSource {
  fn eq(&self, other: &Self) -> bool {
    self.term_freq == other.term_freq
  }
}

impl Eq for TFValueSource {}

impl Hash for TFValueSource {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.term_freq.hash(state)
  }
}

impl fmt::Debug for TFValueSource {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    Display::fmt(self, f)
  }
}

impl Display for TFValueSource {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}
