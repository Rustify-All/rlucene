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
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

/// Suppresses repeated spellings at a single position, even if other synonyms occur between them.
/// Comparisons are case-sensitive. A positive position increment starts a new set.
pub struct RemoveDuplicatesTokenFilter<T> {
  base: TokenFilterBase<T>,
  previous: CharArraySet,
}
impl<T: TokenStream> RemoveDuplicatesTokenFilter<T> {
  /// Tracks term text and position increments in the input.
  pub fn new(mut input: T) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm, AttributeKey::PositionIncrement]);
    Self {
      base: TokenFilterBase::new(input),
      previous: CharArraySet::new(false),
    }
  }
}
impl<T: TokenStream> TokenStream for RemoveDuplicatesTokenFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    while self.base.input.increment_token()? {
      let att = self.base.get_attribute_source();
      let (length, term) = att.char_term_buffer()?;
      let increment = att.get_position_increment()?;
      if increment > 0 {
        self.previous.clear();
      }
      if increment == 0 && self.previous.contains_key(term, 0, length) {
        continue;
      }
      // Copy the term before the input reuses its buffer for the next alternative.
      self.previous.add(&term[..length]);
      return Ok(true);
    }
    Ok(false)
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }
  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.previous.clear();
    Ok(())
  }
  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }
  fn get_attribute_source(&self) -> &Self::Attrs {
    self.base.get_attribute_source()
  }
  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.base.get_attribute_source_mut()
  }
}
impl<T: TokenStream> TokenFilter for RemoveDuplicatesTokenFilter<T> {}
impl<T: TokenStream> Closeable for RemoveDuplicatesTokenFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
