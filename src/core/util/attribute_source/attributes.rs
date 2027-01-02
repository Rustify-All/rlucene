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
use super::AttributeSource;
use crate::analysis::token_attributes::flags_attribute_impl::FlagsAttributeImpl;
use crate::analysis::token_attributes::keyword_attribute_impl::KeywordAttributeImpl;
use crate::analysis::token_attributes::payload_attribute_impl::PayloadAttributeImpl;
use crate::core::analysis::token_attributes::bytes_term_attribute_impl::BytesTermAttributeImpl;
use crate::core::analysis::token_attributes::char_term_attribute::CharTermAttribute;
use crate::core::analysis::token_attributes::packed_token_and_binary::BinaryTokenStreamAttributeImpl;
use crate::core::analysis::token_attributes::packed_token_attribute_impl::{
  PackedTokenAttribute, PackedTokenAttributeImpl,
};
use crate::core::analysis::token_stream::TokenStreamAttributes;
use crate::core::index::BytesRef;
use crate::core::search::boost_attribute_impl::BoostAttributeImpl;
use crate::core::util::attribute::Attribute;
use crate::core::util::attribute_impl::AttributeImpl;
use crate::core::util::clone::TryClone;
use crate::core::util::error::lucene_error::{LuceneError, Result};
#[cfg(test)]
use crate::test_framework::core::analysis::base_token_stream_test_case::CheckClearAttributesAttribute;
#[cfg(test)]
use crate::test_framework::core::index::term_vectors::RandomTokenStreamAttr;
use smallvec::SmallVec;
use std::any::{Any, TypeId};
#[cfg(any(test, debug_assertions))]
use std::collections::HashSet;
use std::fmt::{Display, Formatter};

pub use binding::AttributeBinding;
use binding::RegisteredAttribute;

/// Identifies an attribute independently of its implementation.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum AttributeKey {
  CharTerm,
  Offset,
  BytesTerm,
  PositionIncrement,
  Payload,
  TermToBytesRef,
  TermFrequency,
  PositionLength,
  Keyword,
  Flags,
  Boost,
  MaxNonCompetitiveBoost,
  Type,
  Custom(TypeId),
}

impl AttributeKey {
  /// Identifies a custom attribute by its marker type.
  pub fn of<A: 'static>() -> Self {
    Self::Custom(TypeId::of::<A>())
  }
}

const PACKED_INTERFACES: &[AttributeKey] = &[
  AttributeKey::Type,
  AttributeKey::PositionIncrement,
  AttributeKey::PositionLength,
  AttributeKey::Offset,
  AttributeKey::TermFrequency,
  AttributeKey::CharTerm,
  AttributeKey::TermToBytesRef,
  #[cfg(test)]
  AttributeKey::Flags,
  #[cfg(test)]
  AttributeKey::Payload,
];

const BYTES_INTERFACES: &[AttributeKey] = &[AttributeKey::BytesTerm, AttributeKey::TermToBytesRef];

const INDEXING_DEFAULTS: &[AttributeKey] = &[
  AttributeKey::TermFrequency,
  AttributeKey::PositionIncrement,
  AttributeKey::Offset,
];

/// A snapshot of the implementations registered in an attribute source.
pub struct State(SmallVec<Implementation, 1>);

impl TryClone for State {
  fn try_clone(&self) -> Result<Self> {
    self
      .0
      .iter()
      .map(Implementation::try_clone)
      .collect::<Result<_>>()
      .map(Self)
  }
}

/// The attributes of a token stream. Each attribute key resolves to its first
/// registered implementation. Implementations are visited in insertion order
/// and can serve several keys.
pub struct Attributes {
  // Keep these lists in sync. Each key stores an index into the implementations in
  // insertion order.
  implementations: SmallVec<Implementation, 1>,
  interfaces: SmallVec<(AttributeKey, usize), 8>,
  #[cfg(any(test, debug_assertions))]
  names: HashSet<String>,
}

impl Attributes {
  /// Creates an empty source. Tokenizers register their concrete attributes
  /// when they construct the source.
  pub fn new() -> Self {
    Self {
      implementations: SmallVec::new(),
      interfaces: SmallVec::new(),
      #[cfg(any(test, debug_assertions))]
      names: HashSet::new(),
    }
  }

