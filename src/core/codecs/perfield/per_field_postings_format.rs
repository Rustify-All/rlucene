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

use crate::core::codecs::fields_consumer::FieldsConsumer;
use crate::core::codecs::fields_producer::{FieldPositions, FieldsProducer, ResolvedTerms};
use crate::core::codecs::norms_producer::NormsProducer;
use crate::core::codecs::perfield::per_field_merge_state::{
  FilterFieldsIterator, PerFieldMergeState,
};
use crate::core::codecs::postings_format::PostingsFormat;
use crate::core::index::field_info::FieldInfo;
use crate::core::index::fields::Fields;
use crate::core::index::index_options::IndexOptions;
use crate::core::index::index_reader::Identity;
use crate::core::index::merge_state::MergeStateAccess;
use crate::core::index::segment_info::SegmentInfo;
use crate::core::index::segment_read_state::SegmentReadState;
use crate::core::index::segment_write_state::SegmentWriteState;
use crate::core::store::directory::Directory;
use crate::core::store::{IndexInput, IndexOutput};
use crate::core::util::close::{Closeable, CloseableRef};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::iterator::IteratorExt;
use crate::core::util::merged_iterator::MergedIterator;
use crate::core::util::{HasIdentity, IOUtils};
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fmt::{Display, Formatter};
use std::sync::Arc;

/// Name of this [`PostingsFormat`].
pub const PER_FIELD_NAME: &str = "PerField40";

/// [`FieldInfo`] attribute name used to store the format
/// name for each field.
pub const PER_FIELD_FORMAT_KEY: &str = "PerFieldPostingsFormat.format";

/// [`FieldInfo`] attribute name used to store the segment
/// suffix name for each field.
pub const PER_FIELD_SUFFIX_KEY: &str = "PerFieldPostingsFormat.suffix";

/// Static-dispatch access to the format selection and name lookup needed by
/// [`PerFieldPostingsFormat`].
pub trait PerFieldPostingsFormatBase {
  type Format: PostingsFormat;

  /// Returns the postings format that should be used for writing new segments
  /// of `field`.
  ///
  /// The field-to-format mapping is written to the index, so this method is
  /// only invoked when writing, not when reading.
  fn get_postings_format_for_field(&self, field: &str) -> Result<&Self::Format>;
}

/// Selects a format for each field's postings. Fields assigned to the
/// same format instance share a writer. A numeric suffix distinguishes
/// instances with the same format name, as in `_1_Lucene101_0.doc`.
///
/// The field metadata records the name and suffix. On read, the name must
/// resolve through [`PostingsFormat::for_name`]. Fields with the same full
/// suffix share a producer.
///
/// This API is experimental.
pub struct PerFieldPostingsFormat<B> {
  base: Arc<B>,
  identity: Identity,
}

impl<B> Clone for PerFieldPostingsFormat<B> {
  fn clone(&self) -> Self {
    Self {
      base: Arc::clone(&self.base),
      identity: self.identity.clone(),
    }
  }
}

impl<B> PerFieldPostingsFormat<B> {
  /// Wraps the field selector in a new format. Clones share the selector
  /// and keep this format's identity.
  pub fn new(base: B) -> Self {
    Self {
      base: Arc::new(base),
      identity: Identity::new(),
    }
  }
}

impl<B> HasIdentity for PerFieldPostingsFormat<B> {
  fn identity(&self) -> &Identity {
    &self.identity
  }
}

/// Group of fields written by one postings format.
///
/// `state` is the custom segment-write state for this group of fields, with a
/// segment suffix unique to this postings format.
struct FieldsGroup<'a, 'fields, D> {
  fields: Vec<&'fields String>,
  #[allow(dead_code)]
  suffix: i32,
  state: SegmentWriteState<'a, D>,
}

type FieldsGroups<'a, 'b, 'fields, F, D> = Vec<(&'b F, FieldsGroup<'a, 'fields, D>)>;

struct FieldsGroupBuilder<'a, 'fields, D> {
  fields: Vec<&'fields String>,
  suffix: i32,
  state: SegmentWriteState<'a, D>,
}

impl<'a, 'fields, D> FieldsGroupBuilder<'a, 'fields, D> {
  fn new(suffix: i32, state: SegmentWriteState<'a, D>) -> Self {
    Self {
      fields: Vec::new(),
      suffix,
      state,
    }
  }

  fn add_field(&mut self, field: &'fields String) {
    self.fields.push(field);
  }

