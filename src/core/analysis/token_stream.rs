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
use crate::analysis::common::analysis_impl::cjk::{
  cjk_analyzer::CJKAnalyzerTS, cjk_width_filter::CJKWidthFilter,
};
use crate::analysis::common::analysis_impl::classic::classic_analyzer::ClassicAnalyzerTS;
use crate::analysis::common::analysis_impl::core::keyword_tokenizer::KeywordTokenizer;
use crate::analysis::common::analysis_impl::core::simple_analyzer::SimpleAnalyzerTS;
use crate::analysis::common::analysis_impl::core::stop_analyzer::StopAnalyzerTS;
use crate::analysis::common::analysis_impl::core::unicode_whitespace_analyzer::UnicodeWhitespaceAnalyzerTS;
use crate::analysis::common::analysis_impl::core::whitespace_analyzer::WhitespaceAnalyzerTS;
use crate::analysis::common::analysis_impl::email::uax29_url_email_analyzer::UAX29URLEmailAnalyzerTS;
use crate::analysis::common::analysis_impl::en::english_analyzer::{
  EnglishAnalyzerTS, EnglishAnalyzerWithExclusionsTS,
};
use crate::core::analysis::dummy::dummy_token_stream::DummyTokenStream;
use crate::core::analysis::lower_case_filter::LowerCaseFilter;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::standard::standard_analyzer::StandardAnalyzerTS;
use crate::core::analysis::token_attributes::bytes_term_attribute_impl::BytesTermAttributeImpl;
use crate::core::analysis::token_attributes::packed_token_attribute_impl::{
  PackedTokenAttribute, PackedTokenAttributeImpl,
};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes, State};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::impl_from_for_enum;
use parking_lot::{ArcMutexGuard, RawMutex};
use std::cell::RefMut;

/// The attributes a token stream exposes to its filters and consumers.
pub trait TokenStreamAttributes: AttributeSource {
  /// Reports whether the source supplies the requested attribute.
  fn has_attribute(&self, key: AttributeKey) -> bool;

  /// Registers default attributes where the source permits registration.
  fn ensure_packed_token_attributes(&mut self, _required: &[AttributeKey]) {}

  /// Registers the payload attribute where the source permits registration.
  fn ensure_payload_attribute(&mut self) {}

  /// Requests storage for a token boost. Sources with a fixed attribute layout can leave this
  /// registration hook unchanged.
  fn ensure_boost_attribute(&mut self) {}

  /// Registers a flags attribute when the source permits registration.
  fn ensure_flags_attribute(&mut self) {}

  /// Registers a keyword attribute when the source permits registration.
  fn ensure_keyword_attribute(&mut self) {}

  /// Captures attribute values so a filter can emit several tokens from one input token. Sources
  /// that do not implement snapshots return an unsupported-operation error.
  fn capture_state(&self) -> Result<Option<State>> {
    Err(LuceneError::unsupported_operation("capture_state"))
  }

  /// Clone the attributes, including their bindings, for filters that need
  /// to inspect or edit tokens in a lookahead window.
  fn clone_attributes(&self) -> Result<Self>
  where
    Self: Sized,
  {
    Err(LuceneError::unsupported_operation("clone_attributes"))
  }

  /// Refresh an existing window slot without replacing its term buffer.
  fn copy_attributes_to(&self, target: &mut Self) -> Result<()>
  where
    Self: Sized,
  {
    target.restore_state(self.capture_state()?.as_ref())
  }

  /// Restores previously captured values into compatible attributes. Sources that do not
  /// implement snapshots return an unsupported-operation error.
  fn restore_state(&mut self, _state: Option<&State>) -> Result<()> {
    Err(LuceneError::unsupported_operation("restore_state"))
  }

  /// Prepares attributes for indexing and reports whether term bytes are supplied.
  fn ensure_indexing_attributes(&mut self) -> bool {
    self.has_attribute(AttributeKey::TermToBytesRef)
  }

  fn char_term_buffer(&self) -> Result<(usize, &[char])> {
    Ok((self.length()?, self.buffer()?))
  }