  /// Visits the registered attribute keys in insertion order.
  pub fn get_attribute_classes_iterator(&self) -> impl Iterator<Item = AttributeKey> + '_ {
    self.interfaces.iter().map(|(interface, _)| *interface)
  }

  /// Visits each registered implementation once in insertion order.
  /// A single implementation can serve several keys, so this iterator may
  /// be shorter than [`Self::get_attribute_classes_iterator`].
  pub fn get_attribute_impls_iterator(&self) -> impl Iterator<Item = &dyn Any> + '_ {
    self.implementations.iter().map(Implementation::as_any)
  }

  /// Registers the implementation for each unclaimed key in `bindings`.
  /// A built-in key requires its corresponding attribute trait.
  /// An implementation type already present is registered only once. If every
  /// key is already bound, the new value is discarded. Use [`Self::get_attribute`]
  /// after registration to check which implementation supplies the requested key.
  pub fn add_attribute_impl<A, I>(&mut self, implementation: A, bindings: I)
  where
    A: AttributeImpl<AttributeImpl = A> + TryClone + Send + Sync + 'static,
    I: IntoIterator<Item = AttributeBinding<A>>,
  {
    let bindings: Vec<_> = bindings.into_iter().collect();
    let interfaces: SmallVec<_, 8> = bindings.iter().map(AttributeBinding::key).collect();
    let implementation = if TypeId::of::<A>() == TypeId::of::<PackedTokenAttribute>() {
      // Keep the built-in accessors available if a consumer later needs to
      // bind another key to the same packed token.
      let attribute = expect_invariant!(
        (Box::new(implementation) as Box<dyn Any>).downcast::<PackedTokenAttribute>(),
        "the type ID was checked before downcasting PackedTokenAttribute",
      );
      Implementation::PackedToken {
        attribute: *attribute,
        complete: PACKED_INTERFACES.iter().all(|key| interfaces.contains(key)),
      }
    } else {
      Implementation::Custom(Box::new(RegisteredAttribute::new(implementation, bindings)))
    };
    self.add_implementation(implementation, interfaces);
  }

  /// Returns whether the source has any registered attributes.
  pub fn has_attributes(&self) -> bool {
    !self.interfaces.is_empty()
  }

  /// Returns whether this attribute key has already been registered.
  pub fn has_attribute(&self, interface: AttributeKey) -> bool {
    self.implementation_index(interface).is_some()
  }

  /// Borrows a registered attribute by concrete type. Returns `None` if the key
  /// is missing or bound to another type. Use [`Self::has_attribute`] to test for
  /// an optional key independently of the implementation.
  pub fn get_attribute<A: 'static>(&self, interface: AttributeKey) -> Option<&A> {
    self.implementation(interface)?.as_any().downcast_ref()
  }

  /// Mutably borrows a registered attribute with its concrete implementation type.
  pub fn get_attribute_mut<A: 'static>(&mut self, interface: AttributeKey) -> Option<&mut A> {
    self
      .implementation_mut(interface)?
      .as_any_mut()
      .downcast_mut()
  }

  /// Borrows two distinct implementations. Several keys can share one implementation,
  /// in which case a pair of mutable references cannot be returned.
  pub(crate) fn get_attributes_mut<A: 'static, B: 'static>(
    &mut self,
    first: AttributeKey,
    second: AttributeKey,
  ) -> Option<(&mut A, &mut B)> {
    let indices = [
      self.implementation_index(first)?,
      self.implementation_index(second)?,
    ];
    let [a, b] = self
      .implementations
      .as_mut_slice()
      .get_disjoint_mut(indices)
      .ok()?;
    Some((
      a.as_any_mut().downcast_mut()?,
      b.as_any_mut().downcast_mut()?,
    ))
  }

  /// Removes all attribute keys and their implementations.
  pub fn remove_all_attributes(&mut self) {
    self.interfaces.clear();
    self.implementations.clear();
    #[cfg(any(test, debug_assertions))]
    self.names.clear();
  }

  /// Captures the current values for [`Self::restore_state`] on this source or
  /// another compatible source. An empty source returns `None`. Capturing a
  /// nonempty source incurs the cost of cloning every implementation.
  pub fn capture_state(&self) -> Result<Option<State>> {
    if !self.has_attributes() {
      return Ok(None);
    }
    let implementations = self
      .implementations
      .iter()
      .map(Implementation::try_clone)
      .collect::<Result<_>>()?;
    Ok(Some(State(implementations)))
  }

  /// Copies the captured values into existing implementations of the same type.
  /// The target needs each concrete implementation in the snapshot. Sharing an
  /// attribute key alone is insufficient. Additional target implementations,
  /// for example one supplying offsets absent from the snapshot, stay unchanged.
  /// Call `clear_attributes` first to reset those values to their defaults.
  /// Passing `None` has no effect.
  pub fn restore_state(&mut self, state: Option<&State>) -> Result<()> {
    if let Some(state) = state {
      self.copy_implementations_from(&state.0)?;
    }
    Ok(())
  }

  /// Creates an independent source with the same key bindings and values.
  /// Use this for another token stream or to inspect and modify a snapshot
  /// before copying it back. Cloning the full source also duplicates key
  /// bindings and costs more than [`Self::capture_state`].
  pub fn clone_attributes(&self) -> Result<Self> {
    Ok(Self {
      // Clone each implementation once and preserve its position.
      implementations: self
        .implementations
        .iter()
        .map(Implementation::try_clone)
        .collect::<Result<_>>()?,
      // The copied key bindings now address the corresponding clones.
      interfaces: self.interfaces.clone(),
      #[cfg(any(test, debug_assertions))]
      names: self.names.clone(),
    })
  }

  /// Add missing bindings from another stream before copying its attribute values.
  /// An existing key must keep the same concrete implementation across all inputs.
  pub(crate) fn add_missing_attributes_from(&mut self, source: &Self) -> Result<()> {
    for &(key, index) in &source.interfaces {
      let implementation = &source.implementations[index];
      let type_id = implementation.as_any().type_id();
      if let Some(current) = self.implementation(key) {
        if current.as_any().type_id() != type_id {
          return Err(LuceneError::illegal_argument(
            "incompatible attribute implementations",
          ));
        }
      } else if let Some(i) = self
        .implementations
        .iter()
        .position(|item| item.as_any().type_id() == type_id)
      {
        // Several keys can refer to the same packed attribute. Bind this key to the existing
        // implementation so updates remain visible through every alias.
        self.register_interfaces(i, [key]);
      } else {
        self.add_implementation(implementation.try_clone()?, [key]);
      }
    }
    Ok(())
  }

  /// Copies values into the corresponding concrete implementations in `target`.
  /// All source implementation types must already be present there. This can
  /// restore a source saved with [`Self::clone_attributes`].
  pub fn copy_to(&self, target: &mut Self) -> Result<()> {
    target.copy_implementations_from(&self.implementations)
  }

  fn copy_implementations_from(&mut self, implementations: &[Implementation]) -> Result<()> {
    // Copy in snapshot order. A missing type or a failed copy leaves earlier
    // implementations updated.
    for source in implementations {
      let source_type = source.as_any().type_id();
      let target = self
        .implementations
        .iter_mut()
        .find(|target| Implementation::as_any(target).type_id() == source_type)
        .ok_or_else(|| {
          LuceneError::illegal_argument("target is missing an attribute implementation")
        })?;
      source.access().copy_to(target.as_any_mut())?;
    }
    Ok(())
  }

  fn add_implementation<I>(&mut self, implementation: Implementation, interfaces: I)
  where
    I: IntoIterator<Item = AttributeKey>,
  {
    let type_id = implementation.as_any().type_id();
    if self
      .get_attribute_impls_iterator()
      .any(|attribute| attribute.type_id() == type_id)
    {
      return;
    }

    // Register the keys supplied by this implementation at its prospective slot. Only
    // append it if it contributes at least one new binding.
    if self.register_interfaces(self.implementations.len(), interfaces) {
      #[cfg(any(test, debug_assertions))]
      if let Ok(names) = implementation.get_attribute_name() {
        self.names.extend(names.iter().cloned());
      }
      self.implementations.push(implementation);
    }
  }

  fn register_interfaces<I>(&mut self, index: usize, interfaces: I) -> bool
  where
    I: IntoIterator<Item = AttributeKey>,
  {
    let initial_size = self.interfaces.len();
    for interface in interfaces {
      if !self.has_attribute(interface) {
        self.interfaces.push((interface, index));
      }
    }
    self.interfaces.len() != initial_size
  }

  fn implementation_index(&self, interface: AttributeKey) -> Option<usize> {
    self
      .interfaces
      .iter()
      .find(|(candidate, _)| *candidate == interface)
      .map(|(_, index)| *index)
  }

  fn implementation(&self, interface: AttributeKey) -> Option<&Implementation> {
    let index = self.implementation_index(interface)?;
    self.implementations.get(index)
  }

  fn implementation_mut(&mut self, interface: AttributeKey) -> Option<&mut Implementation> {
    let index = self.implementation_index(interface)?;
    self.implementations.get_mut(index)
  }

  /// Adds the default token attributes if a required key is missing.
  /// Existing implementations keep their bindings and values.
  pub(crate) fn ensure_packed_token_attributes(&mut self, required: &[AttributeKey]) {
    self.ensure_packed_interfaces(required, PACKED_INTERFACES);
  }

  /// Registers the defaults needed by the indexer and returns whether the
  /// stream supplied a term attribute. A termless stream must stay termless
  /// when the same attribute source is reused for another field value.
  pub(crate) fn ensure_indexing_attributes(&mut self) -> bool {
    if self.packed_token().is_some() {
      return true;
    }
    let has_term = self.has_attribute(AttributeKey::TermToBytesRef);
    let interfaces = if has_term {
      PACKED_INTERFACES
    } else {
      INDEXING_DEFAULTS
    };
    self.ensure_packed_interfaces(INDEXING_DEFAULTS, interfaces);
    has_term
  }

  pub(crate) fn ensure_packed_interfaces(
    &mut self,
    required: &[AttributeKey],
    interfaces: &[AttributeKey],
  ) {
    debug_assert!(required.iter().all(|key| PACKED_INTERFACES.contains(key)));
    if self.packed_token().is_some() || required.iter().all(|key| self.has_attribute(*key)) {
      return;
    }

    // An earlier registration may have bound only some keys of the packed token.
    let packed_type = TypeId::of::<PackedTokenAttribute>();
    if let Some(index) = self
      .implementations
      .iter()
      .position(|implementation| implementation.as_any().type_id() == packed_type)
    {
      self.register_interfaces(index, interfaces.iter().copied());
      if interfaces == PACKED_INTERFACES
        && let Implementation::PackedToken { complete, .. } = &mut self.implementations[index]
      {
        *complete = true;
      }
    } else {
      let attribute = expect_invariant!(
        PackedTokenAttributeImpl::new(),
        "the default packed token attribute uses fixed built-in attribute definitions",
      );
      self.add_implementation(
        Implementation::PackedToken {
          attribute,
          complete: interfaces == PACKED_INTERFACES,
        },
        interfaces.iter().copied(),
      );
    }
  }

  fn add_packed_token_attribute(&mut self, attribute: PackedTokenAttribute) {
    self.add_implementation(
      Implementation::PackedToken {
        attribute,
        complete: true,
      },
      PACKED_INTERFACES.iter().copied(),
    );
  }

  /// Returns the packed token only when it is the sole implementation and
  /// was registered for the full set of packed token keys.
  #[inline]
  pub(crate) fn packed_token(&self) -> Option<&PackedTokenAttribute> {
    match self.implementations.as_slice() {
      [
        Implementation::PackedToken {
          attribute,
          complete: true,
        },
      ] => Some(attribute),
      _ => None,
    }
  }

  /// Borrows the sole, fully registered packed token for direct access in
  /// token and postings loops.
  #[inline]
  pub(crate) fn packed_token_mut(&mut self) -> Option<&mut PackedTokenAttribute> {
    match self.implementations.as_mut_slice() {
      [
        Implementation::PackedToken {
          attribute,
          complete: true,
        },
      ] => Some(attribute),
      _ => None,
    }
  }

  /// Returns the built-in pair with binary term bytes and packed token metadata.
  /// The binary stream registers `BytesTerm` first. When these are the only
  /// two implementations, `BytesTerm` supplies the binary term and term bytes,
  /// and the packed token supplies all remaining attributes.
  #[inline]
  pub(crate) fn binary_token_and_packed_mut(
    &mut self,
  ) -> Option<(&mut BytesTermAttributeImpl, &mut PackedTokenAttribute)> {
    match self.implementations.as_mut_slice() {
      [
        Implementation::BytesTerm(bytes),
        Implementation::PackedToken {
          attribute,
          complete: true,
        },
      ] => Some((bytes, attribute)),
      _ => None,
    }
  }

  /// Clears every implementation and returns the packed token if all the
  /// keys required by the tokenizer are bound to it.
  #[inline]
  pub(crate) fn clear_and_get_packed_for_tokenizer(
    &mut self,
    required: &[AttributeKey],
  ) -> Option<&mut PackedTokenAttribute> {
    match self.implementations.as_mut_slice() {
      [
        Implementation::PackedToken {
          attribute,
          complete: true,
        },
      ] => {
        AttributeImpl::clear(attribute);
        Some(attribute)
      },
      implementations => {
        Self::clear_mixed_and_get_packed(implementations, &self.interfaces, required)
      },
    }
  }

  fn clear_mixed_and_get_packed<'a>(
    implementations: &'a mut [Implementation],
    interfaces: &[(AttributeKey, usize)],
    required: &[AttributeKey],
  ) -> Option<&'a mut PackedTokenAttribute> {
    let mut packed = None;
    for (index, implementation) in implementations.iter_mut().enumerate() {
      match implementation {
        Implementation::PackedToken { attribute, .. } => {
          AttributeImpl::clear(attribute);
          packed = Some((index, attribute));
        },
        _ => implementation.access_mut().clear(),
      }
    }
    let (index, attribute) = packed?;
    required
      .iter()
      .all(|key| interfaces.contains(&(*key, index)))
      .then_some(attribute)
  }

  /// Clears attribute values, copies the string into the term buffer and
  /// sets the offsets to zero and `end_offset` for a single token.
  #[inline]
  pub(crate) fn set_string_token(&mut self, value: &str, end_offset: i32) -> Result<()> {
    if let Some(attribute) =
      self.clear_and_get_packed_for_tokenizer(&[AttributeKey::CharTerm, AttributeKey::Offset])
    {
      AttributeSource::append_str(attribute, Some(value))?;
      AttributeSource::set_offset(attribute, 0, end_offset)
    } else {
      self.append_str(Some(value))?;
      self.set_offset(0, end_offset)
    }
  }

  /// Clears attribute values and copies the optional binary value into the
  /// term attribute for stream replay.
  pub(crate) fn set_binary_token(&mut self, value: &Option<BytesRef<Vec<u8>>>) -> Result<()> {
    let mut bytes = None;
    for implementation in &mut self.implementations {
      match implementation {
        Implementation::BytesTerm(attribute) => {
          AttributeImpl::clear(attribute);
          bytes = Some(attribute);
        },
        Implementation::PackedToken { attribute, .. } => AttributeImpl::clear(attribute),
        _ => implementation.access_mut().clear(),
      }
    }
    if let Some(attribute) = bytes {
      AttributeSource::set_bytes_ref(attribute, value.clone())
    } else {
      self.set_bytes_ref(value.clone())
    }
  }

  /// Reads the character length and buffer from the same registered implementation.
  #[inline]
  pub(crate) fn char_term_buffer(&self) -> Result<(usize, &[char])> {
    if let Some(attribute) = self.packed_token() {
      return Ok((
        CharTermAttribute::length(attribute),
        CharTermAttribute::buffer(attribute),
      ));
    }
    let implementation = self
      .implementation(AttributeKey::CharTerm)
      .ok_or_else(|| LuceneError::unsupported_operation("CharTerm"))?;
    match implementation {
      Implementation::PackedToken { attribute, .. } => Ok((
        CharTermAttribute::length(attribute),
        CharTermAttribute::buffer(attribute),
      )),
      _ => {
        let attribute = implementation.access();
        Ok((attribute.length()?, attribute.buffer()?))
      },
    }
  }

  /// Reads the character length and borrows the buffer from the same implementation.
  #[inline]
  pub(crate) fn char_term_buffer_mut(&mut self) -> Result<(usize, &mut [char])> {
    let implementation = self
      .packed_or_registered_mut(AttributeKey::CharTerm)
      .ok_or_else(|| LuceneError::unsupported_operation("CharTerm"))?;
    match implementation {
      Implementation::PackedToken { attribute, .. } => Ok((
        CharTermAttribute::length(attribute),
        CharTermAttribute::buffer_mut(attribute),
      )),
      _ => {
        let attribute = implementation.access_mut();
        Ok((attribute.length()?, attribute.buffer_mut()?))
      },
    }
  }

  /// Adds to the position increment through the same binding for the read and write.
  #[inline]
  pub(crate) fn add_position_increment(&mut self, increment: i32) -> Result<()> {
    let implementation = self
      .packed_or_registered_mut(AttributeKey::PositionIncrement)
      .ok_or_else(|| LuceneError::unsupported_operation("PositionIncrement"))?;
    match implementation {
      Implementation::PackedToken { attribute, .. } => {
        let position = AttributeSource::get_position_increment(attribute)?;
        AttributeSource::set_position_increment(attribute, position + increment)
      },
      _ => {
        let attribute = implementation.access_mut();
        let position = attribute.get_position_increment()?;
        attribute.set_position_increment(position + increment)
      },
    }
  }

  #[inline]
  fn packed_or_registered_mut(&mut self, interface: AttributeKey) -> Option<&mut Implementation> {
    let index = if self.packed_token().is_some() && PACKED_INTERFACES.contains(&interface) {
      0
    } else {
      self.implementation_index(interface)?
    };
    self.implementations.get_mut(index)
  }

  /// Checks whether both keys are bound to the same stored implementation. Two missing keys do
  /// not count as a match.
  #[cfg(test)]
  pub(crate) fn shares_implementation(&self, first: AttributeKey, second: AttributeKey) -> bool {
    self
      .implementation_index(first)
      .is_some_and(|index| self.implementation_index(second) == Some(index))
  }

  #[cfg(test)]
  pub fn get_and_reset_clear_called(&mut self) -> Result<bool> {
    // A custom term attribute can be registered before the token carrying the clear marker.
    self
      .implementations
      .iter_mut()
      .find_map(|implementation| match implementation {
        Implementation::PackedToken { attribute, .. } => {
          Some(attribute.get_and_reset_clear_called())
        },
        Implementation::BytesTerm(attribute) => Some(attribute.get_and_reset_clear_called()),
        Implementation::RandomTokenStream(attribute) => {
          Some(attribute.get_and_reset_clear_called())
        },
        Implementation::Custom(_) => None,
      })
      .ok_or_else(|| LuceneError::unsupported_operation("no check-clear attribute"))
  }
}

