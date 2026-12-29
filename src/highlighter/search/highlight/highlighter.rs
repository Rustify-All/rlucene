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
use super::default_encoder::DefaultEncoder;
use super::encoder::Encoder;
use super::formatter::Formatter;
use super::fragmenter::Fragmenter;
use super::highlighter_input::HighlighterStream;
use super::scorer::Scorer;
use super::simple_fragmenter::SimpleFragmenter;
use super::simple_html_formatter::SimpleHTMLFormatter;
use super::text_fragment::TextFragment;
use super::token_group::TokenGroup;
use crate::core::analysis::analyzer::Analyzer;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::array_util::ArrayUtil;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::priority_queue::{Compare, PriorityQueue};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

pub const DEFAULT_MAX_CHARS_TO_ANALYZE: i32 = 50 * 1024;

/// Marks up highlighted terms in the best sections of text using a configurable
/// [`Fragmenter`], [`Scorer`], [`Formatter`], [`Encoder`] and tokenizers.
///
/// This is Lucene's original highlighter. There are others.
pub struct Highlighter<S, F = SimpleHTMLFormatter, E = DefaultEncoder, G = SimpleFragmenter> {
  formatter: F,
  encoder: E,
  fragment_scorer: S,
  max_doc_chars_to_analyze: i32,
  text_fragmenter: G,
}

impl<S: Scorer> Highlighter<S> {
  pub fn new(fragment_scorer: S) -> Self {
    Self::with_formatter(SimpleHTMLFormatter::new(), fragment_scorer)
  }
}

impl<S: Scorer, F: Formatter> Highlighter<S, F> {
  pub fn with_formatter(formatter: F, fragment_scorer: S) -> Self {
    Self::with_formatter_and_encoder(formatter, DefaultEncoder::new(), fragment_scorer)
  }
}

impl<S: Scorer, F: Formatter, E: Encoder> Highlighter<S, F, E> {
  /// Creates a highlighter with the supplied formatter, encoder and fragment scorer.
  /// All three components are required at construction.
  pub fn with_formatter_and_encoder(formatter: F, encoder: E, fragment_scorer: S) -> Self {
    Self {
      formatter,
      encoder,
      fragment_scorer,
      max_doc_chars_to_analyze: DEFAULT_MAX_CHARS_TO_ANALYZE,
      text_fragmenter: SimpleFragmenter::new(),
    }
  }
}

impl<S: Scorer, F: Formatter, E: Encoder, G: Fragmenter<S>> Highlighter<S, F, E, G> {
  /// Highlights chosen terms in the most relevant section of the text.
  /// Uses `analyzer` to split `text` into tokens according to the tokenization policy
  /// for `field_name`, then calls [`get_best_fragment`](Self::get_best_fragment).
  ///
  /// Returns `None` when no terms are found. An end offset beyond the text's
  /// length causes an [`InvalidTokenOffsetsError`](super::InvalidTokenOffsetsError).
  pub fn get_best_fragment_with_analyzer<A: Analyzer + ?Sized>(
    &mut self,
    analyzer: &A,
    field_name: &str,
    text: &str,
  ) -> Result<Option<String>> {
    let mut token_stream = analyzer.token_stream_from_text(field_name, text.into())?;
    self.get_best_fragment(&mut token_stream, text)
  }

  /// Highlights chosen terms in the most relevant section of the text.
  /// The document is analyzed in chunks to accumulate hit statistics.
  /// Returns the highest-scoring fragment, or `None` if no terms are found.
  ///
  /// The stream identifies tokens and their offsets in the supplied text.
  /// Typically an analyzer parses the document's text again. Storing the
  /// original text positions in the index could provide a more efficient way
  /// to retrieve streams, but was not supported as of Lucene 1.4 rc2.
  ///
  /// An end offset beyond the text's length causes an
  /// [`InvalidTokenOffsetsError`](super::InvalidTokenOffsetsError).
  pub fn get_best_fragment<TS: HighlighterStream>(
    &mut self,
    token_stream: TS,
    text: &str,
  ) -> Result<Option<String>> {
    let results = self.get_best_fragments(token_stream, text, 1)?;
    Ok(results.into_iter().next())
  }