  fn char_term_buffer_mut(&mut self) -> Result<(usize, &mut [char])> {
    Ok((self.length()?, self.buffer_mut()?))
  }

  fn add_position_increment(&mut self, increment: i32) -> Result<()> {
    self.set_position_increment(self.get_position_increment()? + increment)
  }

  #[doc(hidden)]
  fn clear_and_get_packed_for_tokenizer(
    &mut self,
    _required: &[AttributeKey],
  ) -> Result<Option<&mut PackedTokenAttribute>> {
    self.clear_attributes()?;
    Ok(None)
  }

  #[doc(hidden)]
  fn packed_token_mut(&mut self) -> Option<&mut PackedTokenAttribute> {
    None
  }

  #[doc(hidden)]
  fn binary_token_and_packed_mut(
    &mut self,
  ) -> Option<(&mut BytesTermAttributeImpl, &mut PackedTokenAttribute)> {
    None
  }
}

/// Enumerates tokens from document fields or query text.
///
/// A [tokenizer](super::tokenizer::Tokenizer) takes input from a reader.
/// A [filter](super::token_filter::TokenFilter) decorates another stream.
/// Both expose token attributes through [`Self::get_attribute_source`].
/// A stream reuses the storage for each attribute across tokens, avoiding
/// per-token allocation and repeated attribute registration.
///
/// # Consuming a stream
///
/// 1. Construct the stream and its filters. Register or obtain the attributes
///    they need at construction time.
/// 2. Call [`Self::reset`].
/// 3. Identify the attributes to read from the stream. Borrow their values
///    only for as long as needed before advancing the stream.
/// 4. Call [`Self::increment_token`] until it returns `false`. Consume the
///    attributes after each successful advance.
/// 5. Call [`Self::end`] to perform end-of-stream processing.
/// 6. Call [`Closeable::close`] to release resources. Implementations must
///    forward this call to the underlying stream so the tokenizer can be reused.
///
/// Filters and consumers can rely on the attributes registered at construction
/// without checking availability on every advance. To buffer tokens, save and
/// restore their attribute state with `Attributes::capture_state` and
/// `Attributes::restore_state`, as in
/// [`CachingTokenFilter`](super::caching_token_filter::CachingTokenFilter).
/// The same technique can supply a second consumer with a copy of the stream.
///
/// Each concrete stream provides its own implementation of
/// [`Self::increment_token`]. Wrap the stream in a filter to extend it.
/// See the [analysis module](crate::core::analysis) for examples.
pub trait TokenStream: Closeable {
  type Attrs: TokenStreamAttributes;

  /// Whether this stream itself is a caching filter, independent of whether
  /// its cache has already been populated.
  fn is_caching_token_filter(&self) -> bool {
    false
  }

  /// Advances to the next token for consumers such as `IndexWriter`.
  /// Returns `true` after populating the token attributes, or `false` at EOF.
  ///
  /// A producer must implement this method. The default returns an
  /// unsupported-operation error. Callers may change any attribute after
  /// it returns, so capture a copy of any state needed on subsequent calls.
  /// This runs for every token in a document. Set up attribute access during
  /// construction so neither producers nor consumers have to register attributes
  /// or check for them on each call.
  fn increment_token(&mut self) -> Result<bool> {
    Err(LuceneError::unsupported_operation(
      "must be implemented by sub",
    ))
  }
  /// Finishes the stream after [`Self::increment_token`] returns `false`.
  /// Every stream must implement this step, even when it only calls
  /// [`Self::default_end`].
  ///
  /// The final offset can exceed the last token's end offset when a whitespace
  /// tokenizer encounters trailing whitespace. A stop filter can add skipped
  /// positions to the position increment. Other attributes can likewise supply
  /// a final value. Run the underlying stream's `end` or [`Self::default_end`]
  /// before applying these adjustments, propagating any I/O error.
  fn end(&mut self) -> Result<()>;
  fn default_end(&mut self) -> Result<()> {
    // LUCENE-3849. Do not consume stale attributes.
    self.get_attribute_source_mut().end_attributes();
    Ok(())
  }
  /// Prepares the stream before the first [`Self::increment_token`] call.
  /// Stateful streams must restore their initial state for reuse and delegate
  /// to their input or tokenizer base. Skipping this step may leave a tokenizer
  /// in an illegal state.
  fn reset(&mut self) -> Result<()> {
    Ok(())
  }
  fn default_reset(&mut self) -> Result<()> {
    Ok(())
  }
  fn get_attribute_source(&self) -> &Self::Attrs;
  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs;
  /// Installs input for the next reset on streams that support reader
  /// replacement. The default ignores the reader and returns success.
  fn set_reader(&mut self, _input: ReaderEnum) -> Result<()> {
    Ok(())
  }
}