  fn build(mut self) -> FieldsGroup<'a, 'fields, D> {
    self.fields.sort_unstable();
    self.fields.dedup();
    FieldsGroup {
      fields: self.fields,
      suffix: self.suffix,
      state: self.state,
    }
  }
}

fn get_suffix<T>(format_name: &str, suffix: T) -> String
where
  T: Display,
{
  format!("{format_name}_{suffix}")
}

fn get_full_segment_suffix(
  field_name: &str,
  outer_segment_suffix: &str,
  segment_suffix: String,
) -> Result<String> {
  if outer_segment_suffix.is_empty() {
    Ok(segment_suffix)
  } else {
    // Nested formats would need to combine the outer and inner suffixes.
    // TODO: Test nested formats before allowing an outer segment suffix here.
    Err(LuceneError::illegal_state(format!(
      "cannot embed PerFieldPostingsFormat inside itself (field \"{field_name}\" returned PerFieldPostingsFormat)"
    )))
  }
}

pub struct FieldsWriter<B> {
  base: Arc<B>,
  /// First delegate close error; later close errors are suppressed into it.
  /// It is returned by [`Closeable::close`] so one close failure does not prevent
  /// the remaining formats from being written.
  close_error: Option<LuceneError>,
}

impl<B> FieldsWriter<B> {
  fn new(base: Arc<B>) -> Self {
    Self {
      base,
      close_error: None,
    }
  }
}

impl<B> FieldsWriter<B>
where
  B: PerFieldPostingsFormatBase,
{
  fn build_fields_group_mapping<'a, 'b, 'fields, D1, I>(
    base: &'b B,
    write_state: &SegmentWriteState<'a, D1>,
    indexed_field_names: &mut I,
  ) -> Result<FieldsGroups<'a, 'b, 'fields, B::Format, D1>>
  where
    D1: Directory,
    I: IteratorExt<Item = &'fields String>,
  {
    // Group fields by format identity. Each group has its own write state.
    let mut format_to_group_builders: HashMap<
      &'b Identity,
      (&'b B::Format, FieldsGroupBuilder<'a, 'fields, D1>),
    > = HashMap::new();

    // Track the last numeric suffix separately for each format name.
    let mut suffixes: HashMap<&str, i32> = HashMap::new();

    // Assign field -> PostingsFormat.
    while indexed_field_names.has_next()? {
      let field = indexed_field_names
        .next()?
        .ok_or_else(|| LuceneError::illegal_state("indexedFieldNames.has_next returned true"))?;
      let field_info = write_state
        .field_infos
        .field_info_by_name(field)?
        .ok_or_else(|| {
          LuceneError::illegal_state(format!("missing FieldInfo for field {field}"))
        })?;
      // TODO: Should the field's existing format attribute take precedence here?
      let format = base.get_postings_format_for_field(field)?;
      let format_name = format.get_name();
      let identity = format.identity();

      let group_builder = match format_to_group_builders.entry(identity) {
        Entry::Occupied(entry) => {
          let group_builder = &mut entry.into_mut().1;
          // Reuse the suffix assigned to this format instance.
          if !suffixes.contains_key(format_name) {
            return Err(LuceneError::illegal_state(format!(
              "no suffix for format name: {format_name}, expected: {}",
              group_builder.suffix
            )));
          }
          group_builder
        },
        Entry::Vacant(entry) => {
          // Start a group for this format instance.

          // Start at zero, then increment for each distinct instance with this name.
          let suffix = match suffixes.get_mut(format_name) {
            Some(suffix) => {
              *suffix += 1;
              *suffix
            },
            None => {
              suffixes.insert(format_name, 0);
              0
            },
          };
          let segment_suffix = get_full_segment_suffix(
            field,
            &write_state.segment_suffix,
            get_suffix(format_name, suffix),
          )?;
          &mut entry
            .insert((
              format,
              FieldsGroupBuilder::new(
                suffix,
                SegmentWriteState::copy_with_suffix(write_state, segment_suffix),
              ),
            ))
            .1
        },
      };

      group_builder.add_field(field);
      field_info.put_borrowed_attribute(PER_FIELD_FORMAT_KEY, format_name);
      field_info.put_borrowed_attribute(
        PER_FIELD_SUFFIX_KEY,
        crate::core::index::index_file_names::decimal_suffix(group_builder.suffix, &mut [0; 14]),
      );
    }

    Ok(
      format_to_group_builders
        .into_values()
        .map(|(format, builder)| (format, builder.build()))
        .collect(),
    )
  }
}