impl From<PackedTokenAttribute> for Attributes {
  fn from(value: PackedTokenAttribute) -> Self {
    let mut source = Self::new();
    source.add_packed_token_attribute(value);
    source
  }
}

impl From<BytesTermAttributeImpl> for Attributes {
  fn from(value: BytesTermAttributeImpl) -> Self {
    let mut source = Self::new();
    source.add_implementation(
      Implementation::BytesTerm(value),
      BYTES_INTERFACES.iter().copied(),
    );
    source
  }
}

impl From<BinaryTokenStreamAttributeImpl> for Attributes {
  fn from(value: BinaryTokenStreamAttributeImpl) -> Self {
    let (bytes, packed) = value.into_parts();
    let mut source = Self::from(bytes);
    source.add_packed_token_attribute(packed);
    source
  }
}

#[cfg(test)]
impl From<RandomTokenStreamAttr> for Attributes {
  fn from(value: RandomTokenStreamAttr) -> Self {
    let mut source = Self::new();
    source.add_implementation(
      Implementation::RandomTokenStream(value),
      PACKED_INTERFACES.iter().copied(),
    );
    source
  }
}

impl Default for Attributes {
  fn default() -> Self {
    let mut source = Self::new();
    source.ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    source
  }
}

impl Attribute for Attributes {
  #[cfg(any(test, debug_assertions))]
  fn get_attribute_name(&self) -> Result<&HashSet<String>> {
    Ok(&self.names)
  }
}