/// An operation on a concrete stream borrowed for the duration of the call.
pub(crate) trait TokenStreamVisitor {
  type Output;

  fn visit<S: TokenStream + ?Sized>(self, stream: &mut S) -> Self::Output;
}

/// An attribute source with concrete storage for an indexed token.
/// Its accessors resolve directly to the built-in attribute implementations.
#[cfg(not(test))]
pub(crate) trait ConcreteTokenStreamAttributes: TokenStreamAttributes {}

#[cfg(not(test))]
impl ConcreteTokenStreamAttributes for PackedTokenAttribute {}

/// A statically dispatched stream with concrete attributes for indexing.
#[cfg(not(test))]
pub(crate) trait ConcreteTokenStream:
  TokenStream<Attrs: ConcreteTokenStreamAttributes> + Sized
{
}

#[cfg(not(test))]
impl<T: ConcreteTokenStream> ConcreteTokenStream for LowerCaseFilter<T> {}

/// An analyzer's built-in stream can lend a concrete stream after reset.
#[cfg(not(test))]
pub(crate) trait BuiltinTokenStream: TokenStream<Attrs = Attributes> {
  /// Borrows the indexing stream when the attributes match its concrete layout.
  fn concrete_stream(&mut self) -> Option<impl ConcreteTokenStream + '_>;
}

/// Storage for a token stream's attributes.
pub struct TokenStreamBase<A = Attributes> {
  pub(crate) att: A,
}
impl<A> TokenStreamBase<A> {
  /// Creates a stream base with the supplied attributes. Filters share the
  /// attributes of their input stream.
  pub fn new(att: A) -> Self {
    Self { att }
  }
}

/// Creates the default packed attributes for a token stream.
pub fn default_attribute() -> Result<Attributes> {
  PackedTokenAttributeImpl::new().map(Into::into)
}
#[macro_export]
macro_rules! either_token_stream {
    ($vis:vis $name:ident { $( $Variant:ident : $T:ident ),+ $(,)? }) => {
        $vis enum $name<$( $T ),+> {
            $( $Variant($T), )+
        }

        impl<$( $T ),+> Closeable for $name<$( $T ),+>
        where
            $( $T: Closeable ),+
        {
            #[inline]
            fn close(&mut self) -> Result<()> {
                match self { $( Self::$Variant(inner) => inner.close(), )+ }
            }
        }

        impl<Attrs, $( $T ),+> TokenStream for $name<$( $T ),+>
        where
            Attrs: $crate::core::analysis::token_stream::TokenStreamAttributes,
            $( $T: TokenStream<Attrs = Attrs> ),+
        {
            type Attrs = Attrs;

            fn is_caching_token_filter(&self) -> bool {
                match self { $( Self::$Variant(inner) => inner.is_caching_token_filter(), )+ }
            }

            #[inline]
            fn increment_token(&mut self) -> Result<bool> {
                match self { $( Self::$Variant(inner) => inner.increment_token(), )+ }
            }

            #[inline]
            fn end(&mut self) -> Result<()> {
                match self { $( Self::$Variant(inner) => inner.end(), )+ }
            }

            #[inline]
            fn default_end(&mut self) -> Result<()> {
                match self { $( Self::$Variant(inner) => TokenStream::default_end(inner), )+ }
            }

            #[inline]
            fn reset(&mut self) -> Result<()> {
                match self { $( Self::$Variant(inner) => inner.reset(), )+ }
            }

            #[inline]
            fn default_reset(&mut self) -> Result<()> {
                match self { $( Self::$Variant(inner) => TokenStream::default_reset(inner), )+ }
            }

            #[inline]
            fn get_attribute_source(&self) -> &Self::Attrs {
                match self { $( Self::$Variant(inner) => inner.get_attribute_source(), )+ }
            }

            #[inline]
            fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
                match self { $( Self::$Variant(inner) => inner.get_attribute_source_mut(), )+ }
            }

            #[inline]
            fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
                match self { $( Self::$Variant(inner) => inner.set_reader(input), )+ }
            }
        }
    };
}
either_token_stream!(pub TokenStreamEnum { Whitespace: A, Dummy: B });
either_token_stream!(pub TokenStreamEnum2 { A: A, B: B });
either_token_stream!(pub TokenStreamEnum3 { String: A, LowerCase: B, Custom: C });

