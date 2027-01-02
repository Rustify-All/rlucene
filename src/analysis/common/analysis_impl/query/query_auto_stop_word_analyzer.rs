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
use crate::core::analysis::analyzer::{
  Analyzer, AnalyzerEnum, AnalyzerStoredValue, TokenStreamComponents,
};
use crate::core::analysis::analyzer_wrapper::AnalyzerWrapper;
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::stop_filter::StopFilter;
use crate::core::index::{
  BytesRefValue, field_infos, index_reader::IndexReader, multi_terms, term::Term, terms::Terms,
  terms_enum::TermsEnum,
};
use crate::core::util::bytes_ref_iterator::BytesRefIterator;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashMap;
use std::sync::Arc;

/// Removes terms that occur in too many documents from queries on each selected field.
pub struct QueryAutoStopWordAnalyzer<A = AnalyzerEnum> {
  delegate: A,
  // Each cached StopFilter shares the field's immutable set with this analyzer.
  stop_words_per_field: HashMap<String, Arc<CharArraySet>>,
  stored_value: AnalyzerStoredValue,
}

/// A term becomes a stop word when it appears in more than 40% of documents.
pub const DEFAULT_MAX_DOC_FREQ_PERCENT: f32 = 0.4;

impl<A: Analyzer> QueryAutoStopWordAnalyzer<A> {
  pub fn new<IR: IndexReader + Copy>(delegate: A, index_reader: IR) -> Result<Self> {
    Self::with_max_percent_docs(delegate, index_reader, DEFAULT_MAX_DOC_FREQ_PERCENT)
  }

  pub fn with_max_doc_freq<IR: IndexReader + Copy>(
    delegate: A,
    index_reader: IR,
    max_doc_freq: i32,
  ) -> Result<Self> {
    Self::with_fields_and_max_doc_freq(
      delegate,
      index_reader,
      field_infos::get_indexed_fields(index_reader)?,
      max_doc_freq,
    )
  }

  pub fn with_max_percent_docs<IR: IndexReader + Copy>(
    delegate: A,
    index_reader: IR,
    max_percent_docs: f32,
  ) -> Result<Self> {
    Self::with_fields_and_max_percent_docs(
      delegate,
      index_reader,
      field_infos::get_indexed_fields(index_reader)?,
      max_percent_docs,
    )
  }

  pub fn with_fields_and_max_percent_docs<IR, I, S>(
    delegate: A,
    index_reader: IR,
    fields: I,
    max_percent_docs: f32,
  ) -> Result<Self>
  where
    IR: IndexReader + Copy,
    I: IntoIterator<Item = S>,
    S: Into<String>,
  {
    Self::with_fields_and_max_doc_freq(
      delegate,
      index_reader,
      fields,
      (index_reader.num_docs()? as f32 * max_percent_docs) as i32,
    )
  }

  pub fn with_fields_and_max_doc_freq<IR, I, S>(
    delegate: A,
    index_reader: IR,
    fields: I,
    max_doc_freq: i32,
  ) -> Result<Self>
  where
    IR: IndexReader + Copy,
    I: IntoIterator<Item = S>,
    S: Into<String>,
  {
    let stored_value = AnalyzerStoredValue::with_reuse_strategy(delegate.get_reuse_strategy());
    let mut stop_words_per_field = HashMap::new();
    for field in fields {
      let field = field.into();
      let mut stop_words = CharArraySet::new(false);
      if let Some(terms) = multi_terms::get_terms(index_reader, &field)? {
        let mut te = terms.iterator()?;
        while te.next()?.is_some() {
          if te.doc_freq()? > max_doc_freq {
            // next() borrows the iterator. Borrow the same term again after doc_freq().
            let text = te.term()?;
            stop_words.add_str(text.utf8_to_string()?);
          }
        }
      }
      stop_words_per_field.insert(field, Arc::new(stop_words));
    }
    Ok(Self {
      delegate,
      stop_words_per_field,
      stored_value,
    })
  }
}

impl<A: Analyzer> AnalyzerWrapper for QueryAutoStopWordAnalyzer<A> {
  type Wrapped = A;
  fn get_wrapped_analyzer(&self, _field_name: &str) -> &A {
    &self.delegate
  }
  fn wrap_components(
    &self,
    field_name: &str,
    components: TokenStreamComponents,
  ) -> Result<TokenStreamComponents> {
    let Some(stop_words) = self.stop_words_per_field.get(field_name) else {
      return Ok(components);
    };
    components.wrap(|input| StopFilter::new(input, Arc::clone(stop_words)))
  }
}

impl<A> QueryAutoStopWordAnalyzer<A> {
  /// Returns the stop words for one field, or an empty list if none were selected.
  pub fn get_stop_words_for_field(&self, field_name: &str) -> Vec<String> {
    let Some(stop_words) = self.stop_words_per_field.get(field_name) else {
      return Vec::new();
    };
    stop_words
      .iter()
      .map(|word| word.iter().collect())
      .collect()
  }

  /// Returns all stop words together with the fields to which they apply.
  pub fn get_stop_words(&self) -> Vec<Term> {
    let mut all_stop_words = Vec::new();
    for (field, stop_words) in &self.stop_words_per_field {
      for text in stop_words.iter() {
        all_stop_words.push(Term::from_text(
          field.as_str(),
          text.iter().collect::<String>(),
        ));
      }
    }
    all_stop_words
  }
}

impl<A: Analyzer> Analyzer for QueryAutoStopWordAnalyzer<A> {
  crate::impl_analyzer_wrapper!();
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}
impl<A> Closeable for QueryAutoStopWordAnalyzer<A> {
  fn close(&mut self) -> Result<()> {
    self.stored_value.close()
  }
}
impl<A: Analyzer + 'static> From<QueryAutoStopWordAnalyzer<A>> for AnalyzerEnum {
  fn from(wrapper: QueryAutoStopWordAnalyzer<A>) -> Self {
    Self::Custom(Box::new(wrapper))
  }
}
