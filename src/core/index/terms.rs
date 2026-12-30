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
use crate::core::index::automaton_terms_enum::AutomatonTermsEnum;
use crate::core::index::filtered_terms_enum::{FilteredTermsEnum, FilteredTermsEnumBase};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::terms_enum::{
  EmptyTermsEnum, SeekStatus, TermsEnum, TermsEnumEnum2,
  TermsEnumWithUnsupportedPostingsAndAttributesWithEmpty,
  TermsEnumWithUnsupportedPostingsAndAttributesWithEmptyIntersect,
};
use crate::core::index::{BytesRef, BytesRefBuilder, BytesRefValue};
use crate::core::util::automation::compiled_automaton::CompiledAutomaton;
use crate::core::util::bytes_ref_iterator::BytesRefIterator;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use std::borrow::Cow;
use std::rc::Rc;
use std::sync::Arc;

/// Provides access to the sorted term dictionary, its postings features and field statistics.
pub trait Terms {
  type TermsEnum: TermsEnum;
  /// Returns an iterator over all terms, including an empty iterator for an empty dictionary.
  fn iterator(&self) -> Result<Self::TermsEnum>;

  type IntersectIter: TermsEnum<PostingsEnum = <Self::TermsEnum as TermsEnum>::PostingsEnum>;
  /// Iterates over terms accepted by the compiled automaton. Access matching postings through
  /// the returned [`TermsEnum`]. Call `next` before reading the first term. If supplied,
  /// `start_term` must be accepted by the automaton and is excluded from the results.
  ///
  /// This low-level operation is for
  /// [`AutomatonType::Normal`](crate::core::util::automation::compiled_automaton::AutomatonType::Normal).
  /// Use [`CompiledAutomaton::get_terms_enum`] to handle all automaton types. The intersection
  /// iterator does not support seeking.
  fn intersect(
    &self,
    compiled: &CompiledAutomaton,
    start_term: Option<&BytesRef<Vec<u8>>>,
  ) -> Result<Self::IntersectIter>;

  fn default_intersect(
    &self,
    compiled: &CompiledAutomaton,
    start_term: Option<&BytesRef<Vec<u8>>>,
  ) -> Result<FilteredTermsEnum<Self::TermsEnum, AutomatonTermsEnum>>
  where
    Self: Sized,
  {
    // TODO: Explore shared traversal of compiled automata and FSTs to resolve delete terms
    // faster while still detecting cycles.
    let terms_enum = self.iterator()?;
    // TODO: Support exact and ceiling seeks after the initial positioning of the intersection
    // iterator.
    if start_term.is_some() {
      AutomatonTermsEnum::with_start_term(terms_enum, compiled, start_term)
    } else {
      AutomatonTermsEnum::new(terms_enum, compiled)
    }
  }
  /// Returns the dictionary size, or `-1` if unknown. Terms that occur only in deleted
  /// documents can still contribute.
  fn size(&self) -> Result<i64>;

  /// Sums [`TermsEnum::total_term_freq`] over the field without filtering deleted documents.
  fn get_sum_total_term_freq(&self) -> Result<i64>;

  /// Sums [`TermsEnum::doc_freq`] over the field without filtering deleted documents.
  /// A document contributes once for each distinct term it contains.
  fn get_sum_doc_freq(&self) -> Result<i64>;

  /// Counts documents containing at least one term in this field, including deleted documents.
  fn get_doc_count(&self) -> Result<i32>;

  /// Returns `true` if documents in this field store per-document term
  /// frequency
  /// (see [`PostingsEnum::freq`](crate::core::index::postings_enum::PostingsEnum::freq)).
  fn has_freqs(&self) -> bool;

  /// Returns true if documents in this field store offsets.
  fn has_offsets(&self) -> bool;

  /// Returns true if documents in this field store positions.
  fn has_positions(&self) -> bool;

  /// Returns true if documents in this field store payloads.
  fn has_payloads(&self) -> bool;

