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
use super::highlighter_input::HighlighterInput;
use super::text_fragment::TextFragment;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::error::lucene_error::Result;

/// Scores a stream of tokens. Token scores can then be used to compute
/// [`TextFragment`] scores.
pub trait Scorer {
  /// The stream to advance after initialization. This can be the input
  /// itself or a replacement such as a replay filter.
  type Stream<TS: TokenStream<Attrs = Attributes>>: TokenStream<Attrs = Attributes>;

  /// Initializes the scorer with the stream to be scored. Register the attributes
  /// of interest here and read them in [`get_token_score`](Self::get_token_score).
  ///
  /// The second tuple element is the stream the highlighter advances and
  /// closes. It can be the original stream or a replacement, for example
  /// when initialization has consumed the input.
  /// Return the input in the first element only when the replacement
  /// has a separate attribute source. The highlighter then reads the original
  /// term and offset attributes from that input.
  ///
  /// Returns an error if a low-level I/O operation fails.
  fn init<TS: TokenStream<Attrs = Attributes>>(
    &mut self,
    token_stream: TS,
  ) -> Result<(Option<TS>, Self::Stream<TS>)>;

  #[doc(hidden)]
  fn init_with_input<TS: TokenStream<Attrs = Attributes>>(
    &mut self,
    input: HighlighterInput<TS>,
  ) -> Result<(Option<TS>, Self::Stream<TS>)> {
    self.init(input.stream)
  }

  /// Called when a new fragment is started for consideration. `new_fragment` is
  /// the fragment to score next. The text produced so far is borrowed for this call.
  fn start_fragment(&mut self, new_fragment: &TextFragment<&str>);

  /// Called for each token after the highlighter advances the stream. Borrow
  /// its attributes for this call, including any lazy conversion to term bytes.
  /// The returned score influences the markup. It is not used to score the fragment.
  fn get_token_score(&mut self, attributes: &mut Attributes) -> Result<f32>;

  /// Called when no tokens remain in the current fragment. Returns the weight
  /// derived for that fragment, typically from calls to [`get_token_score`](Self::get_token_score).
  fn get_fragment_score(&self) -> f32;

  /// Only QueryScorer needs the highlighter's limit before initialization.
  fn set_max_doc_chars_to_analyze(&mut self, _max_doc_chars_to_analyze: i32) {}
}
