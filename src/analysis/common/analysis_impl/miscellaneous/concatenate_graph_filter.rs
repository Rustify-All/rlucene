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
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_attributes::packed_token_attribute_impl::PackedTokenAttribute;
use crate::core::analysis::token_attributes::term_to_bytes_ref_attribute::TermToBytesRefAttribute;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::analysis::token_stream_to_automaton::{HOLE, POS_SEP, TokenStreamToAutomaton};
use crate::core::index::BytesRef;
use crate::core::index::bytes_ref_builder::BytesRefBuilder;
use crate::core::util::attribute::Attribute;
use crate::core::util::attribute_impl::AttributeImpl;
use crate::core::util::attribute_source::{
  AttributeBinding, AttributeKey, AttributeSource, Attributes,
};
use crate::core::util::automation::automaton::Automaton;
use crate::core::util::automation::limited_finite_strings_iterator::LimitedFiniteStringsIteratorImpl;
use crate::core::util::automation::operations::Operations;
use crate::core::util::automation::transition::Transition;
use crate::core::util::automation::transition_accessor::TransitionAccessor;
use crate::core::util::clone::TryClone;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::fst_impl::util::Util;
use std::borrow::Cow;

/// Position separator label used internally by the token automaton.
pub const SEP_LABEL: i32 = POS_SEP;
/// Default bound on determinization work and the number of emitted strings.
pub const DEFAULT_MAX_GRAPH_EXPANSIONS: i32 = Operations::DEFAULT_DETERMINIZE_WORK_LIMIT as i32;
/// Default separator between terms, the ASCII unit separator U+001F.
pub const DEFAULT_TOKEN_SEPARATOR: Option<char> = Some(SEP_LABEL as u8 as char);
/// By default, keep a separator between adjacent terms.
pub const DEFAULT_PRESERVE_SEP: bool = true;
/// By default, retain missing positions as gaps between terms.
pub const DEFAULT_PRESERVE_POSITION_INCREMENTS: bool = true;