  /// Returns the smallest term (in lexicographic order) in the field.  
  /// Note that, like other term measures, this does **not** take deleted
  /// documents into account. Returns `None` when there are no terms.
  fn get_min(&self) -> Result<Option<Cow<'_, BytesRef<Vec<u8>>>>> {
    let mut iterator = self.iterator()?;
    match iterator.next()? {
      Some(term) => Ok(Some(Cow::Owned(term.into_owned()))),
      None => Ok(None),
    }
  }

  /// Returns the largest term (in lexicographic order) in the field.  
  /// Note that, like other term measures, this does **not** take deleted
  /// documents into account. Returns `None` when there are no terms.
  fn get_max(&self) -> Result<Option<Cow<'_, BytesRef<Vec<u8>>>>> {
    let size = self.size()?;
    match size.cmp(&0) {
      std::cmp::Ordering::Equal => return Ok(None),
      std::cmp::Ordering::Greater => {
        // If ordinals are supported, the last ordinal gives the maximum term directly.
        let seek_result = (|| -> Result<Cow<'_, BytesRef<Vec<u8>>>> {
          let mut iterator = self.iterator()?;
          iterator.seek_exact_with_ord(size - 1)?;
          Ok(Cow::Owned(iterator.term()?.into_owned()))
        })();
        match seek_result {
          Ok(term) => return Ok(Some(term)),
          Err(error) if matches!(error.kind(), LuceneErrorKind::UnsupportedOperation(_)) => {},
          Err(error) => return Err(error),
        }
      },
      std::cmp::Ordering::Less => {},
    }
    // An unknown size or an unsupported ordinal seek requires a byte-wise search. Other
    // errors from the ordinal lookup propagate to the caller.
    let mut iterator = self.iterator()?;
    let v = iterator.next()?;
    // A filtered iterator may be empty even when the underlying dictionary is not.
    if v.is_none() {
      return Ok(None);
    }
    drop(v);

    let mut scratch = BytesRefBuilder::new();
    scratch.append_byte(0)?;
    // Extend the maximum prefix one unsigned byte at a time.
    loop {
      let mut low = 0;
      let mut high = 256;
      // Binary search for the largest byte whose prefix still has a ceiling term.
      while low != high {
        let mid = (((low + high) as u32) >> 1) as i32;
        scratch.set_byte_at(scratch.length() - 1, mid as u8);
        match iterator.seek_ceil(scratch.get_bytes_mut_ref())? {
          SeekStatus::End => {
            // This prefix is too high. If even a zero byte runs past the end, the prefix
            // without that byte is the maximum term.
            if mid == 0 {
              scratch.set_length(scratch.length() - 1);
              return Ok(Some(Cow::Owned(scratch.get_bytes_owner())));
            }
            high = mid;
          },
          _ => {
            // At least one term is greater than or equal to this prefix. Keep the byte when no
            // larger candidate remains.
            if low == mid {
              break;
            }
            low = mid;
          },
        }
      }

      // Fix this byte and search the next position.
      scratch.set_length(scratch.length() + 1);
      scratch.grow(scratch.length())?;
    }
  }

  /// Formats the implementation type, dictionary size, document count and aggregate frequencies.
  fn get_stats(&self) -> Result<String> {
    Ok(format!(
      "impl={},size={},docCount={},sumTotalTermFreq={},sumDocFreq={}",
      std::any::type_name::<Self>(),
      self.size()?,
      self.get_doc_count()?,
      self.get_sum_total_term_freq()?,
      self.get_sum_doc_freq()?
    ))
  }
}
impl<T> Terms for &T
where
  T: Terms,
{
  type TermsEnum = T::TermsEnum;

  fn iterator(&self) -> Result<Self::TermsEnum> {
    (**self).iterator()
  }

  type IntersectIter = T::IntersectIter;

  fn intersect(
    &self,
    compiled: &CompiledAutomaton,
    start_term: Option<&BytesRef<Vec<u8>>>,
  ) -> Result<Self::IntersectIter> {
    (**self).intersect(compiled, start_term)
  }

  fn default_intersect(
    &self,
    compiled: &CompiledAutomaton,
    start_term: Option<&BytesRef<Vec<u8>>>,
  ) -> Result<FilteredTermsEnum<Self::TermsEnum, AutomatonTermsEnum>>
  where
    Self: Sized,
  {
    (**self).default_intersect(compiled, start_term)
  }

  fn size(&self) -> Result<i64> {
    (**self).size()
  }

  fn get_sum_total_term_freq(&self) -> Result<i64> {
    (**self).get_sum_total_term_freq()
  }

  fn get_sum_doc_freq(&self) -> Result<i64> {
    (**self).get_sum_doc_freq()
  }

  fn get_doc_count(&self) -> Result<i32> {
    (**self).get_doc_count()
  }

  fn has_freqs(&self) -> bool {
    (**self).has_freqs()
  }

  fn has_offsets(&self) -> bool {
    (**self).has_offsets()
  }

  fn has_positions(&self) -> bool {
    (**self).has_positions()
  }

  fn has_payloads(&self) -> bool {
    (**self).has_payloads()
  }

  fn get_min(&self) -> Result<Option<Cow<'_, BytesRef<Vec<u8>>>>> {
    (**self).get_min()
  }

  fn get_max(&self) -> Result<Option<Cow<'_, BytesRef<Vec<u8>>>>> {
    (**self).get_max()
  }

  fn get_stats(&self) -> Result<String> {
    (**self).get_stats()
  }
}

