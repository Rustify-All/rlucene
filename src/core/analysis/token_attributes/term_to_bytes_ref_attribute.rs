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
use crate::core::index::BytesRef;
use crate::core::util::attribute::Attribute;
use crate::core::util::error::lucene_error::Result;

/// This attribute is requested by `TermsHashPerField` to index the contents. It can be used to
/// customize the final byte-slice encoding of terms.
///
/// Consumers call [`Self::get_bytes_ref`] once per term. For example, after
/// resetting the stream, a consumer can retain selected terms as follows.
///
/// ```rust
/// use rlucene::core::analysis::token_stream::TokenStream;
/// use rlucene::core::index::BytesRef;
/// use rlucene::core::util::attribute_source::AttributeSource;
/// use rlucene::core::util::error::lucene_error::Result;
///
/// fn collect_terms(stream: &mut impl TokenStream) -> Result<Vec<BytesRef<Vec<u8>>>> {
///     let mut terms = Vec::new();
///     while stream.increment_token()? {
///         let attributes = stream.get_attribute_source_mut();
///         if let Some(bytes) = attributes.get_bytes_ref()? {
///             if bytes.length > 0 {
///                 // Advancing the stream may overwrite this buffer. Keep a copy.
///                 terms.push(BytesRef::deep_copy_of(bytes)?);
///             }
///         }
///     }
///     Ok(terms)
/// }
/// ```
///
/// This low-level trait is intended for internal use. Prefer
/// [`CharTermAttribute`](super::char_term_attribute::CharTermAttribute)
/// and its implementation for UTF-8 terms. For binary terms, use
/// [`BytesTermAttribute`](super::bytes_term_attribute::BytesTermAttribute)
/// and its implementation.
pub trait TermToBytesRefAttribute: Attribute {
  #[cfg(any(test, debug_assertions))]
  const ATTRIBUTE_NAME: &'static str = NAME;

  /// Returns the current term's bytes if present. A character term
  /// encodes its valid text into a reusable buffer. A binary term can
  /// return `None` if no bytes have been set.
  ///
  /// The result borrows the attribute. Copy the bytes before advancing
  /// the stream if they must outlive the current token.
  fn get_bytes_ref(&mut self) -> Result<Option<&BytesRef<Vec<u8>>>>;
}

pub const NAME: &str = "TermToBytesRefAttribute";