/// Joins the terms on each accepted path through the token graph. For example, alternatives `red`
/// and `blue` followed by `car` yield `red car` and `blue car` with a space separator. The first
/// output advances the position and the others are stacked there.
///
/// The first call to `increment_token` consumes the entire input. Output tokens use independent
/// attributes and span offset zero through the final input offset. Term bytes are always
/// available. Request a character term before reset to also receive decoded text.
pub struct ConcatenateGraphFilter<T> {
  attr: Attributes,
  input_token_stream: T,
  token_separator: Option<char>,
  preserve_position_increments: bool,
  max_graph_expansions: i32,
  finite_strings: Option<LimitedFiniteStringsIteratorImpl<Automaton>>,
  char_term_attribute: bool,
  was_reset: bool,
  end_offset: i32,
}
impl<T: TokenStream> ConcatenateGraphFilter<T> {
  /// Uses the default separator, preserves position gaps and limits expansion to
  /// [`DEFAULT_MAX_GRAPH_EXPANSIONS`].
  pub fn new(input_token_stream: T) -> Self {
    Self::with_options(
      input_token_stream,
      DEFAULT_TOKEN_SEPARATOR,
      DEFAULT_PRESERVE_POSITION_INCREMENTS,
      DEFAULT_MAX_GRAPH_EXPANSIONS,
    )
  }
  /// Joins terms with an optional ASCII separator. A missing position produces adjacent
  /// separators when increments are preserved. With `None`, terms are joined directly.
  ///
  /// Use a positive `max_graph_expansions` to bound both the work of determinization and the
  /// number of strings the iterator returns. Separator validation takes place during graph
  /// conversion.
  pub fn with_options(
    input_token_stream: T,
    token_separator: Option<char>,
    preserve_position_increments: bool,
    max_graph_expansions: i32,
  ) -> Self {
    // The first increment consumes the entire input, so the output has its own attributes.
    // Register the byte builder first so it supplies TermToBytesRef even with CharTerm.
    let mut attr = Attributes::new();
    attr.add_attribute_impl(
      BytesRefBuilderTermAttributeImpl::new(),
      [
        AttributeBinding::custom::<BytesRefBuilderTermAttributeImpl>(),
        AttributeBinding::term_to_bytes_ref(),
      ],
    );
    attr.ensure_packed_token_attributes(&[AttributeKey::PositionIncrement, AttributeKey::Offset]);
    Self {
      attr,
      input_token_stream,
      token_separator,
      preserve_position_increments,
      max_graph_expansions,
      finite_strings: None,
      char_term_attribute: false,
      was_reset: false,
      end_offset: 0,
    }
  }
  /// Selects the default unit separator when `preserve_sep` is true and direct concatenation
  /// otherwise.
  pub fn with_preserve_sep(
    input_token_stream: T,
    preserve_sep: bool,
    preserve_position_increments: bool,
    max_graph_expansions: i32,
  ) -> Self {
    Self::with_options(
      input_token_stream,
      if preserve_sep {
        DEFAULT_TOKEN_SEPARATOR
      } else {
        None
      },
      preserve_position_increments,
      max_graph_expansions,
    )
  }
}
impl<T: TokenStream> TokenStream for ConcatenateGraphFilter<T> {
  type Attrs = Attributes;
  fn reset(&mut self) -> Result<()> {
    self.default_reset()?;
    // Only decode the term bytes when a character term is present.
    self.char_term_attribute = self.attr.has_attribute(AttributeKey::CharTerm);
    debug_assert!(
      self
        .attr
        .get_attribute::<BytesRefBuilderTermAttributeImpl>(AttributeKey::TermToBytesRef)
        .is_some()
    );
    self.was_reset = true;
    Ok(())
  }
  fn increment_token(&mut self) -> Result<bool> {
    if self.finite_strings.is_none() {
      if !self.was_reset {
        return Err(LuceneError::illegal_state(
          "reset() missing before incrementToken",
        ));
      }
      // Lazily consume the input through end(), leaving close() to the caller.
      let automaton = self.to_automaton()?;
      self.finite_strings = Some(LimitedFiniteStringsIteratorImpl::new(
        automaton,
        self.max_graph_expansions,
      )?);
      self.end_offset = self
        .input_token_stream
        .get_attribute_source()
        .end_offset()?;
    }
    let finite_strings = self
      .finite_strings
      .as_mut()
      .ok_or_else(|| LuceneError::illegal_state("missing finite strings iterator"))?;
    // next() borrows the iterator's buffer, so read the count before advancing.
    let previous_count = finite_strings.size();
    let Some(string) = finite_strings.next()? else {
      return Ok(false);
    };

    self.attr.clear_attributes()?;
    let (bytes_att, token) = self
      .attr
      .get_attributes_mut::<BytesRefBuilderTermAttributeImpl, PackedTokenAttribute>(
        AttributeKey::TermToBytesRef,
        AttributeKey::PositionIncrement,
      )
      .ok_or_else(|| LuceneError::illegal_state("missing concatenated token attributes"))?;
    if previous_count > 0 {
      token.set_position_increment(0)?; // Stack all paths after the first.
    }
    token.set_offset(0, self.end_offset)?;

    // Write the labels directly into the reusable byte attribute. Decoding a second
    // representation is necessary only if the caller requested text.
    Util::write_bytes_ref(string.as_ref(), bytes_att.builder())?;
    if self.char_term_attribute {
      token.set_length(0)?;
      token.append_str(Some(bytes_att.to_utf16()?))?;
    }
    Ok(true)
  }
  fn end(&mut self) -> Result<()> {
    self.default_end()?;
    if self.finite_strings.is_none() {
      // The input still needs end() if increment_token() never consumed it.
      self.input_token_stream.end()?;
    }
    if self.end_offset != -1 {
      self.attr.set_offset(0, self.end_offset)?;
    }
    Ok(())
  }
  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.input_token_stream.set_reader(input)
  }
  fn get_attribute_source(&self) -> &Attributes {
    &self.attr
  }
  fn get_attribute_source_mut(&mut self) -> &mut Attributes {
    &mut self.attr
  }
}
impl<T: TokenStream> Closeable for ConcatenateGraphFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.input_token_stream.close()?;
    self.finite_strings = None;
    self.was_reset = false;
    self.end_offset = -1;
    Ok(())
  }
}
impl<T: TokenStream> ConcatenateGraphFilter<T> {
  /// Consumes the input and returns a deterministic automaton over the concatenated bytes. The
  /// caller still owns the stream and must close it.
  pub fn to_automaton(&mut self) -> Result<Automaton> {
    self.to_automaton_with_unicode(false)
  }

