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
use std::borrow::Cow;
use std::fmt;
use std::vec::IntoIter;

use crate::core::document::fields::Fields;
use crate::core::index::BinaryValueEnum;
use crate::core::index::indexable_field::IndexableField;
use crate::core::util::error::lucene_error::Result;

/// A document is the unit of indexing and search. It owns an ordered
/// collection of [`Fields`]. Field names can repeat, and values may be
/// text, bytes, numbers or other data supported by the field type.
///
/// A search hit supplies a [document ID](crate::core::search::score_doc::ScoreDoc).
/// Use it with [`StoredFields::document`](crate::core::index::stored_fields::StoredFields::document)
/// to load the fields marked [`stored`](crate::core::index::indexable_field_type::IndexableFieldType::stored).
/// To identify a hit outside the index, include a stored identifier in the
/// document. Fields used only for indexing are unavailable in the retrieved
/// document.
pub struct Document {
  fields: Vec<Fields>,
}
impl Default for Document {
  fn default() -> Self {
    Self::new()
  }
}

impl Document {
  /// Constructs a new document with no fields.
  pub fn new() -> Self {
    Document { fields: Vec::new() }
  }
  /// Appends a field, preserving insertion order and repeated names.
  /// Repeated indexed text fields contribute terms to the same field.
  /// The analyzer can insert position and offset gaps between values.
  ///
  /// Adding a field changes this in-memory document. To replace an indexed
  /// document, delete the old version and index the new one.
  #[inline(always)]
  pub fn add<T>(&mut self, field: T)
  where
    T: Into<Fields>,
  {
    let field = field.into();
    if self.fields.capacity() == 0 {
      self.fields.reserve_exact(10);
    }
    self.fields.push(field);
  }
  /// Removes the field with the specified name from the document. If multiple
  /// fields exist with this name, this method removes the first field
  /// that has been added. If there is no field with the specified name,
  /// the document remains unchanged.
  ///
  /// Removing fields changes this document before indexing. To update an
  /// indexed document, delete it from the index and add the new version.
  pub fn remove_field(&mut self, name: &str) {
    if let Some(index) = self.fields.iter().position(|field| field.name() == name) {
      self.fields.remove(index);
    }
  }
  /// Removes all fields with the given name from the document. If there is no
  /// field with the specified name, the document remains unchanged.
  ///
  /// Removing fields changes this document before indexing. To update an
  /// indexed document, delete it from the index and add the new version.
  pub fn remove_fields(&mut self, name: &str) {
    self.fields.retain(|field| field.name() != name);
  }
  /// Returns the binary values of all fields with the given name.
  /// A document without matching binary values returns an empty vector.
  ///
  /// # Parameters
  /// - `name`: the name of the field
  ///
  /// # Returns
  /// A vector of binary field values.
  pub fn get_binary_values(&self, name: &str) -> Result<Vec<BinaryValueEnum<'_>>> {
    let mut result = Vec::new();