impl Display for Attributes {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    if let Some(Implementation::PackedToken { attribute, .. }) =
      self.implementation(AttributeKey::CharTerm)
    {
      return attribute.fmt(f);
    }
    if let Some(Implementation::BytesTerm(attribute)) =
      self.implementation(AttributeKey::TermToBytesRef)
    {
      return attribute.fmt(f);
    }
    #[cfg(test)]
    if let Some(Implementation::RandomTokenStream(attribute)) =
      self.implementation(AttributeKey::CharTerm)
    {
      return attribute.fmt(f);
    }
    f.debug_list()
      .entries(self.get_attribute_classes_iterator())
      .finish()
  }
}

enum Implementation {
  PackedToken {
    attribute: PackedTokenAttribute,
    complete: bool,
  },
  BytesTerm(BytesTermAttributeImpl),
  #[cfg(test)]
  RandomTokenStream(RandomTokenStreamAttr),
  Custom(Box<dyn StoredAttribute>),
}

impl Implementation {
  fn try_clone(&self) -> Result<Self> {
    match self {
      Self::PackedToken {
        attribute,
        complete,
      } => Ok(Self::PackedToken {
        attribute: attribute.clone(),
        complete: *complete,
      }),
      Self::BytesTerm(attribute) => Ok(Self::BytesTerm(attribute.try_clone()?)),
      #[cfg(test)]
      Self::RandomTokenStream(attribute) => Ok(Self::RandomTokenStream(attribute.try_clone()?)),
      Self::Custom(attribute) => Ok(Self::Custom(attribute.clone_attribute()?)),
    }
  }