  /// Builds the path automaton with one label per Unicode scalar when `unicode_aware` is enabled.
  /// The default byte mode can also represent terms that are not valid UTF-8.
  pub fn to_automaton_with_unicode(&mut self, unicode_aware: bool) -> Result<Automaton> {
    let configure = |tsta: &mut TokenStreamToAutomaton| {
      tsta.set_preserve_position_increments(self.preserve_position_increments);
      tsta.set_unicode_arcs(unicode_aware);
    };
    let automaton = if let Some(separator) = self.token_separator {
      let mut tsta = EscapingTokenStreamToAutomaton::new(separator)?;
      configure(&mut tsta.base);
      tsta.to_automaton(&mut self.input_token_stream)?
    } else {
      // Without a separator no input byte needs escaping.
      let mut tsta = TokenStreamToAutomaton::new();
      configure(&mut tsta);
      tsta.to_automaton(&mut self.input_token_stream)?
    };

    // Removing separators and holes can create competing paths with the same spelling.
    // Determinize after rewriting those transitions.
    let automaton = Self::replace_sep(&automaton, self.token_separator)?;
    if let Cow::Owned(result) =
      Operations::determinize(&automaton, self.max_graph_expansions.max(0) as usize)?
    {
      Ok(result)
    } else {
      Ok(automaton)
    }
  }
}

/// Escapes each occurrence of the separator byte by doubling it.
struct EscapingTokenStreamToAutomaton {
  base: TokenStreamToAutomaton,
  sep_label: u8,
}
impl EscapingTokenStreamToAutomaton {
  fn new(sep_label: char) -> Result<Self> {
    if !sep_label.is_ascii() {
      return Err(LuceneError::illegal_argument(
        "token separator must be an ASCII character",
      ));
    }
    Ok(Self {
      base: TokenStreamToAutomaton::new(),
      sep_label: sep_label as u8,
    })
  }

  fn to_automaton<T: TokenStream + ?Sized>(&self, input: &mut T) -> Result<Automaton> {
    let mut spare = Vec::new();
    self
      .base
      .to_automaton_with_change(input, &mut spare, |spare, term| {
        self.change_token(term, spare)
      })
  }