  /// Highlights chosen terms in the most relevant sections of the text.
  /// Uses `analyzer` to split `text` into chunks for `field_name`, then calls
  /// [`get_best_fragments`](Self::get_best_fragments). Returns zero to
  /// `max_num_fragments` highlighted fragments, treating limits below one as one.
  ///
  /// An end offset beyond the text's length causes an
  /// [`InvalidTokenOffsetsError`](super::InvalidTokenOffsetsError).
  pub fn get_best_fragments_with_analyzer<A: Analyzer + ?Sized>(
    &mut self,
    analyzer: &A,
    field_name: &str,
    text: &str,
    max_num_fragments: i32,
  ) -> Result<Vec<String>> {
    let mut token_stream = analyzer.token_stream_from_text(field_name, text.into())?;
    self.get_best_fragments(&mut token_stream, text, max_num_fragments)
  }

  /// Highlights chosen terms in the most relevant sections of the text.
  /// After accumulating hit statistics across chunks, returns the highest-scoring
  /// fragments in score order. Contiguous fragments are merged in their original
  /// order to improve readability. Returns zero to `max_num_fragments` fragments,
  /// treating limits below one as one.
  ///
  /// An end offset beyond the text's length causes an
  /// [`InvalidTokenOffsetsError`](super::InvalidTokenOffsetsError).
  pub fn get_best_fragments<TS: HighlighterStream>(
    &mut self,
    token_stream: TS,
    text: &str,
    max_num_fragments: i32,
  ) -> Result<Vec<String>> {
    let max_num_fragments = max_num_fragments.max(1); // Sanity check.

    let frag = self.get_best_text_fragments(token_stream, text, true, max_num_fragments)?;

    // Get text.
    let mut frag_texts = Vec::new();
    for fragment in frag {
      if fragment.get_score() > 0.0 {
        frag_texts.push(fragment.to_string());
      }
    }
    Ok(frag_texts)
  }