type CustomAnalyzerTokenStream = Box<dyn TokenStream<Attrs = Attributes> + Send + Sync>;

macro_rules! analyzer_token_streams {
  (
    $name:ident {
      builtins { $( $variant:ident : $slot:ident => $stream:ty ),+ $(,)? }
      direct { $( $direct:ident : $param:ident => $direct_stream:ty ),+ $(,)? }
      Dummy: $dummy:ident, Custom: $custom:ident $(,)?
    }
  ) => {
    either_token_stream!(pub $name { $( $variant: $slot, )+ $( $direct: $param, )+ Dummy: $dummy, Custom: $custom });

    /// The complete streams returned by built-in analyzers, plus a boxed `Custom` variant for
    /// caller-supplied streams.
    pub type AnalyzerTokenStreams = $name<$( $stream, )+ $( $direct_stream, )+ DummyTokenStream, CustomAnalyzerTokenStream>;

    impl_from_for_enum!(
      AnalyzerTokenStreams,
      $( $stream => $variant, )+
      $( $direct_stream => $direct, )+
      DummyTokenStream => Dummy,
      CustomAnalyzerTokenStream => Custom,
    );

    #[cfg(not(test))]
    impl AnalyzerTokenStreams {
      /// Selects the indexing stream once, after its owner has been reset.
      pub(crate) fn visit_after_reset<V: TokenStreamVisitor>(&mut self, visitor: V) -> V::Output {
        match self {
          $( Self::$variant(stream) => visit_builtin_stream(stream, visitor), )+
          $( Self::$direct(stream) => visitor.visit(stream), )+
          Self::Dummy(stream) => visitor.visit(stream),
          Self::Custom(stream) => visitor.visit(stream),
        }
      }
    }
  };
}

analyzer_token_streams!(TokenStreamEnum13 {
  builtins {
    Whitespace: A => WhitespaceAnalyzerTS,
    Standard: B => StandardAnalyzerTS,
    UnicodeWhitespace: C => UnicodeWhitespaceAnalyzerTS,
    Simple: D => SimpleAnalyzerTS,
    Keyword: E => KeywordTokenizer,
    Stop: F => StopAnalyzerTS,
    Classic: G => ClassicAnalyzerTS,
    UAX29URLEmail: H => UAX29URLEmailAnalyzerTS,
  }
  // English stemming uses the keyword attribute. CJK needs snapshots for lookahead.
  direct {
    English: I => EnglishAnalyzerTS,
    EnglishWithExclusions: J => EnglishAnalyzerWithExclusionsTS,
    CJK: K => CJKAnalyzerTS,
  }
  Dummy: DummyStream,
  Custom: CustomStream,
});

/// Retains the twelve-parameter spelling with the additional built-in language streams.
pub type TokenStreamEnum12<A, B, C, D, E, F, G, H, I, J, K, L> =
  TokenStreamEnum13<A, B, C, D, E, F, G, H, I, J, CJKAnalyzerTS, K, L>;
