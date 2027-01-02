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
use super::super::SharedBytes;
use crate::core::analysis::character::Character;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::index::BytesRef;
use crate::core::store::dummy::dummy_index_output::DummyIndexOutput;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::fst_impl::byte_sequence_outputs::ByteSequenceOutputs;
use crate::core::util::fst_impl::fst::{Arc as FstArc, FST, InputType};
use crate::core::util::fst_impl::fst_compiler::Builder as FSTCompilerBuilder;
use crate::core::util::fst_impl::outputs::Outputs;
use crate::core::util::fst_impl::reverse_bytes_reader::ReverseBytesReader;
use crate::core::util::ints_ref_builder::IntsRefBuilder;
use std::collections::{BTreeMap, btree_map::Entry};
use std::sync::Arc;

type Output = BytesRef<Arc<Vec<u8>>>;
type Reader = ReverseBytesReader<Arc<Vec<u8>>>;

/// Replaces whole terms found in a [`StemmerOverrideMap`] and marks the results as keywords.
/// Place this filter before a stemmer that honors the keyword attribute. Terms already marked as
/// keywords pass through unchanged.
pub struct StemmerOverrideFilter<T> {
  base: TokenFilterBase<T>,
  dictionary: StemmerOverrideMap,
  fst_reader: Option<Reader>,
  scratch_arc: FstArc<Output>,
}

impl<T: TokenStream> StemmerOverrideFilter<T> {
  /// Creates a filter with its own FST cursor and scratch arc. Clones of the dictionary share the
  /// compiled bytes.
  pub fn new(mut input: T, dictionary: StemmerOverrideMap) -> Self {
    let att = input.get_attribute_source_mut();
    att.ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    att.ensure_keyword_attribute();
    let fst_reader = dictionary.get_bytes_reader();
    Self {
      base: TokenFilterBase::new(input),
      dictionary,
      fst_reader,
      scratch_arc: FstArc::with_outputs(None, None),
    }
  }
}

impl<T: TokenStream> TokenStream for StemmerOverrideFilter<T> {
  type Attrs = T::Attrs;
  #[inline]
  fn increment_token(&mut self) -> Result<bool> {
    if !self.base.input.increment_token()? {
      return Ok(false);
    }
    // An empty dictionary has no reader. Forward the input without inspecting the keyword flag.
    let Some(reader) = &mut self.fst_reader else {
      return Ok(true);
    };
    let att = self.base.get_attribute_source_mut();
    // Preserve any protection or replacement applied by an earlier filter.
    if !att.is_keyword()? {
      let (len, buf) = att.char_term_buffer()?;
      if let Some(stem) = self
        .dictionary
        .get(&buf[..len], &mut self.scratch_arc, reader)?
      {
        // An accepted key with no output bytes explicitly replaces the term with an empty string.
        let bytes = stem.as_ref().map_or(&[][..], BytesRef::as_byte_slice);
        let text =
          std::str::from_utf8(bytes).map_err(|e| LuceneError::illegal_state(e.to_string()))?;
        att.set_empty()?.append_str(Some(text))?;
        att.set_keyword(true)?;
      }
    }
    Ok(true)
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()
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

impl<T: TokenStream> TokenFilter for StemmerOverrideFilter<T> {}

impl<T: TokenStream> Closeable for StemmerOverrideFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

/// Read-only FST keyed by Unicode code points with UTF-8 replacements. Case-insensitive lookup
/// lowercases each input scalar using the same simple mapping as [`Builder::add`].
#[derive(Clone, Default)]
pub struct StemmerOverrideMap {
  fst: Option<Arc<FST<ByteSequenceOutputs, SharedBytes>>>,
  ignore_case: bool,
}

impl StemmerOverrideMap {
  /// Returns an independent cursor for [`Self::get`], or `None` if the dictionary has no entries.
  pub fn get_bytes_reader(&self) -> Option<Reader> {
    self
      .fst
      .as_ref()
      .map(|fst| ReverseBytesReader::new(Arc::clone(&fst.fst_reader.0)))
  }

  /// Looks up the entire term using a scratch arc and a reader from this map. Returns `None` for
  /// a miss, `Some(None)` for an empty replacement, or `Some(Some(bytes))` for a nonempty
  /// replacement.
  pub fn get(
    &self,
    buffer: &[char],
    scratch_arc: &mut FstArc<Output>,
    reader: &mut Reader,
  ) -> Result<Option<Option<Output>>> {
    let Some(fst) = &self.fst else {
      return Ok(None);
    };
    let mut pending_output = None;
    fst.get_first_arc(scratch_arc);
    for &ch in buffer {
      let label = if self.ignore_case {
        Character::to_lower_case(ch)
      } else {
        ch
      };
      if fst
        .find_target_arc_impl(label as i32, None, scratch_arc, reader)?
        .is_none()
      {
        return Ok(None);
      }
      // The FST can distribute the replacement across several arcs. Accumulate their outputs in
      // traversal order.
      fst
        .outputs
        .add_assign(&mut pending_output, &mut scratch_arc.output);
    }
    // A prefix of a longer key is a match only when its last arc is final. Include any output
    // stored on that final transition.
    if scratch_arc.is_final() {
      fst
        .outputs
        .add_assign(&mut pending_output, &mut scratch_arc.next_final_output);
      return Ok(Some(pending_output));
    }
    Ok(None)
  }
}

/// Collects unique mappings in code point order. The first value for a key wins.
#[derive(Default)]
pub struct Builder {
  entries: BTreeMap<String, String>,
  ignore_case: bool,
}

impl Builder {
  /// Creates an empty case-sensitive dictionary builder.
  pub fn new() -> Self {
    Self::default()
  }
  /// Optionally lowercases keys on insertion and lookup. Replacement text retains its original
  /// case.
  pub fn with_ignore_case(ignore_case: bool) -> Self {
    Self {
      ignore_case,
      ..Self::default()
    }
  }
  /// Adds a mapping and returns `true` if the key was new. Duplicate keys after case conversion
  /// leave the first replacement intact.
  pub fn add(&mut self, input: &str, output: &str) -> bool {
    let key = if self.ignore_case {
      input.chars().map(Character::to_lower_case).collect()
    } else {
      input.to_owned()
    };
    if let Entry::Vacant(slot) = self.entries.entry(key) {
      slot.insert(output.to_owned());
      return true;
    }
    false
  }

  /// Consumes the mappings in sorted key order and compiles a shared dictionary. An empty builder
  /// produces a map with no FST.
  pub fn build(self) -> Result<StemmerOverrideMap> {
    let mut compiler =
      FSTCompilerBuilder::<_, DummyIndexOutput>::new(InputType::Byte4, ByteSequenceOutputs)
        .build()?;
    let mut scratch = IntsRefBuilder::new();
    for (input, output) in self.entries {
      scratch.clear();
      for ch in input.chars() {
        scratch.append(ch as i32)?;
      }
      // The FST represents the empty byte sequence by its no-output value. The final arc still
      // records that the key was present.
      let bytes = (!output.is_empty()).then(|| BytesRef::from_bytes(Arc::new(output.into_bytes())));
      compiler.add(scratch.get(), bytes)?;
    }
    let fst = if let Some(metadata) = compiler.compile()? {
      let store = SharedBytes::from_output(compiler.get_fst_reader()?)?;
      Some(Arc::new(FST::new(metadata, store)))
    } else {
      None
    };
    Ok(StemmerOverrideMap {
      fst,
      ignore_case: self.ignore_case,
    })
  }
}