  /// Low-level API for the most relevant formatted sections of the document.
  /// This is public to expose score information held in [`TextFragment`]s.
  /// Thanks to Jason Calabrese for helping redesign this API.
  ///
  /// Accepts either a stream or a mutable borrow of one. The highlighter ends
  /// and closes the stream selected by the scorer after processing.
  /// Pass a bare term-vector stream with
  /// [`HighlighterInput::from_term_vector`](super::highlighter_input::HighlighterInput::from_term_vector)
  /// to let the scorer query the full term vector.
  ///
  /// Returns an error for low-level I/O failures. A token end offset beyond
  /// the text's length causes an [`InvalidTokenOffsetsError`](super::InvalidTokenOffsetsError).
  pub fn get_best_text_fragments<TS: HighlighterStream>(
    &mut self,
    token_stream: TS,
    text: &str,
    merge_contiguous_fragments: bool,
    max_num_fragments: i32,
  ) -> Result<Vec<TextFragment>> {
    let mut doc_frags = Vec::new();
    let mut new_text = String::new();

    let mut input = token_stream.into_highlighter_input();
    let attributes = input.stream.get_attribute_source_mut();
    attributes.ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    attributes.ensure_packed_token_attributes(&[AttributeKey::Offset]);
    let current_frag = TextFragment::new((), new_text.len(), doc_frags.len());

    self
      .fragment_scorer
      .set_max_doc_chars_to_analyze(self.max_doc_chars_to_analyze);
    let streams = self.fragment_scorer.init_with_input(input)?;
    self
      .fragment_scorer
      .start_fragment(&current_frag.with_marked_up_text(new_text.as_str()));
    doc_frags.push(current_frag);

    let mut frag_queue = FragmentQueue::with_size(max_num_fragments)?;

    let (original_stream, mut token_stream) = streams;
    // Keep the term and offset attributes from before initialization. A replay filter
    // exposes those same attributes. An independent stream keeps the original
    // attributes available separately for the offset checks.
    let original_attributes = original_stream
      .as_ref()
      .map(TokenStream::get_attribute_source);
    let result = catch_unwind(AssertUnwindSafe(|| {
      let mut current_frag = 0;
      let mut last_end_offset = 0;
      self.text_fragmenter.start(text, &mut token_stream);
      let mut token_group = TokenGroup::new(&mut token_stream);

      token_stream.reset()?;

      // Original token offsets count UTF-16 units. Map them to UTF-8 byte
      // boundaries only as far as needed by substring, without rescanning.
      let ascii = text.is_ascii();
      let text_length = if ascii {
        text.len()
      } else {
        text.encode_utf16().count()
      };
      let text_length = i32::try_from(text_length)
        .map_err(|_| LuceneError::illegal_argument("string UTF-16 length exceeds i32::MAX"))?;
      // A supplementary character contributes one unsliceable UTF-16 position.
      let mut byte_boundaries = text
        .char_indices()
        .flat_map(|(byte, ch)| [byte, usize::MAX].into_iter().take(ch.len_utf16()))
        .chain([text.len()]);
      let mut boundaries = Vec::new();
      let mut substring = |start: i32, end: i32| -> Result<&str> {
        let invalid = || {
          LuceneError::invalid_token_offsets(format!(
            "Invalid token offsets {start}..{end} for text of length {text_length}"
          ))
        };
        if start < 0 || start > end || end > text_length {
          return Err(invalid());
        }
        let (start, end) = (start as usize, end as usize);
        if ascii {
          return Ok(&text[start..end]);
        }
        let missing = (end + 1).saturating_sub(boundaries.len());
        boundaries.extend(byte_boundaries.by_ref().take(missing));
        text
          .get(boundaries[start]..boundaries[end])
          .ok_or_else(invalid)
      };

      let mut next = token_stream.increment_token()?;
      while next {
        let offset_att = original_attributes.unwrap_or_else(|| token_stream.get_attribute_source());
        if offset_att.start_offset()? >= self.max_doc_chars_to_analyze {
          break;
        }
        if offset_att.end_offset()? > text_length || offset_att.start_offset()? > text_length {
          let (length, chars) = offset_att.char_term_buffer()?;
          let term: String = chars[..length].iter().collect();
          return Err(LuceneError::invalid_token_offsets(format!(
            "Token {term} exceeds length of provided text sized {text_length}"
          )));
        }
        let stream_attributes = token_stream.get_attribute_source();
        if token_group.get_num_tokens() > 0 && token_group.is_distinct(stream_attributes)? {
          // The current token is distinct from previous tokens.
          // Mark up the cached token group info.
          let start_offset = token_group.get_start_offset();
          let end_offset = token_group.get_end_offset();
          let token_text = substring(start_offset, end_offset)?;
          let encoded = self.encoder.encode_text(token_text);
          let marked_up_text = self.formatter.highlight_term(&encoded, &token_group);
          // Store any whitespace etc. between this group and the last one.
          if start_offset > last_end_offset {
            new_text.push_str(
              &self
                .encoder
                .encode_text(substring(last_end_offset, start_offset)?),
            );
          }
          new_text.push_str(&marked_up_text);
          last_end_offset = end_offset.max(last_end_offset);
          token_group.clear();

          // Check if the current token marks the start of a new fragment.
          if self
            .text_fragmenter
            .is_new_fragment(stream_attributes, &self.fragment_scorer)?
          {
            doc_frags[current_frag].set_score(self.fragment_scorer.get_fragment_score());
            // Record stats for a new fragment.
            doc_frags[current_frag].text_end_pos = new_text.len();
            current_frag = doc_frags.len();
            let fragment = TextFragment::new((), new_text.len(), current_frag);
            self
              .fragment_scorer
              .start_fragment(&fragment.with_marked_up_text(new_text.as_str()));
            doc_frags.push(fragment);
          }
        }

        let attributes = token_stream.get_attribute_source_mut();
        token_group.add_token(
          self.fragment_scorer.get_token_score(attributes)?,
          attributes,
        )?;
        // Earlier byte-based stopping condition, left disabled.
        // if last_end_offset > max_doc_bytes_to_analyze { break; }
        next = token_stream.increment_token()?;
      }
      doc_frags[current_frag].set_score(self.fragment_scorer.get_fragment_score());

      if token_group.get_num_tokens() > 0 {
        // Flush the accumulated text (same code as in the loop above).
        let start_offset = token_group.get_start_offset();
        let end_offset = token_group.get_end_offset();
        let token_text = substring(start_offset, end_offset)?;
        let encoded = self.encoder.encode_text(token_text);
        let marked_up_text = self.formatter.highlight_term(&encoded, &token_group);
        // Store any whitespace etc. between this group and the last one.
        if start_offset > last_end_offset {
          new_text.push_str(
            &self
              .encoder
              .encode_text(substring(last_end_offset, start_offset)?),
          );
        }
        new_text.push_str(&marked_up_text);
        last_end_offset = last_end_offset.max(end_offset);
      }

      // Test what remains of the original text beyond the point where we stopped analyzing.
      // If there is text beyond the last token considered and it is not too large,
      // append it to the last fragment.
      if last_end_offset < text_length && text_length <= self.max_doc_chars_to_analyze {
        new_text.push_str(
          &self
            .encoder
            .encode_text(substring(last_end_offset, text_length)?),
        );
      }

      doc_frags[current_frag].text_end_pos = new_text.len();

      let new_text = Rc::new(new_text);

      // Sort the most relevant sections of the text.
      for current_frag in doc_frags {
        // Lucene versions before 11 September 2003 lacked queue insertion with
        // overflow. For those versions only, the fallback was to put each fragment
        // scoring at least min_score into the queue. If it exceeded max_num_fragments,
        // pop the lowest score and reset min_score from the new top.
        // Christoph Goller's PriorityQueue fix on that date made this workaround
        // incorrect. Use insert_with_overflow with the corrected queue.
        frag_queue.insert_with_overflow(current_frag.with_marked_up_text(Rc::clone(&new_text)))?;
      }

      // Return the most relevant fragments.
      let mut frag = Vec::with_capacity(frag_queue.size());
      frag.resize_with(frag_queue.size(), || None);
      for fragment in frag.iter_mut().rev() {
        *fragment = frag_queue.pop()?;
      }

      // Merge any contiguous fragments to improve readability.
      if merge_contiguous_fragments {
        Self::merge_contiguous_fragments(&mut frag)?;
        let mut frag_texts = Vec::new();
        for fragment in frag.into_iter().flatten() {
          if fragment.get_score() > 0.0 {
            frag_texts.push(fragment);
          }
        }
        return Ok(frag_texts);
      }

      Ok(frag.into_iter().flatten().collect())
    }));

    // Ignore errors from ending and closing the stream. If end
    // fails, close is skipped. A panic still propagates.
    let _ = token_stream.end().and_then(|()| token_stream.close());
    unwrap_caught_result!(result)
  }

