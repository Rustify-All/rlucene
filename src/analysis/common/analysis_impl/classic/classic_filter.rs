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
use super::classic_tokenizer::{ACRONYM, APOSTROPHE, TOKEN_TYPES};
#[cfg(not(test))]
use crate::core::analysis::token_stream::{BuiltinTokenStream, ConcreteTokenStream};
use crate::core::analysis::{
  reader::ReaderEnum,
  token_filter::{TokenFilter, TokenFilterBase},
  token_stream::{TokenStream, TokenStreamAttributes},
};
use crate::core::util::{
  attribute_source::{AttributeKey, AttributeSource},
  close::Closeable,
  error::lucene_error::Result,
};

/// Normalizes the term text using the token types assigned by
/// [`ClassicTokenizer`](super::classic_tokenizer::ClassicTokenizer).
///
/// An `<APOSTROPHE>` token loses a final `'s` or `'S`, so `O'Reilly's` becomes `O'Reilly`. An
/// `<ACRONYM>` token loses all its dots, so `U.S.A.` becomes `USA`. Other token types pass
/// through unchanged. The filter preserves the original offsets, position and type.
pub struct ClassicFilter<T> {
  pub(crate) base: TokenFilterBase<T>,
}
impl<T: TokenStream> ClassicFilter<T> {
  /// Wraps the input and requests the type and term attributes used for normalization.
  pub fn new(mut input: T) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::Type, AttributeKey::CharTerm]);
    Self {
      base: TokenFilterBase::new(input),
    }
  }
  const APOSTROPHE_TYPE: &'static str = TOKEN_TYPES[APOSTROPHE as usize];
  const ACRONYM_TYPE: &'static str = TOKEN_TYPES[ACRONYM as usize];
}
impl<T: TokenStream> TokenStream for ClassicFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    if !self.base.input.increment_token()? {
      return Ok(false);
    }
    let att = self.base.input.get_attribute_source_mut();
    let (len, buffer) = att.char_term_buffer()?;
    let token_type = att.type_()?;
    if token_type == Self::APOSTROPHE_TYPE
      && len >= 2
      && buffer[len - 2] == '\''
      && (buffer[len - 1] == 's' || buffer[len - 1] == 'S')
    {
      // Shorten the term in place, keeping any internal apostrophes.
      att.set_length(len - 2)?;
    } else if token_type == Self::ACRONYM_TYPE {
      let buffer = att.buffer_mut()?;
      // Compact the acronym in the same buffer. The write cursor never passes the read cursor.
      let mut upto = 0;
      for i in 0..len {
        let c = buffer[i];
        if c != '.' {
          buffer[upto] = c;
          upto += 1;
        }
      }
      att.set_length(upto)?;
    }
    Ok(true)
  }
  fn reset(&mut self) -> Result<()> {
    self.base.reset()
  }
  fn end(&mut self) -> Result<()> {
    self.base.end()
  }
  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }
  fn get_attribute_source(&self) -> &Self::Attrs {
    self.base.input.get_attribute_source()
  }
  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.base.input.get_attribute_source_mut()
  }
}
impl<T: TokenStream> TokenFilter for ClassicFilter<T> {}
impl<T: TokenStream> Closeable for ClassicFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

#[cfg(not(test))]
impl<T: ConcreteTokenStream> ConcreteTokenStream for ClassicFilter<T> {}

#[cfg(not(test))]
impl<T: BuiltinTokenStream> BuiltinTokenStream for ClassicFilter<T> {
  fn concrete_stream(&mut self) -> Option<impl ConcreteTokenStream + '_> {
    Some(ClassicFilter::new(self.base.input.concrete_stream()?))
  }
}
