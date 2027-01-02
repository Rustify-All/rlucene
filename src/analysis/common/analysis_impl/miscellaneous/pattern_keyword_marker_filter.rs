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
use super::keyword_marker_filter::KeywordMarkerFilter;
use crate::core::analysis::filtering_token_filter::delegate_filtering_token_filter;
use crate::core::analysis::pattern::Pattern;
use crate::core::analysis::token_filter::TokenFilter;
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::AttributeKey;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

/// Marks terms that match the entire expression. Each stream reuses its UTF-8 buffer.
pub struct PatternKeywordMarkerFilter<T> {
  base: KeywordMarkerFilter<T>,
  matcher: Pattern,
  term: String,
}

impl<T: TokenStream> PatternKeywordMarkerFilter<T> {
  /// Compiles `expression` for whole-term matching and wraps the input. Matching terms are marked
  /// as keywords. Invalid expressions return an error.
  pub fn new(input: T, expression: &str) -> Result<Self> {
    Ok(Self::with_pattern(input, compile(expression, false)?))
  }

  pub(super) fn with_pattern(input: T, matcher: Pattern) -> Self {
    let mut base = KeywordMarkerFilter::new(input);
    base
      .input_mut()
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    Self {
      base,
      matcher,
      term: String::new(),
    }
  }

  #[inline]
  fn is_keyword(att: &T::Attrs, matcher: &Pattern, term: &mut String) -> Result<bool> {
    let (length, buffer) = att.char_term_buffer()?;
    term.clear();
    term.extend(&buffer[..length]);
    Ok(matcher.find(term, &mut 0)?.is_some())
  }
}

// Anchor the entire group so each alternative must consume the full term. A shorter alternative
// may need to backtrack before a longer one succeeds.
pub(super) fn compile(expression: &str, ignore_case: bool) -> Result<Pattern> {
  let flags = if ignore_case { "i" } else { "" };
  Pattern::compile(&format!(r"\A(?{flags}:{expression})\z"))
}

impl<T: TokenStream> TokenStream for PatternKeywordMarkerFilter<T> {
  type Attrs = T::Attrs;

  #[inline]
  fn increment_token(&mut self) -> Result<bool> {
    self
      .base
      .increment_token(|att| Self::is_keyword(att, &self.matcher, &mut self.term))
  }

  delegate_filtering_token_filter!(base);
}

impl<T: TokenStream> TokenFilter for PatternKeywordMarkerFilter<T> {}

impl<T: TokenStream> Closeable for PatternKeywordMarkerFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
