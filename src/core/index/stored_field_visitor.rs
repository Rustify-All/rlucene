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
use crate::core::codecs::stored_fields_writer::StoredFieldsWriter;
use crate::core::index::field_info::FieldInfo;
use crate::core::store::DataInput;
use crate::core::util::error::lucene_error::Result;

/// Visits stored field values individually. Avoid loading or visiting another document on
/// the same reader from a callback. Most codecs reuse internal state and cannot handle
/// reentrant visits.
///
/// Use [`DocumentStoredFieldVisitor`](crate::core::document::document_stored_field_visitor::DocumentStoredFieldVisitor)
/// to build a [`Document`](crate::core::document::document::Document) from all or selected
/// stored fields.
pub trait StoredFieldVisitor {
  /// Processes a binary field directly from the input. An override must consume exactly
  /// `length` bytes on success. The default uses [`DataInput::get_bytes`] and passes the
  /// borrowed or owned bytes to [`Self::binary_field`]. Borrowed bytes may refer to the
  /// input’s own scratch buffer.
  fn binary_field_with_input<S, DI>(
    &mut self,
    field_info: &FieldInfo,
    input: &mut DI,
    length: usize,
    writer: Option<&mut S>,
  ) -> Result<()>
  where
    S: StoredFieldsWriter,
    DI: DataInput,
  {
    let value = input.get_bytes(length)?;
    self.binary_field(field_info, value, writer)
  }

  /// Process a binary field. Obtain ownership when retaining or modifying the value.
  fn binary_field<S>(
    &mut self,
    _field_info: &FieldInfo,
    _value: std::borrow::Cow<'_, [u8]>,
    _writer: Option<&mut S>,
  ) -> Result<()>
  where
    S: StoredFieldsWriter,
  {
    Ok(())
  }

  /// Process a string field. Obtain ownership when retaining the value.
  fn string_field<S>(
    &mut self,
    _field_info: &FieldInfo,
    _value: std::borrow::Cow<'_, str>,
    _writer: Option<&mut S>,
  ) -> Result<()>
  where
    S: StoredFieldsWriter,
  {
    Ok(())
  }

  /// Processes a stored `i32` value.
  fn int_field<S>(
    &mut self,
    _field_info: &FieldInfo,
    _value: i32,
    _writer: Option<&mut S>,
  ) -> Result<()>
  where
    S: StoredFieldsWriter,
  {
    Ok(())
  }

  /// Processes a stored `i64` value.
  fn long_field<S>(
    &mut self,
    _field_info: &FieldInfo,
    _value: i64,
    _writer: Option<&mut S>,
  ) -> Result<()>
  where
    S: StoredFieldsWriter,
  {
    Ok(())
  }

  /// Processes a stored `f32` value.
  fn float_field<S>(
    &mut self,
    _field_info: &FieldInfo,
    _value: f32,
    _writer: Option<&mut S>,
  ) -> Result<()>
  where
    S: StoredFieldsWriter,
  {
    Ok(())
  }

  /// Processes a stored `f64` value.
  fn double_field<S>(
    &mut self,
    _field_info: &FieldInfo,
    _value: f64,
    _writer: Option<&mut S>,
  ) -> Result<()>
  where
    S: StoredFieldsWriter,
  {
    Ok(())
  }

  /// Hook before processing a field.
  /// Returns a [`Status`] representing whether to visit, skip, or stop.
  fn needs_field<S>(&mut self, field_info: &FieldInfo, _writer: Option<&mut S>) -> Result<Status>
  where
    S: StoredFieldsWriter;
}

/// How [`StoredFieldVisitor::needs_field`] directs the current document visit.
#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum Status {
  /// Visit this field.
  Yes,
  /// Skip this field and continue with the remaining fields.
  No,
  /// Skip this field and end the visit for this document.
  Stop,
}
