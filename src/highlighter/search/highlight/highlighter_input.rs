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
use super::token_sources::{TokenSource, TokenSourceStream};
use super::token_stream_from_term_vector::TokenStreamFromTermVector;
use super::weighted_span_term_extractor::ExtractionReader;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::index::terms::Terms;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::error::lucene_error::Result;
use std::borrow::Borrow;

pub(super) type TermVectorReader<TS> = fn(&TS) -> Result<Option<ExtractionReader>>;

/// Specifies the input stream for classic highlighting. Ordinary token streams
/// can be passed directly. Use the matching constructor for a bare term-vector
/// stream or a stream returned by [`TokenSources`](super::token_sources::TokenSources),
/// so the scorer can access the original term vector as it does in Java.
pub struct HighlighterInput<TS> {
  pub(super) stream: TS,
  pub(super) term_vector_reader: Option<TermVectorReader<TS>>,
}

impl<TS> HighlighterInput<TS> {
  /// Highlights an unwrapped term-vector stream with its original term vector.
  pub fn from_term_vector<T: Terms + Send + Sync + 'static>(stream: TS) -> Self
  where
    TS: Borrow<TokenStreamFromTermVector<T>>,
  {
    Self {
      stream,
      term_vector_reader: Some(|stream| {
        ExtractionReader::from_term_vector(stream.borrow()).map(Some)
      }),
    }
  }

  /// Selects the stream type returned by [`TokenSources`](super::token_sources::TokenSources).
  pub fn from_token_source<T: Terms + Send + Sync + 'static>(stream: TS) -> Self
  where
    TS: Borrow<TokenSource<T>>,
  {
    Self {
      stream,
      term_vector_reader: Some(|stream| match stream.borrow() {
        TokenSourceStream::TermVector(stream) => {
          ExtractionReader::from_term_vector(stream).map(Some)
        },
        TokenSourceStream::Analyzer(_) | TokenSourceStream::Limited(_) => Ok(None),
      }),
    }
  }
}

/// Input accepted by the classic highlighter and its scorers.
pub trait HighlighterStream {
  type Stream: TokenStream<Attrs = Attributes>;

  fn into_highlighter_input(self) -> HighlighterInput<Self::Stream>;
}

impl<TS: TokenStream<Attrs = Attributes>> HighlighterStream for TS {
  type Stream = Self;

  fn into_highlighter_input(self) -> HighlighterInput<Self> {
    HighlighterInput {
      stream: self,
      term_vector_reader: None,
    }
  }
}

impl<TS: TokenStream<Attrs = Attributes>> HighlighterStream for HighlighterInput<TS> {
  type Stream = TS;

  fn into_highlighter_input(self) -> Self {
    self
  }
}