impl<T> Terms for Rc<T>
where
  T: Terms,
{
  type TermsEnum = T::TermsEnum;

  fn iterator(&self) -> Result<Self::TermsEnum> {
    (**self).iterator()
  }

  type IntersectIter = T::IntersectIter;

  fn intersect(
    &self,
    compiled: &CompiledAutomaton,
    start_term: Option<&BytesRef<Vec<u8>>>,
  ) -> Result<Self::IntersectIter> {
    (**self).intersect(compiled, start_term)
  }

  fn default_intersect(
    &self,
    compiled: &CompiledAutomaton,
    start_term: Option<&BytesRef<Vec<u8>>>,
  ) -> Result<FilteredTermsEnum<Self::TermsEnum, AutomatonTermsEnum>>
  where
    Self: Sized,
  {
    (**self).default_intersect(compiled, start_term)
  }

  fn size(&self) -> Result<i64> {
    (**self).size()
  }

  fn get_sum_total_term_freq(&self) -> Result<i64> {
    (**self).get_sum_total_term_freq()
  }

  fn get_sum_doc_freq(&self) -> Result<i64> {
    (**self).get_sum_doc_freq()
  }

  fn get_doc_count(&self) -> Result<i32> {
    (**self).get_doc_count()
  }

  fn has_freqs(&self) -> bool {
    (**self).has_freqs()
  }

  fn has_offsets(&self) -> bool {
    (**self).has_offsets()
  }

  fn has_positions(&self) -> bool {
    (**self).has_positions()
  }

  fn has_payloads(&self) -> bool {
    (**self).has_payloads()
  }

  fn get_min(&self) -> Result<Option<Cow<'_, BytesRef<Vec<u8>>>>> {
    (**self).get_min()
  }

  fn get_max(&self) -> Result<Option<Cow<'_, BytesRef<Vec<u8>>>>> {
    (**self).get_max()
  }

  fn get_stats(&self) -> Result<String> {
    (**self).get_stats()
  }
}

impl<T> Terms for Arc<T>
where
  T: Terms,
{
  type TermsEnum = T::TermsEnum;

  fn iterator(&self) -> Result<Self::TermsEnum> {
    (**self).iterator()
  }

  type IntersectIter = T::IntersectIter;

  fn intersect(
    &self,
    compiled: &CompiledAutomaton,
    start_term: Option<&BytesRef<Vec<u8>>>,
  ) -> Result<Self::IntersectIter> {
    (**self).intersect(compiled, start_term)
  }

  fn default_intersect(
    &self,
    compiled: &CompiledAutomaton,
    start_term: Option<&BytesRef<Vec<u8>>>,
  ) -> Result<FilteredTermsEnum<Self::TermsEnum, AutomatonTermsEnum>>
  where
    Self: Sized,
  {
    (**self).default_intersect(compiled, start_term)
  }

  fn size(&self) -> Result<i64> {
    (**self).size()
  }

  fn get_sum_total_term_freq(&self) -> Result<i64> {
    (**self).get_sum_total_term_freq()
  }

  fn get_sum_doc_freq(&self) -> Result<i64> {
    (**self).get_sum_doc_freq()
  }

  fn get_doc_count(&self) -> Result<i32> {
    (**self).get_doc_count()
  }

  fn has_freqs(&self) -> bool {
    (**self).has_freqs()
  }

  fn has_offsets(&self) -> bool {
    (**self).has_offsets()
  }

  fn has_positions(&self) -> bool {
    (**self).has_positions()
  }

  fn has_payloads(&self) -> bool {
    (**self).has_payloads()
  }

  fn get_min(&self) -> Result<Option<Cow<'_, BytesRef<Vec<u8>>>>> {
    (**self).get_min()
  }

  fn get_max(&self) -> Result<Option<Cow<'_, BytesRef<Vec<u8>>>>> {
    (**self).get_max()
  }

  fn get_stats(&self) -> Result<String> {
    (**self).get_stats()
  }
}

