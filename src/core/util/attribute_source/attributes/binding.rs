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
use super::{AttributeKey, StoredAttribute};
use crate::core::analysis::token_attributes::bytes_term_attribute::BytesTermAttribute;
use crate::core::analysis::token_attributes::char_term_attribute::CharTermAttribute;
use crate::core::analysis::token_attributes::flags_attribute::FlagsAttribute;
use crate::core::analysis::token_attributes::keyword_attribute::KeywordAttribute;
use crate::core::analysis::token_attributes::offset_attribute::OffsetAttribute;
use crate::core::analysis::token_attributes::payload_attribute::PayloadAttribute;
use crate::core::analysis::token_attributes::position_increment_attribute::PositionIncrementAttribute;
use crate::core::analysis::token_attributes::position_length_attribute::PositionLengthAttribute;
use crate::core::analysis::token_attributes::term_frequency_attribute::TermFrequencyAttribute;
use crate::core::analysis::token_attributes::term_to_bytes_ref_attribute::TermToBytesRefAttribute;
use crate::core::analysis::token_attributes::type_attribute::TypeAttribute;
use crate::core::index::BytesRef;
use crate::core::search::boost_attribute::BoostAttribute;
use crate::core::search::max_non_competitive_boost_attribute::MaxNonCompetitiveBoostAttribute;
use crate::core::util::attribute::Attribute;
use crate::core::util::attribute_impl::AttributeImpl;
use crate::core::util::clone::TryClone;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::any::{Any, TypeId};
#[cfg(any(test, debug_assertions))]
use std::collections::HashSet;
use std::sync::Arc;