  /// Takes `frag` in descending score order and merges fragments contiguous in the original
  /// text, preserving their original text order for readability. The lower
  /// scoring fragment's slot becomes `None`.
  fn merge_contiguous_fragments(frag: &mut [Option<TextFragment>]) -> Result<()> {
    if frag.len() > 1 {
      loop {
        let mut merging_still_being_done = false; // Reset the loop control flag.
        // For each fragment scan the others for contiguous blocks.
        for i in 0..frag.len() {
          if frag[i].is_none() {
            continue;
          }
          // Merge any contiguous blocks.
          for x in 0..frag.len() {
            let Some(other) = &frag[x] else {
              continue;
            };
            let Some(current) = &frag[i] else {
              break;
            };
            // Merging needs two distinct slots, even for a zero-length fragment.
            if i == x {
              continue;
            }

            // If the blocks are contiguous, put them in their original order.
            let (frag1, frag1_num, frag2, frag2_num) = if current.follows(other) {
              (other, x, current, i)
            } else if other.follows(current) {
              (current, i, other, x)
            } else {
              continue;
            };

            // Merging required.
            let (best_scoring_frag_num, worst_scoring_frag_num) =
              if frag1.get_score() > frag2.get_score() {
                (frag1_num, frag2_num)
              } else {
                (frag2_num, frag1_num)
              };
            let mut frag1 = frag[frag1_num]
              .take()
              .ok_or_else(|| LuceneError::illegal_state("missing first fragment to merge"))?;
            let frag2 = frag[frag2_num]
              .as_ref()
              .ok_or_else(|| LuceneError::illegal_state("missing second fragment to merge"))?;
            frag1.merge(frag2);
            frag[worst_scoring_frag_num] = None;
            merging_still_being_done = true;
            frag[best_scoring_frag_num] = Some(frag1);
          }
        }
        if !merging_still_being_done {
          break;
        }
      }
    }
    Ok(())
  }