  fn change_token<'a>(&self, input: &'a [u8], spare: &'a mut Vec<u8>) -> &'a [u8] {
    // A term without a separator is already escaped.
    let Some(first) = input.iter().position(|&b| b == self.sep_label) else {
      return input;
    };
    spare.clear();
    spare.extend_from_slice(&input[..first]);
    for &b in &input[first..] {
      if b == self.sep_label {
        spare.push(self.sep_label);
      }
      spare.push(b);
    }
    spare
  }
}
impl<T> ConcatenateGraphFilter<T> {
  /// Copies the states and accepting flags, then replaces the internal separators with the
  /// requested label or an epsilon transition. Holes consume no label.
  fn replace_sep(a: &Automaton, token_separator: Option<char>) -> Result<Automaton> {
    let mut result = Automaton::new();
    let num_states = a.get_num_states();
    for s in 0..num_states {
      result.create_state()?;
      result.set_accept(s, a.is_accept(s));
    }
    // Reverse topological order lets us copy epsilon destinations in a single pass.
    let mut t = Transition::default();
    let topo_sort_states = Operations::topo_sort_states(a)?;
    for &state in topo_sort_states.iter().rev() {
      let count = a.init_transition(state, &mut t);
      for _ in 0..count {
        a.get_next_transition(&mut t)?;
        if t.min == POS_SEP {
          debug_assert_eq!(t.max, POS_SEP);
          if let Some(separator) = token_separator {
            result.add_transition_label(state, t.dest, separator as i32)?;
          } else {
            result.add_epsilon(state, t.dest)?;
          }
        } else if t.min == HOLE {
          debug_assert_eq!(t.max, HOLE);
          // With separators enabled, the two surrounding markers now delimit an empty position.
          // Without separators the gap disappears.
          result.add_epsilon(state, t.dest)?;
        } else {
          result.add_transition(state, t.dest, t.min, t.max)?;
        }
      }
    }
    result.finish_state()?;
    Ok(result)
  }
}

/// Provides direct access to the concatenated term bytes and their decoded text.
pub trait BytesRefBuilderTermAttribute: TermToBytesRefAttribute {
  /// Returns the reusable builder that supplies the current term bytes.
  fn builder(&mut self) -> &mut BytesRefBuilder<Vec<u8>>;
  /// Validates the current term as UTF-8 and borrows it as a Rust string for the character
  /// attribute.
  fn to_utf16(&self) -> Result<&str>;
}

/// Owns the byte builder shared by the custom term attribute and the term-bytes interface.
#[derive(Default)]
pub struct BytesRefBuilderTermAttributeImpl {
  bytes: BytesRefBuilder<Vec<u8>>,
}
impl BytesRefBuilderTermAttributeImpl {
  /// Creates an empty term builder.
  pub fn new() -> Self {
    Self::default()
  }
}
impl BytesRefBuilderTermAttribute for BytesRefBuilderTermAttributeImpl {
  fn builder(&mut self) -> &mut BytesRefBuilder<Vec<u8>> {
    &mut self.bytes
  }
  fn to_utf16(&self) -> Result<&str> {
    // Rust's character term accepts UTF-8 directly.
    Ok(std::str::from_utf8(
      self.bytes.get_bytes_ref().as_byte_slice(),
    )?)
  }
}
impl TermToBytesRefAttribute for BytesRefBuilderTermAttributeImpl {
  fn get_bytes_ref(&mut self) -> Result<Option<&BytesRef<Vec<u8>>>> {
    Ok(Some(self.bytes.get_bytes_ref()))
  }
}
impl Attribute for BytesRefBuilderTermAttributeImpl {
  #[cfg(any(test, debug_assertions))]
  fn get_attribute_name(&self) -> Result<&std::collections::HashSet<String>> {
    static NAMES: std::sync::LazyLock<std::collections::HashSet<String>> =
      std::sync::LazyLock::new(|| {
        [
          "BytesRefBuilderTermAttribute".to_owned(),
          <BytesRefBuilderTermAttributeImpl as TermToBytesRefAttribute>::ATTRIBUTE_NAME.to_owned(),
        ]
        .into_iter()
        .collect()
      });
    Ok(&NAMES)
  }
}
impl AttributeImpl for BytesRefBuilderTermAttributeImpl {
  fn clear(&mut self) {
    self.bytes.clear();
  }
  type AttributeImpl = Self;
  fn copy_to(&self, other: &mut Self) -> Result<()> {
    other.bytes.copy_bytes_from_ref(self.bytes.get_bytes_ref())
  }
}
impl TryClone for BytesRefBuilderTermAttributeImpl {
  fn try_clone(&self) -> Result<Self> {
    let mut other = Self::new();
    self.copy_to(&mut other)?;
    Ok(other)
  }
}
