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
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;
use std::fmt::{self, Display};
/// Scoring statistics for one field across the collection. Counts are positive `i64` values
/// and can include deleted documents until a merge reclaims them. Convert to `f64` before
/// computing fractional averages.
///
/// - [`Self::get_field`] names the field.
/// - [`Self::get_max_doc`] counts all document slots, including those without this field.
///   See [`IndexReader::max_doc`](crate::core::index::index_reader::IndexReader::max_doc).
/// - [`Self::get_doc_count`] counts documents with at least one indexed term in the field.
///   See [`Terms::get_doc_count`](crate::core::index::terms::Terms::get_doc_count).
/// - [`Self::get_sum_doc_freq`] counts term-document pairs. Summing each term’s
///   [document frequency](crate::core::search::term_statistics::TermStatistics::get_doc_freq)
///   is equivalent to summing distinct term counts per document.
/// - [`Self::get_sum_total_term_freq`] sums the
///   [total term frequencies](crate::core::search::term_statistics::TermStatistics::get_total_term_freq)
///   for this field. With frequencies stored, this counts token occurrences. With document
///   IDs alone, each term contributes once per matching document.
#[derive(Debug, PartialEq, Eq, Hash)]
pub struct CollectionStatistics {
  field: String,
  max_doc: i64,
  doc_count: i64,
  sum_total_term_freq: i64,
  sum_doc_freq: i64,
}

impl CollectionStatistics {
  /// Creates statistics for `field`. Returns an error unless `0 < doc_count <= max_doc`
  /// and `doc_count <= sum_doc_freq <= sum_total_term_freq`.
  pub fn new<T>(
    field: T,
    max_doc: i64,
    doc_count: i64,
    sum_total_term_freq: i64,
    sum_doc_freq: i64,
  ) -> Result<Self>
  where
    T: Into<String>,
  {
    let field = field.into();
    if max_doc <= 0 {
      return Err(LuceneError::illegal_argument(format!(
        "maxDoc must be positive, maxDoc: {max_doc}"
      )));
    }
    if doc_count <= 0 {
      return Err(LuceneError::illegal_argument(format!(
        "docCount must be positive, docCount: {doc_count}"
      )));
    }
    if doc_count > max_doc {
      return Err(LuceneError::illegal_argument(format!(
        "docCount must not exceed maxDoc, docCount: {doc_count}, maxDoc: {max_doc}"
      )));
    }
    if sum_doc_freq <= 0 {
      return Err(LuceneError::illegal_argument(format!(
        "sumDocFreq must be positive, sumDocFreq: {sum_doc_freq}"
      )));
    }
    if sum_doc_freq < doc_count {
      return Err(LuceneError::illegal_argument(format!(
        "sumDocFreq must be at least docCount, sumDocFreq: {sum_doc_freq}, docCount: {doc_count}"
      )));
    }
    if sum_total_term_freq <= 0 {
      return Err(LuceneError::illegal_argument(format!(
        "sumTotalTermFreq must be positive, sumTotalTermFreq: {sum_total_term_freq}"
      )));
    }
    if sum_total_term_freq < sum_doc_freq {
      return Err(LuceneError::illegal_argument(format!(
        "sumTotalTermFreq must be at least sumDocFreq, sumTotalTermFreq: {sum_total_term_freq}, sumDocFreq: {sum_doc_freq}"
      )));
    }

    Ok(CollectionStatistics {
      field,
      max_doc,
      doc_count,
      sum_total_term_freq,
      sum_doc_freq,
    })
  }

  pub fn get_field(&self) -> &String {
    &self.field
  }

  pub fn get_max_doc(&self) -> i64 {
    self.max_doc
  }

  pub fn get_doc_count(&self) -> i64 {
    self.doc_count
  }

  pub fn get_sum_total_term_freq(&self) -> i64 {
    self.sum_total_term_freq
  }

  pub fn get_sum_doc_freq(&self) -> i64 {
    self.sum_doc_freq
  }
}

impl Display for CollectionStatistics {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "CollectionStatistics[field={}, maxDoc={}, docCount={}, sumTotalTermFreq={}, sumDocFreq={}]",
      self.field, self.max_doc, self.doc_count, self.sum_total_term_freq, self.sum_doc_freq
    )
  }
}