  fn as_any(&self) -> &dyn Any {
    match self {
      Self::PackedToken { attribute, .. } => attribute,
      Self::BytesTerm(attribute) => attribute,
      #[cfg(test)]
      Self::RandomTokenStream(attribute) => attribute,
      Self::Custom(attribute) => attribute.as_any(),
    }
  }

  fn as_any_mut(&mut self) -> &mut dyn Any {
    match self {
      Self::PackedToken { attribute, .. } => attribute,
      Self::BytesTerm(attribute) => attribute,
      #[cfg(test)]
      Self::RandomTokenStream(attribute) => attribute,
      Self::Custom(attribute) => attribute.as_any_mut(),
    }
  }

  fn access(&self) -> &dyn StoredAttribute {
    match self {
      Self::PackedToken { attribute, .. } => attribute,
      Self::BytesTerm(attribute) => attribute,
      #[cfg(test)]
      Self::RandomTokenStream(attribute) => attribute,
      Self::Custom(attribute) => attribute.as_ref(),
    }
  }

  fn access_mut(&mut self) -> &mut dyn StoredAttribute {
    match self {
      Self::PackedToken { attribute, .. } => attribute,
      Self::BytesTerm(attribute) => attribute,
      #[cfg(test)]
      Self::RandomTokenStream(attribute) => attribute,
      Self::Custom(attribute) => attribute.as_mut(),
    }
  }

