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
use crate::analysis::common::analysis_impl::core::whitespace_analyzer::WhitespaceAnalyzerTS;
use crate::core::analysis::dummy::dummy_token_stream::DummyTokenStream;
#[cfg(not(test))]
use crate::core::analysis::filtering_token_filter::{
  FilteringTokenFilter, FilteringTokenFilterBase,
};
use crate::core::analysis::lower_case_filter::LowerCaseFilter;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::standard::standard_analyzer::StandardAnalyzerTS;
use crate::core::analysis::token_attributes::bytes_term_attribute_impl::BytesTermAttributeImpl;
use crate::core::analysis::token_attributes::packed_token_attribute_impl::{
  PackedTokenAttribute, PackedTokenAttributeImpl,
};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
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

pub trait TokenStream: Closeable {
  type Attrs: TokenStreamAttributes;

  /// Whether this stream itself is a caching filter, independent of whether
  /// its cache has already been populated.
  fn is_caching_token_filter(&self) -> bool {
    false
  }

  /// Forward a direct term-vector source through stream holders. The callback
  /// borrows a private highlighter value so this remains object safe even
  /// when the stream and its concrete Terms type have both been erased.
  #[doc(hidden)]
  fn with_term_vector_terms(
    &self,
    _visit: &mut dyn FnMut(&dyn std::any::Any) -> Result<()>,
  ) -> Result<()> {
    Ok(())
  }

  fn increment_token(&mut self) -> Result<bool> {
    Err(LuceneError::unsupported_operation(
      "must be implemented by sub",
    ))
  }
  fn end(&mut self) -> Result<()>;
  fn default_end(&mut self) -> Result<()> {
    self.get_attribute_source_mut().end_attributes();
    Ok(())
  }
  fn reset(&mut self) -> Result<()> {
    Ok(())
  }
  fn default_reset(&mut self) -> Result<()> {
    Ok(())
  }
  fn get_attribute_source(&self) -> &Self::Attrs;
  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs;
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

#[cfg(not(test))]
impl<T: ConcreteTokenStream, V: FilteringTokenFilterBase> ConcreteTokenStream
  for FilteringTokenFilter<T, V>
{
}

/// An analyzer's built-in stream can lend a concrete stream after reset.
#[cfg(not(test))]
pub(crate) trait BuiltinTokenStream: TokenStream<Attrs = Attributes> {
  /// Borrows the indexing stream when the attributes match its concrete layout.
  fn concrete_stream(&mut self) -> Option<impl ConcreteTokenStream + '_>;
}

pub struct TokenStreamBase<A = Attributes> {
  pub(crate) att: A,
}
impl<A> TokenStreamBase<A> {
  pub fn new(att: A) -> Self {
    Self { att }
  }
}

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

            fn with_term_vector_terms(
                &self,
                visit: &mut dyn FnMut(&dyn std::any::Any) -> Result<()>,
            ) -> Result<()> {
                match self { $( Self::$Variant(inner) => inner.with_term_vector_terms(visit), )+ }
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
      Dummy: $dummy:ident, Custom: $custom:ident $(,)?
    }
  ) => {
    either_token_stream!(pub $name { $( $variant: $slot, )+ Dummy: $dummy, Custom: $custom });

    /// The concrete variants for built-in analyzers and the dynamic variant for caller streams.
    pub type AnalyzerTokenStreams = $name<$( $stream, )+ DummyTokenStream, CustomAnalyzerTokenStream>;

    impl_from_for_enum!(
      AnalyzerTokenStreams,
      $( $stream => $variant, )+
      DummyTokenStream => Dummy,
      CustomAnalyzerTokenStream => Custom,
    );

    #[cfg(not(test))]
    impl AnalyzerTokenStreams {
      /// Selects the indexing stream once, after its owner has been reset.
      pub(crate) fn visit_after_reset<V: TokenStreamVisitor>(&mut self, visitor: V) -> V::Output {
        match self {
          $( Self::$variant(stream) => visit_builtin_stream(stream, visitor), )+
          Self::Dummy(stream) => visitor.visit(stream),
          Self::Custom(stream) => visitor.visit(stream),
        }
      }
    }
  };
}

analyzer_token_streams!(TokenStreamEnum4 {
  builtins {
    Whitespace: A => WhitespaceAnalyzerTS,
    Standard: B => StandardAnalyzerTS,
  }
  Dummy: C,
  Custom: D,
});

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

type NormalizeTokenStreamEnum = TokenStreamEnum3<
  crate::core::analysis::analyzer::StringTokenStream,
  LowerCaseFilter<Box<NormalizeTokenStream>>,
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

  fn with_term_vector_terms(
    &self,
    visit: &mut dyn FnMut(&dyn std::any::Any) -> Result<()>,
  ) -> Result<()> {
    (**self).with_term_vector_terms(visit)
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

  fn with_term_vector_terms(
    &self,
    visit: &mut dyn FnMut(&dyn std::any::Any) -> Result<()>,
  ) -> Result<()> {
    self.0.with_term_vector_terms(visit)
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

  fn with_term_vector_terms(
    &self,
    visit: &mut dyn FnMut(&dyn std::any::Any) -> Result<()>,
  ) -> Result<()> {
    (**self).with_term_vector_terms(visit)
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

  fn with_term_vector_terms(
    &self,
    visit: &mut dyn FnMut(&dyn std::any::Any) -> Result<()>,
  ) -> Result<()> {
    (**self).with_term_vector_terms(visit)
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

  fn with_term_vector_terms(
    &self,
    visit: &mut dyn FnMut(&dyn std::any::Any) -> Result<()>,
  ) -> Result<()> {
    (**self).with_term_vector_terms(visit)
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