macro_rules! attribute_bindings {
  ($attribute:ident; $(
    $(#[$docs:meta])*
    $key:ident, $constructor:ident: $interface:ident {
      $($method:ident: $signature:ty => $callback:expr),+ $(,)?
    }
  ),+ $(,)?) => {
    /// Binds an attribute key to an implementation.
    /// Use the named constructor for a built-in key, or [`Self::custom`]
    /// to look up a custom attribute by its marker type.
    pub struct AttributeBinding<$attribute>(Binding<$attribute>);

    enum Binding<$attribute> {
      $($key { $($method: $signature,)+ },)+
      Custom(TypeId),
    }

    impl<$attribute> AttributeBinding<$attribute> {
      $(
        $(#[$docs])*
        pub fn $constructor() -> Self
        where
          $attribute: $interface,
        {
          Self(Binding::$key {
            $($method: $callback,)+
          })
        }
      )+

      /// Binds a marker type to an implementation for concrete typed lookup.
      pub fn custom<Marker: 'static>() -> Self {
        Self(Binding::Custom(TypeId::of::<Marker>()))
      }

      pub(super) fn key(&self) -> AttributeKey {
        match &self.0 {
          $(Binding::$key { .. } => AttributeKey::$key,)+
          Binding::Custom(marker) => AttributeKey::Custom(*marker),
        }
      }
    }

    struct Accessors<$attribute> {
      $($($method: Option<$signature>,)+)+
    }

    impl<$attribute> Accessors<$attribute> {
      fn new(bindings: Vec<AttributeBinding<$attribute>>) -> Self {
        let mut accessors = Self { $($($method: None,)+)+ };
        for binding in bindings {
          match binding.0 {
            $(
              Binding::$key { $($method,)+ } => {
                $(accessors.$method = Some($method);)+
              },
            )+
            Binding::Custom(_) => {},
          }
        }
        accessors
      }
    }
  };
}

attribute_bindings! {
  A;
  /// Binds the character term key to the type's `CharTermAttribute` implementation.
  CharTerm, char_term: CharTermAttribute {
    length: fn(&A) -> Result<usize> => |value| Ok(value.length()),
    copy_buffer: fn(&mut A, &[char], usize, usize) -> Result<()> => A::copy_buffer,
    buffer_mut: fn(&mut A) -> Result<&mut [char]> => |value| Ok(value.buffer_mut()),
    buffer: fn(&A) -> Result<&[char]> => |value| Ok(value.buffer()),
    resize_buffer: fn(&mut A, usize) -> Result<&mut [char]> => A::resize_buffer,
    set_length: fn(&mut A, usize) -> Result<()> => |value, length| value.set_length(length).map(|_| ()),
    set_empty: fn(&mut A) -> Result<()> => |value| {
      value.set_empty();
      Ok(())
    },
    append_range: fn(&mut A, Option<&str>, usize, usize) -> Result<()> =>
      |value, text, start, end| value.append_range(text, start, end).map(|_| ()),
    append_char: fn(&mut A, char) -> Result<()> => |value, ch| value.append_char(ch).map(|_| ()),
    append_str: fn(&mut A, Option<&str>) -> Result<()> => |value, text| value.append_str(text).map(|_| ()),
  },
  /// Binds the offset key to the type's `OffsetAttribute` implementation.
  Offset, offset: OffsetAttribute {
    start_offset: fn(&A) -> Result<i32> => |value| Ok(value.start_offset()),
    set_offset: fn(&mut A, i32, i32) -> Result<()> => A::set_offset,
    end_offset: fn(&A) -> Result<i32> => |value| Ok(value.end_offset()),
  },
  /// Binds the mutable byte term key to the type's `BytesTermAttribute` implementation.
  BytesTerm, bytes_term: BytesTermAttribute {
    set_bytes_ref: fn(&mut A, Option<BytesRef<Vec<u8>>>) -> Result<()> => A::set_bytes_ref,
  },
  /// Binds the position increment key to the type's `PositionIncrementAttribute` implementation.
  PositionIncrement, position_increment: PositionIncrementAttribute {
    get_position_increment: fn(&A) -> Result<i32> => |value| Ok(value.get_position_increment()),
    set_position_increment: fn(&mut A, i32) -> Result<()> => A::set_position_increment,
  },
  /// Binds the payload key to the type's `PayloadAttribute` implementation.
  Payload, payload: PayloadAttribute {
    get_payload: fn(&A) -> Result<Option<&BytesRef<Vec<u8>>>> => |value| Ok(value.get_payload()),
    set_payload: fn(&mut A, Option<BytesRef<Vec<u8>>>) -> Result<()> => |value, payload| {
      value.set_payload(payload);
      Ok(())
    },
  },
  /// Binds the term-to-bytes key to the type's `TermToBytesRefAttribute` implementation.
  TermToBytesRef, term_to_bytes_ref: TermToBytesRefAttribute {
    get_bytes_ref: fn(&mut A) -> Result<Option<&BytesRef<Vec<u8>>>> => A::get_bytes_ref,
  },
  /// Binds the term frequency key to the type's `TermFrequencyAttribute` implementation.
  TermFrequency, term_frequency: TermFrequencyAttribute {
    set_term_frequency: fn(&mut A, i32) -> Result<()> => A::set_term_frequency,
    get_term_frequency: fn(&A) -> Result<i32> => |value| Ok(value.get_term_frequency()),
  },
  /// Binds the position length key to the type's `PositionLengthAttribute` implementation.
  PositionLength, position_length: PositionLengthAttribute {
    set_position_length: fn(&mut A, i32) -> Result<()> => A::set_position_length,
    get_position_length: fn(&A) -> Result<i32> => |value| Ok(value.get_position_length()),
  },
  /// Binds the keyword key to the type's `KeywordAttribute` implementation.
  Keyword, keyword: KeywordAttribute {
    is_keyword: fn(&A) -> Result<bool> => A::is_keyword,
    set_keyword: fn(&mut A, bool) -> Result<()> => A::set_keyword,
  },
  /// Binds the flags key to the type's `FlagsAttribute` implementation.
  Flags, flags: FlagsAttribute {
    get_flags: fn(&A) -> Result<i32> => |value| Ok(value.get_flags()),
    set_flags: fn(&mut A, i32) -> Result<()> => |value, flags| {
      value.set_flags(flags);
      Ok(())
    },
  },
  /// Binds the boost key to the type's `BoostAttribute` implementation.
  Boost, boost: BoostAttribute {
    set_boost: fn(&mut A, f32) -> Result<()> => |value, boost| {
      value.set_boost(boost);
      Ok(())
    },
    get_boost: fn(&A) -> Result<f32> => |value| Ok(value.get_boost()),
  },
  /// Binds the maximum non-competitive boost key to the type's `MaxNonCompetitiveBoostAttribute` implementation.
  MaxNonCompetitiveBoost, max_non_competitive_boost: MaxNonCompetitiveBoostAttribute {
    set_max_non_competitive_boost: fn(&mut A, f32) -> Result<()> => |value, boost| {
      value.set_max_non_competitive_boost(boost);
      Ok(())
    },
    get_max_non_competitive_boost: fn(&A) -> Result<f32> =>
      |value| Ok(value.get_max_non_competitive_boost()),
    set_competitive_term: fn(&mut A, Option<BytesRef<Vec<u8>>>) -> Result<()> => |value, term| {
      value.set_competitive_term(term);
      Ok(())
    },
    get_competitive_term: fn(&A) -> Result<Option<&BytesRef<Vec<u8>>>> =>
      |value| Ok(value.get_competitive_term()),
  },
  /// Binds the token type key to the type's `TypeAttribute` implementation.
  Type, type_: TypeAttribute {
    type_: fn(&A) -> Result<&str> => |value| Ok(value.type_()),
    set_type: fn(&mut A, &str) -> Result<()> => |value, type_| {
      value.set_type(type_);
      Ok(())
    },
  },
}

/// Stores a concrete implementation and the accessors validated at registration.
pub(super) struct RegisteredAttribute<A> {
  value: A,
  accessors: Arc<Accessors<A>>,
}

impl<A> RegisteredAttribute<A> {
  pub(super) fn new(value: A, bindings: Vec<AttributeBinding<A>>) -> Self {
    Self {
      value,
      accessors: Arc::new(Accessors::new(bindings)),
    }
  }
}

impl<A: Attribute> Attribute for RegisteredAttribute<A> {
  #[cfg(any(test, debug_assertions))]
  fn get_attribute_name(&self) -> Result<&HashSet<String>> {
    self.value.get_attribute_name()
  }
}

macro_rules! bound_attribute_access {
  (shared $key:ident, $method:ident($($argument:ident: $ty:ty),*) -> $ret:ty) => {
    fn $method(&self, $($argument: $ty),*) -> Result<$ret> {
      let accessor = self.accessors.$method
        .ok_or_else(|| LuceneError::unsupported_operation(stringify!($key)))?;
      accessor(&self.value, $($argument),*)
    }
  };
  (mutable $key:ident, $method:ident($($argument:ident: $ty:ty),*) -> $ret:ty) => {
    fn $method(&mut self, $($argument: $ty),*) -> Result<$ret> {
      let accessor = self.accessors.$method
        .ok_or_else(|| LuceneError::unsupported_operation(stringify!($key)))?;
      accessor(&mut self.value, $($argument),*)
    }
  };
  (chaining $key:ident, $method:ident($($argument:ident: $ty:ty),*)) => {
    bound_attribute_access!(mutable $key, $method($($argument: $ty),*) -> ());
  };
  (optional shared $key:ident, $method:ident()) => {
    fn $method(&self) -> Result<Option<&BytesRef<Vec<u8>>>> {
      match self.accessors.$method {
        Some(accessor) => accessor(&self.value),
        None => Ok(None),
      }
    }
  };
  (optional mutable $key:ident, $method:ident()) => {
    fn $method(&mut self) -> Result<Option<&BytesRef<Vec<u8>>>> {
      match self.accessors.$method {
        Some(accessor) => accessor(&mut self.value),
        None => Ok(None),
      }
    }
  };
}

impl<A> StoredAttribute for RegisteredAttribute<A>
where
  A: AttributeImpl<AttributeImpl = A> + TryClone + Send + Sync + 'static,
{
  fn as_any(&self) -> &dyn Any {
    &self.value
  }

  fn as_any_mut(&mut self) -> &mut dyn Any {
    &mut self.value
  }

  fn clone_attribute(&self) -> Result<Box<dyn StoredAttribute>> {
    Ok(Box::new(Self {
      value: self.value.try_clone()?,
      accessors: Arc::clone(&self.accessors),
    }))
  }

  fn copy_to(&self, target: &mut dyn Any) -> Result<()> {
    let target = target.downcast_mut::<A>().ok_or_else(|| {
      LuceneError::illegal_argument("target uses a different attribute implementation")
    })?;
    self.value.copy_to(target)
  }

  attribute_methods!(bound_attribute_access);

  fn clear(&mut self) {
    self.value.clear();
  }

  fn end(&mut self) {
    self.value.end();
  }
}