  #[cfg(any(test, debug_assertions))]
  fn get_attribute_name(&self) -> Result<&HashSet<String>> {
    self.access().get_attribute_name()
  }
}

macro_rules! attribute_methods {
  ($emit:ident) => {
    $emit!(shared CharTerm, length() -> usize);
    $emit!(mutable CharTerm, copy_buffer(buffer: &[char], offset: usize, length: usize) -> ());
    $emit!(mutable CharTerm, buffer_mut() -> &mut [char]);
    $emit!(shared CharTerm, buffer() -> &[char]);
    $emit!(mutable CharTerm, resize_buffer(new_size: usize) -> &mut [char]);
    $emit!(chaining CharTerm, set_length(length: usize));
    $emit!(chaining CharTerm, set_empty());
    $emit!(chaining CharTerm, append_range(csq: Option<&str>, start: usize, end: usize));
    $emit!(chaining CharTerm, append_char(c: char));
    $emit!(chaining CharTerm, append_str(s: Option<&str>));
    $emit!(shared Offset, start_offset() -> i32);
    $emit!(mutable Offset, set_offset(start_offset: i32, end_offset: i32) -> ());
    $emit!(shared Offset, end_offset() -> i32);
    $emit!(mutable BytesTerm, set_bytes_ref(bytes: Option<BytesRef<Vec<u8>>>) -> ());
    $emit!(shared PositionIncrement, get_position_increment() -> i32);
    $emit!(mutable PositionIncrement, set_position_increment(position_increment: i32) -> ());
    $emit!(optional shared Payload, get_payload());
    $emit!(mutable Payload, set_payload(payload: Option<BytesRef<Vec<u8>>>) -> ());
    $emit!(optional mutable TermToBytesRef, get_bytes_ref());
    $emit!(mutable TermFrequency, set_term_frequency(term_frequency: i32) -> ());
    $emit!(shared TermFrequency, get_term_frequency() -> i32);
    $emit!(mutable PositionLength, set_position_length(position_length: i32) -> ());
    $emit!(shared PositionLength, get_position_length() -> i32);
    $emit!(shared Keyword, is_keyword() -> bool);
    $emit!(mutable Keyword, set_keyword(is_keyword: bool) -> ());
    $emit!(shared Flags, get_flags() -> i32);
    $emit!(mutable Flags, set_flags(flags: i32) -> ());
    $emit!(mutable Boost, set_boost(boost: f32) -> ());
    $emit!(shared Boost, get_boost() -> f32);
    $emit!(mutable MaxNonCompetitiveBoost, set_max_non_competitive_boost(boost: f32) -> ());
    $emit!(shared MaxNonCompetitiveBoost, get_max_non_competitive_boost() -> f32);
    $emit!(mutable MaxNonCompetitiveBoost, set_competitive_term(term: Option<BytesRef<Vec<u8>>>) -> ());
    $emit!(shared MaxNonCompetitiveBoost, get_competitive_term() -> Option<&BytesRef<Vec<u8>>>);
    $emit!(shared Type, type_() -> &str);
    $emit!(mutable Type, set_type(type_: &str) -> ());
  };
}

mod binding;

macro_rules! attribute_access_signature {
  (shared $key:ident, $method:ident($($argument:ident: $ty:ty),*) -> $ret:ty) => {
    fn $method(&self, $($argument: $ty),*) -> Result<$ret>;
  };
  (mutable $key:ident, $method:ident($($argument:ident: $ty:ty),*) -> $ret:ty) => {
    fn $method(&mut self, $($argument: $ty),*) -> Result<$ret>;
  };
  (chaining $key:ident, $method:ident($($argument:ident: $ty:ty),*)) => {
    attribute_access_signature!(mutable $key, $method($($argument: $ty),*) -> ());
  };
  (optional $access:ident $key:ident, $method:ident()) => {
    attribute_access_signature!($access $key, $method() -> Option<&BytesRef<Vec<u8>>>);
  };
}

// Dyn-compatible access to the existing attribute methods. The public
// AttributeSource trait keeps its generic and fluent Rust methods.
trait StoredAttribute: Attribute + Send + Sync {
  fn as_any(&self) -> &dyn Any;
  fn as_any_mut(&mut self) -> &mut dyn Any;
  fn clone_attribute(&self) -> Result<Box<dyn StoredAttribute>>;
  fn copy_to(&self, target: &mut dyn Any) -> Result<()>;
  attribute_methods!(attribute_access_signature);
  fn clear(&mut self);
  fn end(&mut self);
}