  /// Highlights terms in the most relevant sections and concatenates up to
  /// `max_num_fragments` fragments with a separator (typically `"..."`).
  /// After accumulating hit statistics across chunks, the highest-scoring
  /// fragments are returned in score order.
  ///
  /// An end offset beyond the text's length causes an
  /// [`InvalidTokenOffsetsError`](super::InvalidTokenOffsetsError).
  pub fn get_best_fragments_with_separator<TS: HighlighterStream>(
    &mut self,
    token_stream: TS,
    text: &str,
    max_num_fragments: i32,
    separator: &str,
  ) -> Result<String> {
    let sections = self.get_best_fragments(token_stream, text, max_num_fragments)?;
    let mut result = String::new();
    for (i, section) in sections.iter().enumerate() {
      if i > 0 {
        result.push_str(separator);
      }
      result.push_str(section);
    }
    Ok(result)
  }

  pub fn get_max_doc_chars_to_analyze(&self) -> i32 {
    self.max_doc_chars_to_analyze
  }

  pub fn set_max_doc_chars_to_analyze(&mut self, max_doc_chars_to_analyze: i32) {
    self.max_doc_chars_to_analyze = max_doc_chars_to_analyze;
  }

  pub fn get_text_fragmenter(&self) -> &G {
    &self.text_fragmenter
  }

  #[must_use]
  pub fn set_text_fragmenter<T: Fragmenter<S>>(self, fragmenter: T) -> Highlighter<S, F, E, T> {
    Highlighter {
      formatter: self.formatter,
      encoder: self.encoder,
      fragment_scorer: self.fragment_scorer,
      max_doc_chars_to_analyze: self.max_doc_chars_to_analyze,
      text_fragmenter: fragmenter,
    }
  }

  /// Returns the scorer used to score each text fragment.
  pub fn get_fragment_scorer(&self) -> &S {
    &self.fragment_scorer
  }

  #[must_use]
  pub fn set_fragment_scorer<T: Scorer>(self, scorer: T) -> Highlighter<T, F, E, G>
  where
    G: Fragmenter<T>,
  {
    Highlighter {
      formatter: self.formatter,
      encoder: self.encoder,
      fragment_scorer: scorer,
      max_doc_chars_to_analyze: self.max_doc_chars_to_analyze,
      text_fragmenter: self.text_fragmenter,
    }
  }

  pub fn get_encoder(&self) -> &E {
    &self.encoder
  }

  #[must_use]
  pub fn set_encoder<T: Encoder>(self, encoder: T) -> Highlighter<S, F, T, G> {
    Highlighter {
      formatter: self.formatter,
      encoder,
      fragment_scorer: self.fragment_scorer,
      max_doc_chars_to_analyze: self.max_doc_chars_to_analyze,
      text_fragmenter: self.text_fragmenter,
    }
  }
}

struct FragmentQueue;

impl FragmentQueue {
  fn with_size(size: i32) -> Result<PriorityQueue<TextFragment, Self>> {
    if size < 0 {
      return Err(LuceneError::illegal_argument(format!(
        "maxSize must be >= 0 and < {}; got: {size}",
        ArrayUtil::MAX_ARRAY_LENGTH
      )));
    }
    PriorityQueue::new(size as usize, Self)
  }
}

impl Compare<TextFragment> for FragmentQueue {
  fn less_than(&self, frag_a: &TextFragment, frag_b: &TextFragment) -> Result<bool> {
    if frag_a.get_score() == frag_b.get_score() {
      Ok(frag_a.get_frag_num() > frag_b.get_frag_num())
    } else {
      Ok(frag_a.get_score() < frag_b.get_score())
    }
  }
}