/// Returns the [`Terms`] for the field, or [`EmptyTerms`] if the reader has none.
///
/// # Errors
///
/// Returns an error if an I/O error occurs.
pub(crate) fn get_terms<LR>(reader: &LR, field: &str) -> Result<TermsEnum2Type<LR::Terms>>
where
  LR: LeafReader,
{
  let terms = reader.terms(field)?;
  match terms {
    Some(t) => Ok(TermsWithEmpty::Terms(t)),
    None => Ok(TermsWithEmpty::Empty(EmptyTerms)),
  }
}

pub type TermsEnum2Type<T> = TermsWithEmpty<T>;

pub enum TermsWithEmpty<T> {
  Terms(T),
  /// An empty term dictionary, used when there are no terms to enumerate.
  Empty(EmptyTerms),
}

impl<T> Terms for TermsWithEmpty<T>
where
  T: Terms,
{
  type TermsEnum = TermsEnumWithUnsupportedPostingsAndAttributesWithEmpty<T::TermsEnum>;

  fn iterator(&self) -> Result<Self::TermsEnum> {
    match self {
      Self::Terms(terms) => terms
        .iterator()
        .map(TermsEnumWithUnsupportedPostingsAndAttributesWithEmpty::WithPostingsAndAttributes),
      Self::Empty(terms) => terms
        .iterator()
        .map(TermsEnumWithUnsupportedPostingsAndAttributesWithEmpty::WithoutPostingsAndAttributes),
    }
  }

  type IntersectIter =
    TermsEnumWithUnsupportedPostingsAndAttributesWithEmptyIntersect<T::IntersectIter>;

  fn intersect(
    &self,
    compiled: &CompiledAutomaton,
    start_term: Option<&BytesRef<Vec<u8>>>,
  ) -> Result<Self::IntersectIter> {
    match self {
      Self::Terms(terms) => terms
        .intersect(compiled, start_term)
        .map(
          TermsEnumWithUnsupportedPostingsAndAttributesWithEmptyIntersect::WithPostingsAndAttributes,
        ),
      Self::Empty(terms) => terms
        .intersect(compiled, start_term)
        .map(
          TermsEnumWithUnsupportedPostingsAndAttributesWithEmptyIntersect::WithoutPostingsAndAttributes,
        ),
    }
  }

  fn size(&self) -> Result<i64> {
    match self {
      Self::Terms(terms) => terms.size(),
      Self::Empty(terms) => terms.size(),
    }
  }

  fn get_sum_total_term_freq(&self) -> Result<i64> {
    match self {
      Self::Terms(terms) => terms.get_sum_total_term_freq(),
      Self::Empty(terms) => terms.get_sum_total_term_freq(),
    }
  }

  fn get_sum_doc_freq(&self) -> Result<i64> {
    match self {
      Self::Terms(terms) => terms.get_sum_doc_freq(),
      Self::Empty(terms) => terms.get_sum_doc_freq(),
    }
  }

  fn get_doc_count(&self) -> Result<i32> {
    match self {
      Self::Terms(terms) => terms.get_doc_count(),
      Self::Empty(terms) => terms.get_doc_count(),
    }
  }

  fn has_freqs(&self) -> bool {
    match self {
      Self::Terms(terms) => terms.has_freqs(),
      Self::Empty(terms) => terms.has_freqs(),
    }
  }

  fn has_offsets(&self) -> bool {
    match self {
      Self::Terms(terms) => terms.has_offsets(),
      Self::Empty(terms) => terms.has_offsets(),
    }
  }

  fn has_positions(&self) -> bool {
    match self {
      Self::Terms(terms) => terms.has_positions(),
      Self::Empty(terms) => terms.has_positions(),
    }
  }

  fn has_payloads(&self) -> bool {
    match self {
      Self::Terms(terms) => terms.has_payloads(),
      Self::Empty(terms) => terms.has_payloads(),
    }
  }

  fn get_min(&self) -> Result<Option<Cow<'_, BytesRef<Vec<u8>>>>> {
    match self {
      Self::Terms(terms) => terms.get_min(),
      Self::Empty(terms) => terms.get_min(),
    }
  }

  fn get_max(&self) -> Result<Option<Cow<'_, BytesRef<Vec<u8>>>>> {
    match self {
      Self::Terms(terms) => terms.get_max(),
      Self::Empty(terms) => terms.get_max(),
    }
  }

  fn get_stats(&self) -> Result<String> {
    match self {
      Self::Terms(terms) => terms.get_stats(),
      Self::Empty(terms) => terms.get_stats(),
    }
  }
}

#[derive(Default)]
pub struct EmptyTerms;
impl Terms for EmptyTerms {
  type TermsEnum = EmptyTermsEnum;

  fn iterator(&self) -> Result<Self::TermsEnum> {
    Ok(EmptyTermsEnum)
  }