/// Keeps the ten-parameter spelling with both built-in English chains.
pub type TokenStreamEnum10<A, B, C, D, E, F, G, H, I, J> = TokenStreamEnum12<
  A,
  B,
  C,
  D,
  E,
  F,
  G,
  H,
  EnglishAnalyzerTS,
  EnglishAnalyzerWithExclusionsTS,
  I,
  J,
>;

/// Uses the built-in Classic and URL/email analysis chains in [`TokenStreamEnum10`]. The last two
/// parameters of this compatibility alias still select the `Dummy` and `Custom` streams.
pub type TokenStreamEnum8<A, B, C, D, E, F, G, H> =
  TokenStreamEnum10<A, B, C, D, E, F, ClassicAnalyzerTS, UAX29URLEmailAnalyzerTS, G, H>;

/// Retains the seven-parameter spelling with the built-in stop analyzer stream.
pub type TokenStreamEnum7<A, B, C, D, E, F, G> =
  TokenStreamEnum8<A, B, C, D, E, StopAnalyzerTS, F, G>;

/// Retains the six-parameter spelling with the built-in keyword tokenizer.
pub type TokenStreamEnum6<A, B, C, D, E, F> = TokenStreamEnum7<A, B, C, D, KeywordTokenizer, E, F>;

/// Retains the five-parameter spelling with the built-in simple analyzer stream.
pub type TokenStreamEnum5<A, B, C, D, E> = TokenStreamEnum6<A, B, C, SimpleAnalyzerTS, D, E>;

/// Retains the four-parameter spelling for streams using the built-in Unicode tokenizer.
pub type TokenStreamEnum4<A, B, C, D> = TokenStreamEnum5<A, B, UnicodeWhitespaceAnalyzerTS, C, D>;

#[cfg(not(test))]
#[inline]
fn visit_builtin_stream<S: BuiltinTokenStream, V: TokenStreamVisitor>(
  stream: &mut S,
  visitor: V,
) -> V::Output {
  if let Some(mut concrete) = stream.concrete_stream() {
    return visitor.visit(&mut concrete);
  }
  // Callers can replace or extend the attributes through the public stream.
  visitor.visit(stream)
}

either_token_stream!(NormalizationStreams {
  String: A,
  LowerCase: B,
  Cjk: C,
  Custom: D
});
type NormalizeTokenStreamEnum = NormalizationStreams<
  crate::core::analysis::analyzer::StringTokenStream,
  LowerCaseFilter<Box<NormalizeTokenStream>>,
  LowerCaseFilter<CJKWidthFilter<Box<NormalizeTokenStream>>>,
  CustomAnalyzerTokenStream,
>;

pub struct NormalizeTokenStream(NormalizeTokenStreamEnum);

impl From<crate::core::analysis::analyzer::StringTokenStream> for NormalizeTokenStream {
  fn from(v: crate::core::analysis::analyzer::StringTokenStream) -> Self {
    Self(NormalizeTokenStreamEnum::String(v))
  }
}

impl From<LowerCaseFilter<Box<NormalizeTokenStream>>> for NormalizeTokenStream {
  fn from(v: LowerCaseFilter<Box<NormalizeTokenStream>>) -> Self {
    Self(NormalizeTokenStreamEnum::LowerCase(v))
  }
}

impl From<LowerCaseFilter<CJKWidthFilter<Box<NormalizeTokenStream>>>> for NormalizeTokenStream {
  fn from(v: LowerCaseFilter<CJKWidthFilter<Box<NormalizeTokenStream>>>) -> Self {
    Self(NormalizeTokenStreamEnum::Cjk(v))
  }
}

impl From<CustomAnalyzerTokenStream> for NormalizeTokenStream {
  fn from(v: CustomAnalyzerTokenStream) -> Self {
    Self(NormalizeTokenStreamEnum::Custom(v))
  }
}

impl<T> TokenStream for Box<T>
where
  T: TokenStream + ?Sized,
{
  type Attrs = T::Attrs;

  fn is_caching_token_filter(&self) -> bool {
    (**self).is_caching_token_filter()
  }

  fn increment_token(&mut self) -> Result<bool> {
    (**self).increment_token()
  }

  fn end(&mut self) -> Result<()> {
    (**self).end()
  }

  fn default_end(&mut self) -> Result<()> {
    (**self).default_end()
  }

  fn reset(&mut self) -> Result<()> {
    (**self).reset()
  }

  fn default_reset(&mut self) -> Result<()> {
    (**self).default_reset()
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    (**self).get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    (**self).get_attribute_source_mut()
  }

  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    (**self).set_reader(input)
  }
}

