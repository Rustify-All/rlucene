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
use crate::core::analysis::analyzer::Analyzer;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::index::BytesRef;
use crate::core::store::byte_array_data_output::ByteArrayDataOutput;
use crate::core::store::data_output::DataOutput;
use crate::core::store::dummy::dummy_index_output::DummyIndexOutput;
use crate::core::util::IOUtils;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::byte_block_pool::ByteBlockPool;
use crate::core::util::bytes_ref_hash::{BytesRefHash, DirectBytesStartArray};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::core::util::error::parse::Parse;
use crate::core::util::fst_impl::byte_sequence_outputs::ByteSequenceOutputs;
use crate::core::util::fst_impl::fst::{FST, InputType};
use crate::core::util::fst_impl::fst_compiler::Builder as FSTCompilerBuilder;
use crate::core::util::fst_impl::util::Util;
use crate::core::util::ints_ref_builder::IntsRefBuilder;
use smallvec::SmallVec;
use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead, BufReader, Read};
use std::sync::Arc;

/// Separates the tokens of a multi-word synonym.
pub const WORD_SEPARATOR: char = '\0';

/// Maps a sequence of tokens to a list of output phrases. An empty map has no FST.
pub struct SynonymMap {
  pub fst: Option<Arc<FST<ByteSequenceOutputs, SharedBytes>>>,
  pub words: BytesRefHash<DirectBytesStartArray>,
  pool: ByteBlockPool,
  pub max_horizontal_context: usize,
}
impl SynonymMap {
  pub fn new(
    fst: Option<Arc<FST<ByteSequenceOutputs, SharedBytes>>>,
    words: BytesRefHash<DirectBytesStartArray>,
    pool: ByteBlockPool,
    max_horizontal_context: usize,
  ) -> Self {
    Self {
      fst,
      words,
      pool,
      max_horizontal_context,
    }
  }

  /// Borrow an output phrase by ordinal from the map's byte pool.
  pub fn word(&self, ordinal: i32) -> Result<&str> {
    if ordinal < 0 || ordinal as usize >= self.words.size() {
      return Err(LuceneError::illegal_argument(format!(
        "invalid synonym ordinal: {ordinal}"
      )));
    }
    let pos = self.words.get(ordinal, &self.pool)?;
    let block = self.pool.get_buffer(pos.block_index);
    Ok(std::str::from_utf8(
      &block[pos.offset..pos.offset + pos.length],
    )?)
  }
}