impl<B> FieldsConsumer for FieldsWriter<B>
where
  B: PerFieldPostingsFormatBase,
{
  fn write<D1, D2, F, N>(
    &mut self,
    write_state: &SegmentWriteState<D1>,
    segment_info: &SegmentInfo<D2>,
    fields: &mut F,
    norms: Option<&N>,
  ) -> Result<()>
  where
    D1: Directory,
    F: Fields,
    N: NormsProducer,
  {
    let base = &self.base;
    let groups = {
      let mut indexed_field_names = fields.iterator()?;
      Self::build_fields_group_mapping(base.as_ref(), write_state, &mut indexed_field_names)
    }?;

    // Write postings.
    for (format, group) in groups {
      // Exposes only the fields from this group.
      let mut masked_fields = FilterFields::new(fields, &group.fields);
      let mut consumer = format.fields_consumer(&group.state, segment_info)?;
      let write_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        consumer.write(&group.state, segment_info, &mut masked_fields, norms)
      }));
      let close_result =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| consumer.close()));

      match close_result {
        Ok(Ok(())) => {},
        Ok(Err(error)) => {
          self.close_error = Some(IOUtils::use_or_suppress(self.close_error.take(), error));
        },
        Err(payload) => {
          return IOUtils::use_or_suppress_caught_result(write_result, Err(payload));
        },
      }

      unwrap_caught_result!(write_result)?;
    }
    Ok(())
  }

  fn merge<D1, D2, N, MS>(
    &mut self,
    write_state: &SegmentWriteState<D1>,
    segment_info: &SegmentInfo<D2>,
    merge_state: &MS,
    norms: Option<&N>,
  ) -> Result<()>
  where
    D1: Directory,
    N: NormsProducer,
    MS: MergeStateAccess,
  {
    let fields_producers = merge_state.fields_producers();
    let mut iterators = Vec::with_capacity(fields_producers.len());
    for fields_producer in fields_producers.iter().flatten() {
      iterators.push(fields_producer.iterator()?);
    }
    let mut indexed_field_names = MergedIterator::new(iterators)?;
    let base = &self.base;
    let groups =
      Self::build_fields_group_mapping(base.as_ref(), write_state, &mut indexed_field_names)?;

    // Merge postings.
    for (format, group) in groups {
      let mut consumer = format.fields_consumer(&group.state, segment_info)?;
      let merge_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let restricted = PerFieldMergeState::restrict_fields(merge_state, &group.fields)?;
        consumer.merge(&group.state, segment_info, &restricted, norms)
      }));
      let close_result =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| consumer.close()));

      match close_result {
        Ok(Ok(())) => {},
        Ok(Err(error)) => {
          self.close_error = Some(IOUtils::use_or_suppress(self.close_error.take(), error));
        },
        Err(payload) => {
          return IOUtils::use_or_suppress_caught_result(merge_result, Err(payload));
        },
      }

      unwrap_caught_result!(merge_result)?;
    }
    Ok(())
  }
}

impl<B> Closeable for FieldsWriter<B>
where
  B: PerFieldPostingsFormatBase,
{
  fn close(&mut self) -> Result<()> {
    match self.close_error.take() {
      Some(error) => Err(error),
      None => Ok(()),
    }
  }
}

pub struct FieldsReader<FP> {
  fields: Arc<[(Arc<FieldInfo>, u32)]>,
  positions_by_number: Arc<FieldPositions>,
  formats: Vec<Arc<FP>>,
  segment: Arc<str>,
}

