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

/// Filters common terms at query time without changing the index. Each selected field has a
/// separate, case-sensitive stop set built from the terms visible to the supplied reader. A
/// frequent term in one field can remain searchable in another.
///
/// The delegate performs the underlying analysis. The wrapper appends a stop filter for each
/// selected field and follows the delegate's component reuse strategy. Build a new wrapper to
/// refresh the sets after index changes.
pub struct QueryAutoStopWordAnalyzer<A = AnalyzerEnum> {
  delegate: A,
  // Each cached StopFilter shares the field's immutable set with this analyzer.
  stop_words_per_field: HashMap<String, Arc<CharArraySet>>,
  stored_value: AnalyzerStoredValue,
}

/// Default fraction of documents used to compute the frequency limit, 40%. Terms exactly at the
/// limit are retained.
pub const DEFAULT_MAX_DOC_FREQ_PERCENT: f32 = 0.4;

impl<A: Analyzer> QueryAutoStopWordAnalyzer<A> {
  /// Scans all indexed fields using [`DEFAULT_MAX_DOC_FREQ_PERCENT`].
  pub fn new<IR: IndexReader + Copy>(delegate: A, index_reader: IR) -> Result<Self> {
    Self::with_max_percent_docs(delegate, index_reader, DEFAULT_MAX_DOC_FREQ_PERCENT)
  }

  /// Scans all indexed fields and removes terms whose document frequency exceeds `max_doc_freq`.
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

  /// Scans all indexed fields using `max_percent_docs` as a fraction of the document count. For
  /// example, `0.25` sets the limit at one quarter of the documents.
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

  /// Computes a document frequency limit for the selected fields by multiplying the live document
  /// count by `max_percent_docs` and truncating to an integer.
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

  /// Builds a stop set for each supplied field. Only frequencies strictly greater than
  /// `max_doc_freq` qualify. Fields without indexed terms get an empty set.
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
            // The borrow returned by `next` must end before the frequency lookup. Borrow the text
            // again only for terms that pass the threshold.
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
  /// Returns the stop words for `field_name` in unspecified order. Unknown fields and fields
  /// without qualifying terms both yield an empty vector.
  pub fn get_stop_words_for_field(&self, field_name: &str) -> Vec<String> {
    let Some(stop_words) = self.stop_words_per_field.get(field_name) else {
      return Vec::new();
    };
    stop_words
      .iter()
      .map(|word| word.iter().collect())
      .collect()
  }

  /// Returns all stop words with their field names in unspecified order. The same spelling can
  /// occur once for each field where it exceeds the limit.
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