macro_rules! erased_attribute_access {
  (shared $key:ident, $method:ident($($argument:ident: $ty:ty),*) -> $ret:ty) => {
    fn $method(&self, $($argument: $ty),*) -> Result<$ret> {
      AttributeSource::$method(self, $($argument),*)
    }
  };
  (mutable $key:ident, $method:ident($($argument:ident: $ty:ty),*) -> $ret:ty) => {
    fn $method(&mut self, $($argument: $ty),*) -> Result<$ret> {
      AttributeSource::$method(self, $($argument),*)
    }
  };
  (chaining $key:ident, $method:ident($($argument:ident: $ty:ty),*)) => {
    fn $method(&mut self, $($argument: $ty),*) -> Result<()> {
      AttributeSource::$method(self, $($argument),*)?;
      Ok(())
    }
  };
  (optional $access:ident $key:ident, $method:ident()) => {
    erased_attribute_access!($access $key, $method() -> Option<&BytesRef<Vec<u8>>>);
  };
}

impl<T> StoredAttribute for T
where
  T: AttributeImpl<AttributeImpl = T> + AttributeSource + TryClone + Send + Sync + 'static,
{
  fn as_any(&self) -> &dyn Any {
    self
  }

  fn as_any_mut(&mut self) -> &mut dyn Any {
    self
  }

  fn clone_attribute(&self) -> Result<Box<dyn StoredAttribute>> {
    Ok(Box::new(self.try_clone()?))
  }

  fn copy_to(&self, target: &mut dyn Any) -> Result<()> {
    let target = target.downcast_mut::<T>().ok_or_else(|| {
      LuceneError::illegal_argument("target uses a different attribute implementation")
    })?;
    AttributeImpl::copy_to(self, target)
  }

  attribute_methods!(erased_attribute_access);

  fn clear(&mut self) {
    AttributeImpl::clear(self);
  }

  fn end(&mut self) {
    AttributeImpl::end(self);
  }
}

macro_rules! registered_attribute_access {
  (shared $key:ident, $method:ident($($argument:ident: $ty:ty),*) -> $ret:ty) => {
    #[inline]
    fn $method(&self, $($argument: $ty),*) -> Result<$ret> {
      if PACKED_INTERFACES.contains(&AttributeKey::$key)
        && let Some(attribute) = self.packed_token()
      {
        return AttributeSource::$method(attribute, $($argument),*);
      }
      self.implementation(AttributeKey::$key)
        .ok_or_else(|| LuceneError::unsupported_operation(stringify!($key)))?
        .access()
        .$method($($argument),*)
    }
  };
  (mutable CharTerm, buffer_mut() -> &mut [char]) => {
    fn buffer_mut(&mut self) -> Result<&mut [char]> {
      let implementation = self
        .packed_or_registered_mut(AttributeKey::CharTerm)
        .ok_or_else(|| LuceneError::unsupported_operation("CharTerm"))?;
      match implementation {
        Implementation::PackedToken { attribute, .. } => AttributeSource::buffer_mut(attribute),
        _ => implementation.access_mut().buffer_mut(),
      }
    }
  };
  (chaining CharTerm, set_length(length: usize)) => {
    fn set_length(&mut self, length: usize) -> Result<&mut Self> {
      let implementation = self
        .packed_or_registered_mut(AttributeKey::CharTerm)
        .ok_or_else(|| LuceneError::unsupported_operation("CharTerm"))?;
      match implementation {
        Implementation::PackedToken { attribute, .. } => AttributeSource::set_length(attribute, length).map(|_| ())?,
        _ => implementation.access_mut().set_length(length)?,
      }
      Ok(self)
    }
  };
  (mutable $key:ident, $method:ident($($argument:ident: $ty:ty),*) -> $ret:ty) => {
    fn $method(&mut self, $($argument: $ty),*) -> Result<$ret> {
      self.implementation_mut(AttributeKey::$key)
        .ok_or_else(|| LuceneError::unsupported_operation(stringify!($key)))?
        .access_mut()
        .$method($($argument),*)
    }
  };
  (chaining $key:ident, $method:ident($($argument:ident: $ty:ty),*)) => {
    fn $method(&mut self, $($argument: $ty),*) -> Result<&mut Self> {
      self.implementation_mut(AttributeKey::$key)
        .ok_or_else(|| LuceneError::unsupported_operation(stringify!($key)))?
        .access_mut()
        .$method($($argument),*)?;
      Ok(self)
    }
  };
  (optional shared $key:ident, $method:ident()) => {
    fn $method(&self) -> Result<Option<&BytesRef<Vec<u8>>>> {
      match self.implementation(AttributeKey::$key) {
        Some(implementation) => implementation.access().$method(),
        None => Ok(None),
      }
    }
  };
  (optional mutable $key:ident, $method:ident()) => {
    fn $method(&mut self) -> Result<Option<&BytesRef<Vec<u8>>>> {
      match self.implementation_mut(AttributeKey::$key) {
        Some(implementation) => implementation.access_mut().$method(),
        None => Ok(None),
      }
    }
  };
}

impl AttributeSource for Attributes {
  attribute_methods!(registered_attribute_access);

  fn append_term_attribute<C>(&mut self, term: Option<&mut C>) -> Result<&mut Self>
  where
    C: CharTermAttribute,
  {
    if let Some(term) = term {
      let length = AttributeSource::length(self)?;
      let new_length = length + term.length();
      AttributeSource::resize_buffer(self, new_length)?[length..new_length]
        .copy_from_slice(&term.buffer()[..term.length()]);
      AttributeSource::set_length(self, new_length)
    } else {
      AttributeSource::append_str(self, None)
    }
  }

