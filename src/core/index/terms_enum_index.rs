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
use crate::core::index::terms_enum::{SeekStatus, TermsEnum};
use crate::core::index::{BytesRef, BytesRefBuilder, BytesRefValue};
use crate::core::util::ToInt;
use crate::core::util::access::ByteSource;
use crate::core::util::array_util::ArrayUtil;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::error::lucene_error::{LuceneError, Result};
/// Wrapper around a [`TermsEnum`] and an integer that identifies it.
///
/// All operations that move the current position of the [`TermsEnum`]
/// must be performed via this wrapper, not directly on the wrapped [`TermsEnum`].
///
/// This follows the behavior of Lucene's `TermsEnumIndex`.
pub struct TermsEnumIndex<TE> {
  pub(crate) sub_index: usize,
  pub(crate) terms_enum: Option<TE>,
  current_term: Option<BytesRef<Vec<u8>>>,
  current_term_prefix8: u64,
}
impl<TE> TermsEnumIndex<TE> {
  pub fn new(terms_enum: Option<TE>, sub_index: usize) -> Self {
    Self {
      sub_index,
      terms_enum,
      current_term: None,
      current_term_prefix8: 0,
    }
  }

  pub fn term(&self) -> Option<&BytesRef<Vec<u8>>> {
    self.current_term.as_ref()
  }

  #[inline(always)]
  fn set_term<'a, V: BytesRefValue<'a>>(
    current_term: &mut Option<BytesRef<Vec<u8>>>,
    current_term_prefix8: &mut u64,
    term: Option<V>,
  ) {
    match term {
      Some(term) => {
        let term = term.as_bytes_ref();
        *current_term_prefix8 = prefix8_to_comparable_unsigned_long(&term);
        current_term
          .get_or_insert_with(BytesRef::new)
          .copy_from_slice(term.as_bytes());
      },
      None => {
        *current_term = None;
        *current_term_prefix8 = 0;
      },
    }
  }
}