impl<FP> FieldsReader<FP>
where
  FP: FieldsProducer,
{
  #[cfg(test)]
  pub(crate) fn map_producers<T, F>(self, mut mapper: F) -> Result<FieldsReader<T>>
  where
    T: FieldsProducer,
    F: FnMut(FP) -> T,
  {
    let mut formats = Vec::with_capacity(self.formats.len());
    for producer in self.formats {
      let producer = Arc::try_unwrap(producer)
        .map_err(|_| LuceneError::illegal_state("postings producer is still shared"))?;
      formats.push(Arc::new(mapper(producer)));
    }
    Ok(FieldsReader {
      fields: self.fields,
      positions_by_number: self.positions_by_number,
      formats,
      segment: self.segment,
    })
  }

  // The route indices are stable across merge instances.
  fn from_other(other: &Self) -> Result<Self> {
    // Build a merge reader for each format, sharing the original when it has no separate merge
    // instance.
    let mut formats = Vec::with_capacity(other.formats.len());
    for format in &other.formats {
      let values = match format.as_ref().get_merge_instance()? {
        Some(format) => Arc::new(format),
        None => Arc::clone(format),
      };
      formats.push(values);
    }

    Ok(Self {
      fields: Arc::clone(&other.fields),
      positions_by_number: Arc::clone(&other.positions_by_number),
      formats,
      segment: other.segment.clone(),
    })
  }

  fn new<PF, D1, D2>(
    read_state: &SegmentReadState<D1>,
    segment_info: &SegmentInfo<D2>,
  ) -> Result<Self>
  where
    PF: PostingsFormat<FieldsProducer<D1::IndexInput> = FP>,
    D1: Directory,
  {
    let mut fields = Vec::new();
    let mut formats = Vec::new();
    let mut format_slots: HashMap<String, u32> = HashMap::new();
    let mut last_route = None;

    let mut success = false;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
      for field_info in read_state.field_infos.iter() {
        if field_info.get_index_options() == &IndexOptions::None {
          continue;
        }
        let field_name = &field_info.name;
        let attributes = field_info.attributes();
        // Identical attribute snapshots imply the same format and suffix.
        // Reuse the previous slot without looking up either attribute.
        let slot = if let Some((last_attributes, slot)) = &last_route
          && Arc::ptr_eq(last_attributes, &attributes)
        {
          *slot
        } else {
          // A field may have metadata but no postings in this segment, in which case it has no
          // format name.
          let Some(format_name) = attributes.get(PER_FIELD_FORMAT_KEY) else {
            continue;
          };
          let suffix = attributes.get(PER_FIELD_SUFFIX_KEY).ok_or_else(|| {
            LuceneError::illegal_state(format!(
              "missing attribute: {PER_FIELD_SUFFIX_KEY} for field: {field_name}"
            ))
          })?;
          let segment_suffix = get_suffix(format_name, suffix);
          // Resolve each field to the shared reader for its format and suffix.
          let slot = match format_slots.entry(segment_suffix) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => {
              let format = PF::for_name(format_name)?;
              let state = SegmentReadState::copy_with_suffix(read_state, entry.key());
              let producer = Arc::new(format.fields_producer(&state, segment_info)?);
              // Each format is opened on behalf of at least one indexed field.
              let slot = formats.len() as u32;
              formats.push(producer);
              entry.insert(slot);
              slot
            },
          };
          last_route = Some((attributes, slot));
          slot
        };
        fields.push((Arc::clone(field_info), slot));
      }
      success = true;
      Ok(())
    }));

    if !success {
      IOUtils::close_while_handling_exception_with(formats.iter(), |format| format.close());
    }
    unwrap_caught_result!(result)?;
    fields.sort_unstable_by(|(left, _), (right, _)| left.name.cmp(&right.name));
    let positions_by_number = if let Some(max) = fields
      .iter()
      .map(|(info, _)| info.get_field_number() as usize)
      .max()
      && max < fields.len().saturating_mul(8)
    {
      let mut positions = vec![u32::MAX; max + 1];
      for (position, (info, _)) in fields.iter().enumerate() {
        positions[info.get_field_number() as usize] = position as u32;
      }
      FieldPositions::Dense(positions.into_boxed_slice())
    } else {
      let positions = fields
        .iter()
        .enumerate()
        .map(|(position, (info, _))| (info.get_field_number(), position as u32))
        .collect();
      FieldPositions::sparse(positions)
    };

    Ok(Self {
      fields: fields.into(),
      positions_by_number: Arc::new(positions_by_number),
      formats,
      segment: segment_info.name.clone(),
    })
  }
}

pub struct FieldsReaderIterator<'a, FP> {
  fields: std::slice::Iter<'a, (Arc<FieldInfo>, u32)>,
  format: std::marker::PhantomData<fn() -> FP>,
}

impl<'a, FP> IteratorExt for FieldsReaderIterator<'a, FP> {
  type Item = &'a String;

  fn next(&mut self) -> Result<Option<Self::Item>> {
    Ok(Iterator::next(&mut self.fields).map(|(info, _)| &info.name))
  }

  fn has_next(&self) -> Result<bool> {
    Ok(!self.fields.as_slice().is_empty())
  }
}

impl<FP> Display for FieldsReader<FP> {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "PerFieldPostings(segment={} formats={})",
      self.segment,
      self.formats.len()
    )
  }
}