/// Builds a synonym map. When deduplication is enabled, only the first
/// occurrence of an output for a given input is kept.
pub struct Builder {
  working_set: HashMap<String, MapEntry>,
  words: BytesRefHash<DirectBytesStartArray>,
  pool: ByteBlockPool,
  max_horizontal_context: usize,
  dedup: bool,
}
#[derive(Default)]
struct MapEntry {
  include_orig: bool,
  ords: SmallVec<i32, 1>,
}
impl Builder {
  pub fn new() -> Result<Self> {
    Self::with_dedup(true)
  }
  pub fn with_dedup(dedup: bool) -> Result<Self> {
    Ok(Self {
      working_set: HashMap::new(),
      words: BytesRefHash::new()?,
      pool: ByteBlockPool::default(),
      max_horizontal_context: 0,
      dedup,
    })
  }
  pub fn join<'a, S: AsRef<str>>(words: &[S], reuse: &'a mut String) -> &'a str {
    reuse.clear();
    for word in words {
      if !reuse.is_empty() {
        reuse.push(WORD_SEPARATOR);
      }
      reuse.push_str(word.as_ref());
    }
    reuse
  }
  fn has_holes(chars: &str) -> bool {
    chars.contains("\0\0") || chars.starts_with(WORD_SEPARATOR) || chars.ends_with(WORD_SEPARATOR)
  }
  fn add_with_counts(
    &mut self,
    input: &str,
    num_input_words: usize,
    output: &str,
    num_output_words: usize,
    include_orig: bool,
  ) -> Result<()> {
    if num_input_words == 0 {
      return Err(LuceneError::illegal_argument(
        "numInputWords must be > 0 (got 0)",
      ));
    }
    if input.is_empty() {
      return Err(LuceneError::illegal_argument(
        "input.length must be > 0 (got 0)",
      ));
    }
    if num_output_words == 0 {
      return Err(LuceneError::illegal_argument(
        "numOutputWords must be > 0 (got 0)",
      ));
    }
    if output.is_empty() {
      return Err(LuceneError::illegal_argument(
        "output.length must be > 0 (got 0)",
      ));
    }
    debug_assert!(!Self::has_holes(input), "input has holes: {input}");
    debug_assert!(!Self::has_holes(output), "output has holes: {output}");
    let bytes = BytesRef {
      bytes: output.as_bytes(),
      offset: 0,
      length: output.len(),
    };
    let mut ord = self.words.add(&bytes, &mut self.pool)?;
    if ord < 0 {
      ord = -ord - 1;
    }
    // Only copy the key when it is first added to the working set.
    let entry = if let Some(entry) = self.working_set.get_mut(input) {
      entry
    } else {
      self.working_set.entry(input.to_owned()).or_default()
    };
    entry.ords.push(ord);
    entry.include_orig |= include_orig;
    self.max_horizontal_context = self
      .max_horizontal_context
      .max(num_input_words)
      .max(num_output_words);
    Ok(())
  }
  fn count_words(chars: &str) -> usize {
    1 + chars.bytes().filter(|b| *b == 0).count()
  }
  /// Both phrases must have nonempty tokens separated by WORD_SEPARATOR.
  pub fn add(&mut self, input: &str, output: &str, include_orig: bool) -> Result<()> {
    self.add_with_counts(
      input,
      Self::count_words(input),
      output,
      Self::count_words(output),
      include_orig,
    )
  }
  pub fn build(self) -> Result<SynonymMap> {
    let mut fst_compiler =
      FSTCompilerBuilder::<_, DummyIndexOutput>::new(InputType::Byte4, ByteSequenceOutputs)
        .build()?;
    let mut dedup_set = self.dedup.then(HashSet::new);
    // UTF-8 order is code point order, as required by the BYTE4 FST.
    let mut sorted_keys: Vec<_> = self.working_set.into_iter().collect();
    sorted_keys.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
    let mut scratch_ints_ref = IntsRefBuilder::new();
    for (input, output) in sorted_keys {
      // Worst case is five bytes for the count and each output ordinal.
      let mut scratch_output = ByteArrayDataOutput::with_bytes(vec![0; 5 + output.ords.len() * 5]);
      let mut count = 0i32;
      for ord in output.ords {
        if let Some(seen) = &mut dedup_set
          && !seen.insert(ord)
        {
          continue;
        }
        scratch_output.write_vint(ord)?;
        count += 1;
      }
      let pos = scratch_output.get_position();
      scratch_output.write_vint((count << 1) | i32::from(!output.include_orig))?;
      let pos2 = scratch_output.get_position();
      // Move the count and the include-original flag before the ordinals.
      let mut bytes = scratch_output.bytes;
      bytes.truncate(pos2);
      bytes.rotate_right(pos2 - pos);
      if let Some(seen) = &mut dedup_set {
        seen.clear();
      }
      Util::to_utf32(&input, &mut scratch_ints_ref)?;
      fst_compiler.add(
        scratch_ints_ref.get(),
        Some(BytesRef::from_bytes(Arc::new(bytes))),
      )?;
    }
    let fst = if let Some(metadata) = fst_compiler.compile()? {
      let store = SharedBytes::from_output(fst_compiler.get_fst_reader()?)?;
      Some(Arc::new(FST::new(metadata, store)))
    } else {
      None
    };
    Ok(SynonymMap::new(
      fst,
      self.words,
      self.pool,
      self.max_horizontal_context,
    ))
  }
}