  /// Calls `end` once per implementation to set its final field values.
  fn end_attributes(&mut self) {
    for implementation in &mut self.implementations {
      implementation.access_mut().end();
    }
  }

  /// Resets all supplied attributes by calling `clear` once per implementation.
  fn clear_attributes(&mut self) -> Result<()> {
    if let [Implementation::PackedToken { attribute, .. }] = self.implementations.as_mut_slice() {
      AttributeImpl::clear(attribute);
      return Ok(());
    }
    for implementation in &mut self.implementations {
      implementation.access_mut().clear();
    }
    Ok(())
  }
}

impl TokenStreamAttributes for Attributes {
  fn clone_attributes(&self) -> Result<Self> {
    Attributes::clone_attributes(self)
  }

  fn copy_attributes_to(&self, target: &mut Self) -> Result<()> {
    self.copy_to(target)
  }

  fn capture_state(&self) -> Result<Option<State>> {
    Attributes::capture_state(self)
  }

  fn restore_state(&mut self, state: Option<&State>) -> Result<()> {
    Attributes::restore_state(self, state)
  }

  #[inline]
  fn has_attribute(&self, key: AttributeKey) -> bool {
    if self.packed_token().is_some() {
      PACKED_INTERFACES.contains(&key)
    } else {
      Self::has_attribute(self, key)
    }
  }

  #[inline]
  fn ensure_packed_token_attributes(&mut self, required: &[AttributeKey]) {
    Self::ensure_packed_token_attributes(self, required);
  }

  fn ensure_flags_attribute(&mut self) {
    if !self.has_attribute(AttributeKey::Flags) {
      self.add_attribute_impl(FlagsAttributeImpl::default(), [AttributeBinding::flags()]);
    }
  }

  fn ensure_keyword_attribute(&mut self) {
    if !self.has_attribute(AttributeKey::Keyword) {
      self.add_attribute_impl(
        KeywordAttributeImpl::default(),
        [AttributeBinding::keyword()],
      );
    }
  }

  fn ensure_boost_attribute(&mut self) {
    // Preserve an existing boost binding, including one supplied by a custom token source.
    if !self.has_attribute(AttributeKey::Boost) {
      self.add_attribute_impl(BoostAttributeImpl::new(), [AttributeBinding::boost()]);
    }
  }

  fn ensure_payload_attribute(&mut self) {
    if !self.has_attribute(AttributeKey::Payload) {
      self.add_attribute_impl(PayloadAttributeImpl::new(), [AttributeBinding::payload()]);
    }
  }

  #[inline]
  fn ensure_indexing_attributes(&mut self) -> bool {
    Self::ensure_indexing_attributes(self)
  }

  #[inline]
  fn char_term_buffer(&self) -> Result<(usize, &[char])> {
    Self::char_term_buffer(self)
  }

  #[inline]
  fn char_term_buffer_mut(&mut self) -> Result<(usize, &mut [char])> {
    Self::char_term_buffer_mut(self)
  }

  #[inline]
  fn add_position_increment(&mut self, increment: i32) -> Result<()> {
    Self::add_position_increment(self, increment)
  }

  #[inline]
  fn clear_and_get_packed_for_tokenizer(
    &mut self,
    required: &[AttributeKey],
  ) -> Result<Option<&mut PackedTokenAttribute>> {
    Ok(Self::clear_and_get_packed_for_tokenizer(self, required))
  }

  #[inline]
  fn packed_token_mut(&mut self) -> Option<&mut PackedTokenAttribute> {
    Self::packed_token_mut(self)
  }

  #[inline]
  fn binary_token_and_packed_mut(
    &mut self,
  ) -> Option<(&mut BytesTermAttributeImpl, &mut PackedTokenAttribute)> {
    Self::binary_token_and_packed_mut(self)
  }
}

impl TokenStreamAttributes for PackedTokenAttribute {
  fn clone_attributes(&self) -> Result<Self> {
    Ok(self.clone())
  }

  fn copy_attributes_to(&self, target: &mut Self) -> Result<()> {
    AttributeImpl::copy_to(self, target)
  }

  fn capture_state(&self) -> Result<Option<State>> {
    // One packed implementation holds all the attributes of this source. Snapshot it once for all
    // its interfaces.
    let mut implementations = SmallVec::new();
    implementations.push(Implementation::PackedToken {
      attribute: self.clone(),
      complete: true,
    });
    Ok(Some(State(implementations)))
  }

  fn restore_state(&mut self, state: Option<&State>) -> Result<()> {
    if let Some(state) = state {
      // Copy into the existing destination, leaving unrelated attributes alone.
      for source in &state.0 {
        source.access().copy_to(self)?;
      }
    }
    Ok(())
  }

  #[inline]
  fn has_attribute(&self, key: AttributeKey) -> bool {
    PACKED_INTERFACES.contains(&key)
  }

  #[inline]
  fn char_term_buffer(&self) -> Result<(usize, &[char])> {
    Ok((
      CharTermAttribute::length(self),
      CharTermAttribute::buffer(self),
    ))
  }

  #[inline]
  fn char_term_buffer_mut(&mut self) -> Result<(usize, &mut [char])> {
    Ok((
      CharTermAttribute::length(self),
      CharTermAttribute::buffer_mut(self),
    ))
  }

  #[inline]
  fn clear_and_get_packed_for_tokenizer(
    &mut self,
    _required: &[AttributeKey],
  ) -> Result<Option<&mut PackedTokenAttribute>> {
    AttributeImpl::clear(self);
    Ok(Some(self))
  }
}
