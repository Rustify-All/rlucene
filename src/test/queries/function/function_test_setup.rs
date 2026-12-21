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

use crate::core::document::document::Document;
use crate::core::document::field_type::FieldType;
use crate::core::document::float_doc_values_field::FloatDocValuesField;
use crate::core::document::numeric_doc_values_field::NumericDocValuesField;
use crate::core::document::sorted_doc_values_field::SortedDocValuesField;
use crate::core::document::sorted_numeric_doc_values_field::SortedNumericDocValuesField;
use crate::core::document::stored_field::StoredField;
use crate::core::document::text_field::{TYPE_NOT_STORED, TYPE_STORED};
use crate::core::index::BytesRef;
use crate::core::search::sorted_numeric_selector::SortedNumericSelectorType;
use crate::core::store::directory::DirEnum;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::numeric_utils::NumericUtils;
use crate::queries::function::valuesource::float_field_source::FloatFieldSource;
use crate::queries::function::valuesource::int_field_source::IntFieldSource;
use crate::queries::function::valuesource::multi_valued_float_field_source::MultiValuedFloatFieldSource;
use crate::queries::function::valuesource::multi_valued_int_field_source::MultiValuedIntFieldSource;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_field, new_index_writer_config, new_log_merge_policy,
};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::Rng;
use std::collections::HashMap;
use std::fmt::Display;
use std::sync::Arc;

pub(super) const N_DOCS: usize = 17; // Select a prime number greater than two.

const DOC_TEXT_LINES: [&str; 14] = [
  "Well, this is just some plain text we use for creating the ",
  "test documents. It used to be a text from an online collection ",
  "devoted to first aid, but if there was there an (online) lawyers ",
  "first aid collection with legal advices, \"it\" might have quite ",
  "probably advised one not to include \"it\"'s text or the text of ",
  "any other online collection in one's code, unless one has money ",
  "that one don't need and one is happy to donate for lawyers ",
  "charity. Anyhow at some point, rechecking the usage of this text, ",
  "it became uncertain that this text is free to use, because ",
  "the web site in the disclaimer of he eBook containing that text ",
  "was not responding anymore, and at the same time, in projGut, ",
  "searching for first aid no longer found that eBook as well. ",
  "So here we are, with a perhaps much less interesting ",
  "text for the test, but oh much much safer. ",
];

/// Setup for function tests.
pub(super) trait FunctionTestSetup {
  /// Allows for slight differences in the order of score computation.
  const TEST_SCORE_TOLERANCE_DELTA: f32 = 0.001;

  const ID_FIELD: &'static str = "id";
  const TEXT_FIELD: &'static str = "text";
  const INT_FIELD: &'static str = "iii";

  /// Multi-valued field that yields the same value as [`Self::INT_FIELD`] with the MIN selector.
  const INT_FIELD_MV_MIN: &'static str = "iii_min";

  /// Multi-valued field that yields the same value as [`Self::INT_FIELD`] with the MAX selector.
  const INT_FIELD_MV_MAX: &'static str = "iii_max";

  const FLOAT_FIELD: &'static str = "fff";

  /// Multi-valued field that yields the same value as [`Self::FLOAT_FIELD`] with the MIN selector.
  const FLOAT_FIELD_MV_MIN: &'static str = "fff_min";

  /// Multi-valued field that yields the same value as [`Self::FLOAT_FIELD`] with the MAX selector.
  const FLOAT_FIELD_MV_MAX: &'static str = "fff_max";

  fn int_value_source() -> IntFieldSource {
    IntFieldSource::new(Self::INT_FIELD)
  }

  fn int_mv_min_value_source() -> MultiValuedIntFieldSource {
    MultiValuedIntFieldSource::new(Self::INT_FIELD_MV_MIN, SortedNumericSelectorType::Min)
  }

  fn int_mv_max_value_source() -> MultiValuedIntFieldSource {
    MultiValuedIntFieldSource::new(Self::INT_FIELD_MV_MAX, SortedNumericSelectorType::Max)
  }

  fn float_value_source() -> FloatFieldSource {
    FloatFieldSource::new(Self::FLOAT_FIELD)
  }

  fn float_mv_min_value_source() -> MultiValuedFloatFieldSource {
    MultiValuedFloatFieldSource::new(Self::FLOAT_FIELD_MV_MIN, SortedNumericSelectorType::Min)
  }

  fn float_mv_max_value_source() -> MultiValuedFloatFieldSource {
    MultiValuedFloatFieldSource::new(Self::FLOAT_FIELD_MV_MAX, SortedNumericSelectorType::Max)
  }

  fn create_index<R: Rng + ?Sized>(random: &mut R, do_multi_segment: bool) -> Result<Arc<DirEnum>> {
    log("TEST: setUp");
    // Prepare a small index with just a few documents.
    let directory = new_directory_shared(random)?;
    let mut config = new_index_writer_config(random)?;
    config.set_merge_policy(new_log_merge_policy(random)?);
    if do_multi_segment {
      config.set_max_buffered_docs(TestUtil::next_int(random, 2, 7));
    }
    let writer = RandomIndexWriter::with_config(random, Arc::clone(&directory), config);

    // Add documents out of natural ID order so the tests can check their order by score.
    let mut field_to_type = HashMap::new();
    let mut done = [false; N_DOCS];
    let mut i = 0;
    for _ in 0..N_DOCS {
      if done[i] {
        return Err(LuceneError::illegal_state(format!(
          "N_DOCS={N_DOCS} must be prime and greater than 2"
        )));
      }
      Self::add_doc(random, &writer, i, &mut field_to_type)?;
      done[i] = true;
      i = (i + 4) % N_DOCS;
    }
    if !do_multi_segment {
      log("TEST: setUp full merge");
      writer.force_merge(random, 1)?;
    }
    writer.close(random)?;
    log("TEST: setUp done close");

    Ok(directory)
  }