/// Parses synonym rules with an analyzer shared by all the phrases in a file.
pub trait Parser {
  type Analysis: Analyzer + ?Sized;
  fn analyzer(&self) -> &Self::Analysis;
  fn parse<R: Read>(&mut self, input: R) -> Result<()>;
  fn build(self) -> Result<SynonymMap>;
  /// Analyze a phrase and join adjacent terms with WORD_SEPARATOR.
  fn analyze<'a>(&self, text: &str, reuse: &'a mut String) -> Result<&'a str> {
    let mut ts = self.analyzer().token_stream_from_text("", text.into())?;
    let result = (|| -> Result<()> {
      ts.get_attribute_source_mut()
        .ensure_packed_token_attributes(&[AttributeKey::CharTerm, AttributeKey::PositionIncrement]);
      ts.reset()?;
      reuse.clear();
      while ts.increment_token()? {
        let att = ts.get_attribute_source();
        let (length, buffer) = att.char_term_buffer()?;
        if length == 0 {
          return Err(LuceneError::illegal_argument(format!(
            "term: {text} analyzed to a zero-length token"
          )));
        }
        let pos_inc = att.get_position_increment()?;
        if pos_inc != 1 {
          let term: String = buffer[..length].iter().collect();
          return Err(LuceneError::illegal_argument(format!(
            "term: {text} analyzed to a token ({term}) with position increment != 1 (got: {pos_inc})"
          )));
        }
        if !reuse.is_empty() {
          reuse.push(WORD_SEPARATOR);
        }
        reuse.extend(&buffer[..length]);
      }
      ts.end()
    })();
    IOUtils::use_or_suppress_result(result, ts.close())?;
    if reuse.is_empty() {
      return Err(LuceneError::illegal_argument(format!(
        "term: {text} was completely eliminated by analyzer"
      )));
    }
    Ok(reuse)
  }
}

// Like LineNumberReader, deliver a line as soon as CR or LF is seen.
// Defer skipping the LF after CR so a later read cannot mask a rule error.
pub(super) fn read_lines<R: Read, F: FnMut(&str) -> Result<()>>(
  input: R,
  mut visit: F,
) -> Result<usize> {
  let mut input = BufReader::new(input);
  let mut partial = Vec::new();
  let mut skip_lf = false;
  let mut number = 0;
  let mut visit_line = |bytes: &[u8]| -> Result<()> {
    let line = std::str::from_utf8(bytes).map_err(|_| {
      io::Error::new(
        io::ErrorKind::InvalidData,
        "stream did not contain valid UTF-8",
      )
    })?;
    number += 1;
    visit(line).map_err(|e| rule_error(number, e))
  };
  loop {
    let buf = input.fill_buf();
    if buf
      .as_ref()
      .is_err_and(|e| e.kind() == io::ErrorKind::Interrupted)
    {
      continue;
    }
    let buf = buf?;
    let len = buf.len();
    if buf.is_empty() {
      if !partial.is_empty() {
        visit_line(&partial)?;
      }
      break;
    }
    for part in buf.split_inclusive(|&b| b == b'\r' || b == b'\n') {
      if skip_lf && part == b"\n" {
        skip_lf = false;
        continue;
      }
      skip_lf = part.ends_with(b"\r");
      if !skip_lf && !part.ends_with(b"\n") {
        partial.extend_from_slice(part);
        continue;
      }
      // Only lines spanning multiple buffers need a copy.
      let line = &part[..part.len() - 1];
      if partial.is_empty() {
        visit_line(line)?;
      } else {
        partial.extend_from_slice(line);
        visit_line(&partial)?;
        partial.clear();
      }
    }
    input.consume(len);
  }
  Ok(number)
}
pub(super) fn rule_error(number: usize, error: LuceneError) -> LuceneError {
  if matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)) {
    Parse::with_error(
      format!("Invalid synonym rule at line {number}"),
      Some(error),
    )
    .into()
  } else {
    error
  }
}