impl<FP> Fields for FieldsReader<FP>
where
  FP: FieldsProducer,
{
  type FieldIter<'a>
    = FieldsReaderIterator<'a, FP>
  where
    Self: 'a;

  fn iterator(&self) -> Result<Self::FieldIter<'_>> {
    Ok(FieldsReaderIterator {
      fields: self.fields.iter(),
      format: std::marker::PhantomData,
    })
  }

  type Terms = FP::Terms;

  fn terms(&self, field: &str) -> Result<Option<Self::Terms>> {
    match self
      .fields
      .binary_search_by(|(info, _)| info.name.as_str().cmp(field))
    {
      Ok(index) => self.formats[self.fields[index].1 as usize].terms(field),
      Err(_) => Ok(None),
    }
  }

  fn size(&self) -> Result<i32> {
    Ok(self.fields.len() as i32)
  }
}

impl<FP> CloseableRef for FieldsReader<FP>
where
  FP: CloseableRef,
{
  fn close(&self) -> Result<()> {
    IOUtils::close_with(self.formats.iter(), |format| format.close())
  }
}

impl<FP> ResolvedTerms for FieldsReader<FP>
where
  FP: FieldsProducer + ResolvedTerms,
{
  fn terms_for_field(&self, info: &FieldInfo) -> Result<Option<Self::Terms>> {
    let number = info.get_field_number();
    let position = match &*self.positions_by_number {
      FieldPositions::Dense(positions) => positions.get(number as usize).copied(),
      FieldPositions::Sparse(positions) => positions
        .binary_search_by_key(&number, |&(number, _)| number)
        .ok()
        .map(|index| positions[index].1),
    }
    .unwrap_or(u32::MAX) as usize;
    if let Some((routed, slot)) = self.fields.get(position)
      && (std::ptr::eq(info, routed.as_ref()) || info.name == routed.name)
    {
      return self.formats[*slot as usize].as_ref().terms_for_field(info);
    }
    self.terms(&info.name)
  }
}

impl<FP> FieldsProducer for FieldsReader<FP>
where
  FP: FieldsProducer,
{
  fn check_integrity(&self) -> Result<()> {
    for format in &self.formats {
      format.check_integrity()?;
    }
    Ok(())
  }

  fn get_merge_instance(&self) -> Result<Option<Self>>
  where
    Self: Sized,
  {
    Ok(Some(Self::from_other(self)?))
  }
}

struct FilterFields<'a, F> {
  in_: &'a F,
  fields: &'a [&'a String],
}

impl<'a, F> FilterFields<'a, F> {
  fn new(in_: &'a F, fields: &'a [&'a String]) -> Self {
    Self { in_, fields }
  }
}

impl<F> Fields for FilterFields<'_, F>
where
  F: Fields,
{
  type FieldIter<'a>
    = FilterFieldsIterator<'a, &'a String>
  where
    Self: 'a;

  fn iterator(&self) -> Result<Self::FieldIter<'_>> {
    Ok(FilterFieldsIterator::new(self.fields))
  }

  type Terms = F::Terms;

  fn terms(&self, field: &str) -> Result<Option<Self::Terms>> {
    self.in_.terms(field)
  }

  fn size(&self) -> Result<i32> {
    self.in_.size()
  }
}

impl<B> PostingsFormat for PerFieldPostingsFormat<B>
where
  B: PerFieldPostingsFormatBase,
{
  fn get_name(&self) -> &str {
    PER_FIELD_NAME
  }

  type FieldsConsumer<O: IndexOutput> = FieldsWriter<B>;

  fn fields_consumer<D1, D2>(
    &self,
    _state: &SegmentWriteState<D1>,
    _segment_info: &SegmentInfo<D2>,
  ) -> Result<Self::FieldsConsumer<D1::IndexOutput>>
  where
    D1: Directory,
  {
    Ok(FieldsWriter::new(self.base.clone()))
  }

  type FieldsProducer<I: IndexInput> =
    FieldsReader<<B::Format as PostingsFormat>::FieldsProducer<I>>;

  fn fields_producer<D1, D2>(
    &self,
    state: &SegmentReadState<D1>,
    segment_info: &SegmentInfo<D2>,
  ) -> Result<Self::FieldsProducer<D1::IndexInput>>
  where
    D1: Directory,
  {
    FieldsReader::new::<B::Format, D1, D2>(state, segment_info)
  }

  fn for_name(name: &str) -> Result<Arc<Self>> {
    Err(LuceneError::illegal_argument(format!(
      "Could not load postings format named \"{name}\""
    )))
  }
}