    for field in &self.fields {
      if field.name() == name {
        match field.binary_value() {
          Ok(Some(bytes)) => result.push(bytes),
          Ok(None) => continue,
          Err(e) => return Err(e),
        }
      }
    }
    Ok(result)
  }
  /// Returns the binary value of the first field with the given name.
  /// Returns `None` if that field has no binary value or no field matches.
  ///
  /// # Parameters
  /// - `name`: the name of the field.
  ///
  /// # Returns
  /// The binary field value, or `None` if no matching field is found.
  pub fn get_binary_value(&self, name: &str) -> Result<Option<BinaryValueEnum<'_>>> {
    for field in &self.fields {
      if field.name() == name {
        return match field.binary_value() {
          Ok(Some(bytes)) => Ok(Some(bytes)),
          Ok(None) => Ok(None),
          Err(e) => Err(e),
        };
      }
    }
    Ok(None)
  }
  /// Returns a field with the given name if any exist in this document, or
  /// `None`. If multiple fields exist with this name, this method returns
  /// the first value added.
  ///
  /// # Parameters
  /// - `name`: the name of the field.
  ///
  /// # Returns
  /// A borrowed field, or `None` if no field matches.
  pub fn get_field(&self, name: &str) -> Option<&Fields> {
    self.fields.iter().find(|field| field.name() == name)
  }

  /// Returns a mutable field with the given name if any exist in this document, or
  /// `None`. If multiple fields exist with this name, this method returns
  /// the first value added.
  pub fn get_field_mut(&mut self, name: &str) -> Option<&mut Fields> {
    self.fields.iter_mut().find(|field| field.name() == name)
  }

  /// Returns borrowed fields with the given name as a vector.
  /// A document without matching fields returns an empty vector.
  ///
  /// # Parameters
  /// - `name`: the name of the field.
  ///
  /// # Returns
  /// A vector of references to matching fields.
  pub fn get_fields_with_name(&self, name: &str) -> Vec<&Fields> {
    self
      .fields
      .iter()
      .filter(|field| field.name() == name)
      .collect()
  }

  /// Borrows the slice of all fields in the document.
  ///
  /// # Note
  /// Fields that are not stored are not available in documents retrieved from
  /// the index, for example when using
  /// [`StoredFields::document`](crate::core::index::stored_fields::StoredFields::document).
  pub fn get_fields(&self) -> &[Fields] {
    &self.fields
  }
  /// Returns all string values for fields with the given name.
  /// A numeric [`StoredField`](crate::core::document::stored_field::StoredField) yields its
  /// string representation. Use [`Self::get_fields_with_name`] to retrieve the fields themselves.
  ///
  /// # Parameters
  /// - `name`: the name of the field.
  ///
  /// # Returns
  /// A vector of borrowed or owned strings. A document without matching string values
  /// returns an empty vector.
  pub fn get_values(&self, name: &str) -> Result<Vec<Cow<'_, str>>> {
    let mut result = Vec::new();
    for field in &self.fields {
      if field.name() == name {
        match field.string_value() {
          Ok(Some(value)) => result.push(value),
          Ok(None) => continue,
          Err(e) => return Err(e),
        }
      }
    }
    Ok(result)
  }
  /// Returns the string value of the first field named `name`. A numeric
  /// [`StoredField`](crate::core::document::stored_field::StoredField) yields
  /// the number as a string. If the first matching field has no string
  /// value, or no field matches, this returns `None`. Use [`Self::get_field`]
  /// for the field itself or [`Self::get_values`] for all string values.
  pub fn get(&self, name: &str) -> Result<Option<Cow<'_, str>>> {
    for field in &self.fields {
      if field.name() == name {
        return match field.string_value() {
          Ok(Some(value)) => Ok(Some(value)),
          Ok(None) => Ok(None),
          Err(e) => Err(e),
        };
      }
    }
    Ok(None)
  }
  /// Removes all fields and retains the allocation for reuse.
  pub fn clear(&mut self) {
    self.fields.clear();
  }
}

impl fmt::Display for Document {
  /// Prints the fields of a document for human consumption.
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "{}<", std::any::type_name::<Self>())?;
    for (i, field) in self.fields.iter().enumerate() {
      write!(f, "{field}")?;
      if i != self.fields.len() - 1 {
        write!(f, " ")?;
      }
    }

    write!(f, ">")
  }
}
impl IntoIterator for Document {
  type Item = Fields;
  type IntoIter = IntoIter<Fields>;

  fn into_iter(self) -> Self::IntoIter {
    self.fields.into_iter()
  }
}
impl<'a> IntoIterator for &'a Document {
  type Item = &'a Fields;
  type IntoIter = std::slice::Iter<'a, Fields>;

  fn into_iter(self) -> Self::IntoIter {
    self.fields.iter()
  }
}

impl<'a> IntoIterator for &'a mut Document {
  type Item = &'a mut Fields;
  type IntoIter = std::slice::IterMut<'a, Fields>;

  fn into_iter(self) -> Self::IntoIter {
    self.fields.iter_mut()
  }
}