  type IntersectIter
    = FilteredTermsEnum<Self::TermsEnum, AutomatonTermsEnum>
  where
    Self::TermsEnum: BytesRefIterator,
    AutomatonTermsEnum: FilteredTermsEnumBase;

  fn intersect(
    &self,
    compiled: &CompiledAutomaton,
    start_term: Option<&BytesRef<Vec<u8>>>,
  ) -> Result<Self::IntersectIter> {
    self.default_intersect(compiled, start_term)
  }

  fn size(&self) -> Result<i64> {
    Ok(0)
  }

  fn get_sum_total_term_freq(&self) -> Result<i64> {
    Ok(0)
  }

  fn get_sum_doc_freq(&self) -> Result<i64> {
    Ok(0)
  }

  fn get_doc_count(&self) -> Result<i32> {
    Ok(0)
  }

  fn has_freqs(&self) -> bool {
    false
  }

  fn has_offsets(&self) -> bool {
    false
  }

  fn has_positions(&self) -> bool {
    false
  }

  fn has_payloads(&self) -> bool {
    false
  }
}

macro_rules! either_terms {
    ($vis:vis $name:ident => { te: $te:ident, ie: $ie:ident } { $( $Variant:ident : $T:ident ),+ $(,)? }) => {
        $vis enum $name<$( $T ),+> {
            $( $Variant($T), )+
        }

        impl<$( $T ),+> Terms for $name<$( $T ),+>
        where
            $( $T: Terms ),+
        {
            type TermsEnum     = $te<$( <$T as Terms>::TermsEnum ),+>;
            type IntersectIter = $ie<$( <$T as Terms>::IntersectIter ),+>;


            fn iterator(&self) -> Result<Self::TermsEnum> {
                match self {
                    $(
                        Self::$Variant(inner) => {
                            let it = inner.iterator()?;
                            Ok($te::$Variant(it))
                        }
                    ),+
                }
            }
            fn intersect(
                &self,
                ca: &CompiledAutomaton,
                start: Option<&BytesRef<Vec<u8>>>
            ) -> Result<Self::IntersectIter> {
                match self {
                    $(
                        Self::$Variant(inner) => {
                            let it = inner.intersect(ca, start)?;
                            Ok($ie::$Variant(it))
                        }
                    ),+
                }
            }

            fn size(&self) -> Result<i64> {
                match self { $( Self::$Variant(inner) => inner.size(), )+ }
            }

            fn get_doc_count(&self) -> Result<i32> {
                match self { $( Self::$Variant(inner) => inner.get_doc_count(), )+ }
            }

            fn get_sum_doc_freq(&self) -> Result<i64> {
                match self { $( Self::$Variant(inner) => inner.get_sum_doc_freq(), )+ }
            }

            fn get_sum_total_term_freq(&self) -> Result<i64> {
                match self { $( Self::$Variant(inner) => inner.get_sum_total_term_freq(), )+ }
            }


            fn has_freqs(&self) -> bool {
                match self { $( Self::$Variant(inner) => inner.has_freqs(), )+ }
            }

            fn has_offsets(&self) -> bool {
                match self { $( Self::$Variant(inner) => inner.has_offsets(), )+ }
            }

            fn has_positions(&self) -> bool {
                match self { $( Self::$Variant(inner) => inner.has_positions(), )+ }
            }

            fn has_payloads(&self) -> bool {
                match self { $( Self::$Variant(inner) => inner.has_payloads(), )+ }
            }

            fn get_min(&self) -> Result<Option<Cow<'_, BytesRef<Vec<u8>>>>> {
                match self { $( Self::$Variant(inner) => inner.get_min(), )+ }
            }

            fn get_max(&self) -> Result<Option<Cow<'_, BytesRef<Vec<u8>>>>> {
                match self { $( Self::$Variant(inner) => inner.get_max(), )+ }
            }

            fn get_stats(&self) -> Result<String> {
                match self { $( Self::$Variant(inner) => inner.get_stats(), )+ }
            }
        }
    };
}
either_terms!(
    pub TermsEnum2
    => { te: TermsEnumEnum2, ie: TermsEnumEnum2 }
    { A:A,B:B}
);
pub type TermsTE<T> = <T as Terms>::TermsEnum;
pub type TermsIntersect<T> = <T as Terms>::IntersectIter;

pub type TermsPosting<T> = <TermsTE<T> as TermsEnum>::PostingsEnum;
pub type TermsIntersectPosting<T> = <TermsIntersect<T> as TermsEnum>::PostingsEnum;