impl Closeable for NormalizeTokenStream {
  fn close(&mut self) -> Result<()> {
    self.0.close()
  }
}

impl TokenStream for NormalizeTokenStream {
  type Attrs = Attributes;

  fn is_caching_token_filter(&self) -> bool {
    self.0.is_caching_token_filter()
  }

  fn increment_token(&mut self) -> Result<bool> {
    self.0.increment_token()
  }

  fn end(&mut self) -> Result<()> {
    self.0.end()
  }

  fn default_end(&mut self) -> Result<()> {
    self.0.default_end()
  }

  fn reset(&mut self) -> Result<()> {
    self.0.reset()
  }

  fn default_reset(&mut self) -> Result<()> {
    self.0.default_reset()
  }

  fn get_attribute_source(&self) -> &Attributes {
    self.0.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Attributes {
    self.0.get_attribute_source_mut()
  }

  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.0.set_reader(input)
  }
}
impl<T> TokenStream for &mut T
where
  T: TokenStream,
{
  type Attrs = T::Attrs;

  fn is_caching_token_filter(&self) -> bool {
    (**self).is_caching_token_filter()
  }

  fn increment_token(&mut self) -> Result<bool> {
    (**self).increment_token()
  }

  fn end(&mut self) -> Result<()> {
    (**self).end()
  }

  fn default_end(&mut self) -> Result<()> {
    (**self).default_end()
  }

  fn reset(&mut self) -> Result<()> {
    (**self).reset()
  }

  fn default_reset(&mut self) -> Result<()> {
    (**self).default_reset()
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    (**self).get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    (**self).get_attribute_source_mut()
  }

  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    (**self).set_reader(input)
  }
}

impl<T> Closeable for RefMut<'_, T>
where
  T: TokenStream,
{
  fn close(&mut self) -> Result<()> {
    (**self).close()
  }
}

impl<T> TokenStream for RefMut<'_, T>
where
  T: TokenStream,
{
  type Attrs = T::Attrs;

  fn is_caching_token_filter(&self) -> bool {
    (**self).is_caching_token_filter()
  }

  fn increment_token(&mut self) -> Result<bool> {
    (**self).increment_token()
  }

  fn end(&mut self) -> Result<()> {
    (**self).end()
  }

  fn default_end(&mut self) -> Result<()> {
    (**self).default_end()
  }

  fn reset(&mut self) -> Result<()> {
    (**self).reset()
  }

  fn default_reset(&mut self) -> Result<()> {
    (**self).default_reset()
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    (**self).get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    (**self).get_attribute_source_mut()
  }

  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    (**self).set_reader(input)
  }
}

impl<T> Closeable for ArcMutexGuard<RawMutex, T>
where
  T: TokenStream,
{
  /// Closes the stream through the guard. Releasing the guard alone
  /// would only unlock it, without running the stream's close logic.
  fn close(&mut self) -> Result<()> {
    (**self).close()
  }
}

impl<T> TokenStream for ArcMutexGuard<RawMutex, T>
where
  T: TokenStream,
{
  type Attrs = T::Attrs;

  fn is_caching_token_filter(&self) -> bool {
    (**self).is_caching_token_filter()
  }

  fn increment_token(&mut self) -> Result<bool> {
    (**self).increment_token()
  }

  fn end(&mut self) -> Result<()> {
    (**self).end()
  }

  fn default_end(&mut self) -> Result<()> {
    (**self).default_end()
  }

  fn reset(&mut self) -> Result<()> {
    (**self).reset()
  }

  fn default_reset(&mut self) -> Result<()> {
    (**self).default_reset()
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    (**self).get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    (**self).get_attribute_source_mut()
  }

  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    (**self).set_reader(input)
  }
}
