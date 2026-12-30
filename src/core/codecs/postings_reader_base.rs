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
use crate::core::codecs::block_term_state::{BlockTermState, TermStateEnum};
use crate::core::index::field_info::FieldInfo;
use crate::core::index::impacts_enum::ImpactsEnum;
use crate::core::index::postings_enum::PostingsEnum;
use crate::core::index::segment_info::SegmentInfo;
use crate::core::index::segment_read_state::SegmentReadState;
use crate::core::index::term_state::TermState;
use crate::core::store::directory::Directory;
use crate::core::store::{DataInput, IndexInput};
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use std::fmt::Display;
use std::sync::Arc;

/// A terms dictionary uses one postings reader to create [`PostingsEnum`] and
/// [`ImpactsEnum`] iterators. During initialization the dictionary supplies
/// `terms_in`, an index input containing the data written by the corresponding
/// [`PostingsWriterBase`](crate::core::codecs::postings_writer_base::PostingsWriterBase).
///
/// This API is experimental.
pub trait PostingsReaderBase: Display + CloseableRef {
  // Keep the reader interface independent of the block tree so other term dictionaries can use
  // it.
  type TermState: TermState + AsRef<BlockTermState> + AsMut<BlockTermState> + Into<TermStateEnum>;
  type TermStateRef<'a>: From<&'a Self::TermState>
    + TryFrom<&'a TermStateEnum, Error = &'static str>
    + std::ops::Deref<Target = Self::TermState>
  where
    Self::TermState: 'a;
  type TermStateMut<'a>: From<&'a mut Self::TermState>
    + TryFrom<&'a mut TermStateEnum, Error = &'static str>
    + std::ops::DerefMut<Target = Self::TermState>
  where
    Self::TermState: 'a;
  /// Performs any initialization, such as reading and verifying the header
  /// from the provided terms dictionary [`IndexInput`].
  fn init<D1, D2, II>(
    &self,
    terms_in: &mut II,
    state: &SegmentReadState<D1>,
    segment_info: &SegmentInfo<D2>,
  ) -> Result<()>
  where
    D1: Directory,
    II: IndexInput;

  /// Return a newly created empty [`TermState`].
  fn new_term_state(&self) -> Result<Self::TermState>;

  /// Decodes the next term's postings metadata into the supplied state.
  /// An absolute entry can be decoded independently. For a delta entry,
  /// the state must still contain the previous term's file pointers.
  ///
  /// See [`PostingsWriterBase::encode_term`](crate::core::codecs::postings_writer_base::PostingsWriterBase::encode_term).
  fn decode_term<'a, DI, S, E>(
    &self,
    input: &mut DI,
    field_info: &Arc<FieldInfo>,
    state: S,
    absolute: bool,
  ) -> Result<()>
  where
    DI: DataInput,
    Self::TermState: 'a,
    S: TryInto<Self::TermStateMut<'a>, Error = E>,
    E: Display;

  /// Iterator type returned by [`Self::postings`].
  type PostingsEnum: PostingsEnum;
  /// Returns postings for the given field and term. Consume all the required
  /// information from `state` during this call, since the caller may immediately
  /// reuse the term state.
  fn postings<'a, S, E>(
    &self,
    field_info: &FieldInfo,
    state: S,
    reuse: Option<Self::PostingsEnum>,
    flags: i32,
  ) -> Result<Option<Self::PostingsEnum>>
  where
    Self::TermState: 'a,
    S: TryInto<Self::TermStateRef<'a>, Error = E>,
    E: Display;

  /// Returns `true` if the supplied postings iterator was reset in place.
  /// The default returns `false`, leaving the caller to request an iterator
  /// via [`Self::postings`].
  #[doc(hidden)]
  fn try_reuse_postings<'a, S, E>(
    &self,
    _field_info: &FieldInfo,
    _state: S,
    _reuse: &mut Self::PostingsEnum,
    _flags: i32,
  ) -> Result<bool>
  where
    Self::TermState: 'a,
    S: TryInto<Self::TermStateRef<'a>, Error = E>,
    E: Display,
  {
    Ok(false)
  }

  type ImpactsEnum: ImpactsEnum;
  /// Returns an impacts iterator for the requested field, term state and flags.
  ///
  /// See also:
  /// - [`postings`](Self::postings)
  fn impacts<'a, S, E>(
    &self,
    field_info: &FieldInfo,
    state: S,
    flags: i32,
  ) -> Result<Self::ImpactsEnum>
  where
    Self::TermState: 'a,
    S: TryInto<Self::TermStateRef<'a>, Error = E>,
    E: Display;

  /// Checks consistency of this reader.
  ///
  /// Note that this may be costly in terms of I/O, e.g. may involve computing
  /// a checksum value against large data files.
  fn check_integrity(&self) -> Result<()>;
}