impl<TE> TermsEnumIndex<TE>
where
  TE: TermsEnum,
{
  pub(crate) fn next(&mut self) -> Result<Option<&BytesRef<Vec<u8>>>> {
    let Some(terms_enum) = &mut self.terms_enum else {
      return Err(LuceneError::illegal_state("terms_enum is None"));
    };
    let term = terms_enum.next()?;
    Self::set_term(&mut self.current_term, &mut self.current_term_prefix8, term);
    Ok(self.current_term.as_ref())
  }
  pub(crate) fn seek_ceil<BS: ByteSource>(&mut self, term: &BytesRef<BS>) -> Result<SeekStatus> {
    let Some(terms_enum) = &mut self.terms_enum else {
      return Err(LuceneError::illegal_state("terms_enum is None"));
    };
    let status = terms_enum.seek_ceil(term)?;

    if status == SeekStatus::End {
      self.current_term = None;
      self.current_term_prefix8 = 0;
    } else {
      let term = Some(terms_enum.term()?);
      Self::set_term(&mut self.current_term, &mut self.current_term_prefix8, term);
    }

    Ok(status)
  }
  pub(crate) fn seek_exact<BS: ByteSource>(&mut self, term: &BytesRef<BS>) -> Result<bool> {
    let Some(terms_enum) = &mut self.terms_enum else {
      return Err(LuceneError::illegal_state("terms_enum is None"));
    };
    let found = terms_enum.seek_exact(term)?;

    if found {
      let term = Some(terms_enum.term()?);
      Self::set_term(&mut self.current_term, &mut self.current_term_prefix8, term);
    } else {
      self.current_term = None;
      self.current_term_prefix8 = 0;
    }

    Ok(found)
  }
  pub(crate) fn reset(&mut self, other: Self) {
    self.terms_enum = other.terms_enum;
    self.current_term = other.current_term;
    self.current_term_prefix8 = other.current_term_prefix8;
  }
  pub(crate) fn compare_term_to(&self, that: &Self) -> Result<i32> {
    if self.current_term_prefix8 != that.current_term_prefix8 {
      let cmp = self
        .current_term_prefix8
        .cmp(&that.current_term_prefix8)
        .to_int();

      debug_assert!(
        match (self.current_term.as_ref(), that.current_term.as_ref()) {
          (Some(current_term), Some(that_term)) =>
            current_term.bytes[current_term.offset..current_term.offset + current_term.length]
              .cmp(&that_term.bytes[that_term.offset..that_term.offset + that_term.length])
              .to_int()
              == cmp.signum(),
          _ => false,
        }
      );

      return Ok(cmp);
    }
    match (self.current_term.as_ref(), that.current_term.as_ref()) {
      (Some(current_term), Some(that_term)) => Ok(
        current_term.bytes[current_term.offset..current_term.offset + current_term.length]
          .cmp(&that_term.bytes[that_term.offset..that_term.offset + that_term.length])
          .to_int(),
      ),
      _ => Err(LuceneError::illegal_state("Both terms must be non-null")),
    }
  }
  pub(crate) fn term_equals(&self, that: &TermState) -> Result<bool> {
    if self.current_term_prefix8 != that.term_prefix8 {
      return Ok(false);
    }

    let Some(current_term) = &self.current_term else {
      return Err(LuceneError::illegal_state("current_term is None"));
    };

    let term = &that.term;

    Ok(
      current_term.bytes[current_term.offset..current_term.offset + current_term.length]
        .cmp(&term.bytes_ref.bytes[0..term.length()])
        .to_int()
        == 0,
    )
  }
}
/// Wrapper around a term that allows for quick equals comparisons.
pub(crate) struct TermState {
  term: BytesRefBuilder<Vec<u8>>,
  pub(crate) term_prefix8: u64,
}
impl TermState {
  pub(crate) fn new() -> Self {
    Self {
      term: BytesRefBuilder::new(),
      term_prefix8: 0,
    }
  }
  pub(crate) fn swap_with<TE>(&mut self, tei: &mut TermsEnumIndex<TE>) -> Result<()>
  where
    TE: TermsEnum,
  {
    let term = tei
      .current_term
      .as_mut()
      .ok_or_else(|| LuceneError::illegal_state("term in TermsEnumIndex is None"))?;

    if term.length > ArrayUtil::MAX_ARRAY_LENGTH {
      // Retain the builder's length check for an oversized custom TermsEnum term.
      self.term.copy_bytes_from_ref(term)?;
      self.term_prefix8 = tei.current_term_prefix8;
    } else {
      std::mem::swap(self.term.get_bytes_mut_ref(), term);
      std::mem::swap(&mut self.term_prefix8, &mut tei.current_term_prefix8);
    }
    Ok(())
  }
}
/// Copy the first 8 bytes of the given term as a comparable unsigned long.
///
/// In case the term has less than 8 bytes, missing bytes will be replaced with zeroes.
///
/// Note that two terms that produce the same long could still be different
/// due to the fact that missing bytes are replaced with zeroes, e.g.
/// `[1, 0]` and `[1]` get mapped to the same long.
///
/// This is used by `TermsEnumIndex` to perform fast prefix comparisons.
///
/// Ported from Lucene's `TermsEnumIndex.prefix8ToComparableUnsignedLong`.
pub fn prefix8_to_comparable_unsigned_long<BS: ByteSource>(term: &BytesRef<BS>) -> u64 {
  let bytes = term.bytes.as_slice();
  let offset = term.offset;
  let len = term.length;

  // Big-endian order makes unsigned integer comparisons agree with byte order.
  if len >= BitUtil::LONG_BYTES {
    return BitUtil::get_i64_be(bytes, offset) as u64;
  }

  let mut l: u64 = 0;
  let mut o = 0;

  if len >= BitUtil::INT_BYTES {
    l = (BitUtil::get_i32_be(bytes, offset) as u32) as u64;
    o = BitUtil::INT_BYTES;
  }

  if o + BitUtil::SHORT_BYTES <= len {
    let v = (BitUtil::get_i16_be(bytes, offset + o) as u16) as u64;
    l = (l << u16::BITS) | v;
    o += BitUtil::SHORT_BYTES;
  }

  if o < len {
    let v = bytes[offset + o] as u64;
    l = (l << u8::BITS) | v;
  }

  let pad_bits = (BitUtil::LONG_BYTES - len) << 3;
  l.wrapping_shl(pad_bits as u32)
}