  fn add_doc<R: Rng + ?Sized>(
    random: &mut R,
    writer: &RandomIndexWriter<DirEnum>,
    i: usize,
    field_to_type: &mut HashMap<String, FieldType>,
  ) -> Result<()> {
    let mut doc = Document::new();
    let score_and_id = i as i32 + 1;

    let mut id_type = FieldType::from_ref(&*TYPE_STORED)?;
    id_type.set_tokenized(false)?;
    id_type.set_omit_norms(true)?;
    let id = Self::id2_string(score_and_id);
    // For debugging.
    doc.add(new_field(
      random,
      Self::ID_FIELD,
      id.as_str(),
      &id_type,
      field_to_type,
    )?);
    doc.add(SortedDocValuesField::new(
      Self::ID_FIELD,
      BytesRef::from_string(&id),
    ));

    let mut text_type = FieldType::from_ref(&*TYPE_NOT_STORED)?;
    text_type.set_omit_norms(true)?;
    // For regular searches.
    let text = format!("text of doc{score_and_id}{}", Self::text_line(i));
    doc.add(new_field(
      random,
      Self::TEXT_FIELD,
      text,
      &text_type,
      field_to_type,
    )?);

    // For function scoring.
    doc.add(StoredField::from_i32(Self::INT_FIELD, score_and_id)?);
    doc.add(NumericDocValuesField::new(
      Self::INT_FIELD,
      i64::from(score_and_id),
    ));

    // For function scoring.
    doc.add(StoredField::from_i32(Self::FLOAT_FIELD, score_and_id)?);
    doc.add(FloatDocValuesField::new(
      Self::FLOAT_FIELD,
      score_and_id as f32,
    ));

    let higher = score_and_id + 1;
    doc.add(StoredField::from_i32(Self::INT_FIELD_MV_MIN, score_and_id)?);
    doc.add(StoredField::from_i32(Self::INT_FIELD_MV_MIN, higher)?);
    doc.add(SortedNumericDocValuesField::new(
      Self::INT_FIELD_MV_MIN,
      i64::from(score_and_id),
    ));
    doc.add(SortedNumericDocValuesField::new(
      Self::INT_FIELD_MV_MIN,
      i64::from(higher),
    ));

    let lower = score_and_id - 1;
    doc.add(StoredField::from_i32(Self::INT_FIELD_MV_MAX, score_and_id)?);
    doc.add(StoredField::from_i32(Self::INT_FIELD_MV_MAX, lower)?);
    doc.add(SortedNumericDocValuesField::new(
      Self::INT_FIELD_MV_MAX,
      i64::from(score_and_id),
    ));
    doc.add(SortedNumericDocValuesField::new(
      Self::INT_FIELD_MV_MAX,
      i64::from(lower),
    ));

    doc.add(StoredField::from_i32(
      Self::FLOAT_FIELD_MV_MIN,
      score_and_id,
    )?);
    doc.add(StoredField::from_i32(Self::FLOAT_FIELD_MV_MIN, higher)?);
    doc.add(SortedNumericDocValuesField::new(
      Self::FLOAT_FIELD_MV_MIN,
      i64::from(NumericUtils::float_to_sortable_int(score_and_id as f32)),
    ));
    doc.add(SortedNumericDocValuesField::new(
      Self::FLOAT_FIELD_MV_MIN,
      i64::from(NumericUtils::float_to_sortable_int(higher as f32)),
    ));

    doc.add(StoredField::from_i32(
      Self::FLOAT_FIELD_MV_MAX,
      score_and_id,
    )?);
    doc.add(StoredField::from_i32(Self::FLOAT_FIELD_MV_MAX, lower)?);
    doc.add(SortedNumericDocValuesField::new(
      Self::FLOAT_FIELD_MV_MAX,
      i64::from(NumericUtils::float_to_sortable_int(score_and_id as f32)),
    ));
    doc.add(SortedNumericDocValuesField::new(
      Self::FLOAT_FIELD_MV_MAX,
      i64::from(NumericUtils::float_to_sortable_int(lower as f32)),
    ));

    writer.add_document(random, &mut doc)?;
    log(format_args!("added: {doc}"));
    Ok(())
  }

  // 17 becomes ID00017.
  fn id2_string(score_and_id: i32) -> String {
    let width = N_DOCS.to_string().len() + 3;
    format!("ID{score_and_id:0width$}")
  }

  // Select a line of text for regular searches.
  fn text_line(doc_num: usize) -> &'static str {
    DOC_TEXT_LINES[doc_num % DOC_TEXT_LINES.len()]
  }

  /// Extracts the expected score from a document ID, so `ID7` yields `7.0`.
  fn expected_field_score(doc_id_field_val: &str) -> Result<f32> {
    doc_id_field_val
      .get(2..)
      .and_then(|score| score.parse().ok())
      .ok_or_else(|| {
        LuceneError::illegal_argument(format!("invalid document ID {doc_id_field_val}"))
      })
  }
}

// Enable the test_log_verbose feature to print debug messages.
pub(super) fn log(message: impl Display) {
  if cfg!(feature = "test_log_verbose") {
    println!("{message}");
  }
}
