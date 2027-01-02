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
use super::lookahead_token_filter::LookaheadTokenFilter;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::TokenFilter;
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::{Rng, RngExt, SeedableRng, rngs::StdRng};

/// Randomly inserts tokens spanning existing positions. Replays the same
/// insertions when reset with the same input.
pub struct MockGraphTokenFilter<T> {
  lookahead: LookaheadTokenFilter<T>,
  seed: u64,
  random: Option<StdRng>,
}
impl<T: TokenStream> MockGraphTokenFilter<T> {
  pub fn new<R: Rng + ?Sized>(random: &mut R, input: T) -> Self {
    let mut lookahead = LookaheadTokenFilter::new(input);
    lookahead
      .base
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    Self {
      lookahead,
      seed: random.random(),
      random: None,
    }
  }
  fn after_position(filter: &mut LookaheadTokenFilter<T>, random: &mut StdRng) -> Result<()> {
    if random.random_range(0..7) == 5 {
      let pos_length = TestUtil::next_int(random, 1, 5);
      let end = filter.output_pos + pos_length;
      while !filter.end && filter.positions.get(end)?.end_offset == -1 && filter.input_pos <= end {
        if !filter.peek_token()? {
          break;
        }
      }
      let end_offset = filter.positions.get(end)?.end_offset;
      if end_offset != -1 {
        filter.insert_token()?;
        let att = filter.base.get_attribute_source_mut();
        att.clear_attributes()?;
        att.set_position_length(pos_length)?;
        att.append_str(Some(&TestUtil::random_unicode_string(random)))?;
        att.set_position_increment(0)?;
        att.set_offset(
          filter.positions.get(filter.output_pos)?.start_offset,
          end_offset,
        )?;
      }
    }
    Ok(())
  }
}
impl<T: TokenStream> TokenStream for MockGraphTokenFilter<T> {
  type Attrs = T::Attrs;
  fn reset(&mut self) -> Result<()> {
    self.lookahead.reset()?;
    self.random = Some(StdRng::seed_from_u64(self.seed));
    Ok(())
  }
  fn increment_token(&mut self) -> Result<bool> {
    let random = self
      .random
      .as_mut()
      .ok_or_else(|| LuceneError::illegal_state("incrementToken called in wrong state!"))?;
    self
      .lookahead
      .next_token(|filter| Self::after_position(filter, random))
  }
  fn end(&mut self) -> Result<()> {
    self.lookahead.base.end()
  }
  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.lookahead.base.set_reader(input)
  }
  fn get_attribute_source(&self) -> &Self::Attrs {
    self.lookahead.base.get_attribute_source()
  }
  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.lookahead.base.get_attribute_source_mut()
  }
}
impl<T: TokenStream> Closeable for MockGraphTokenFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.lookahead.base.close()?;
    self.random = None;
    Ok(())
  }
}
impl<T: TokenStream> TokenFilter for MockGraphTokenFilter<T> {}
