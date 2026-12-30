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
use crate::core::codecs::CodecUtil;
use crate::core::codecs::doc_values_enum::norms::Lucene90NormNumericDocValuesEnum;

use crate::core::codecs::indexed_disi::{create_block_slice, create_jump_table};
use crate::core::codecs::lucene90::indexed_disi::{IndexInputImpl, IndexedDISIImpl};
use crate::core::codecs::lucene90_norms_format::Lucene90NormsFormat;
use crate::core::codecs::norms_producer::NormsProducer;
use crate::core::index::doc_values::DocValues;
use crate::core::index::doc_values_iterator::DocValuesIterator;
use crate::core::index::field_info::FieldInfo;
use crate::core::index::field_infos::FieldInfos;
use crate::core::index::numeric_doc_values::{NumericDocValues, NumericDocValuesVisitor};
use crate::core::index::segment_info::SegmentInfo;
use crate::core::index::segment_read_state::SegmentReadState;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::doc_id_set_iterator::NO_MORE_DOCS;
use crate::core::store::directory::Directory;
use crate::core::store::random_access_input::RandomAccessInput;
use crate::core::store::{IndexInput, ReadAdvice};
use crate::core::util::IOUtils;
use crate::core::util::TryIntoInt;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fmt::{Display, Formatter};
use std::sync::{Arc, OnceLock};

/// Reader for [`Lucene90NormsFormat`]
pub struct Lucene90NormsProducer<I, const MERGING: bool = false>
where
  I: IndexInput,
{
  // Share per-field offsets, counts and encoding parameters across readers.
  norms: Arc<NormsEntries>,
  max_doc: i32,
  data: I,

  // Cache sparse document inputs, jump tables and value slices during merges.
  disi_inputs: Mutex<HashMap<i32, Arc<Mutex<I::IndexInput>>>>,
  #[allow(clippy::type_complexity)]
  disi_jump_tables: Mutex<HashMap<i32, Option<Arc<I::RandomAccessSlice>>>>,
  data_inputs: NormDataInputs<I::RandomAccessSlice>,
}

type NormDataInputs<R> = OnceLock<Box<[OnceLock<Arc<R>>]>>;

impl<I, const MERGING: bool> Lucene90NormsProducer<I, MERGING>
where
  I: IndexInput,
{
  pub fn new<D1, D2>(
    state: &SegmentReadState<D1>,
    data_codec: &str,
    data_extension: &str,
    meta_codec: &str,
    meta_extension: &str,
    segment_info: &SegmentInfo<D2>,
  ) -> Result<Self>
  where
    D1: Directory<IndexInput = I>,
  {
    let max_doc = segment_info.max_doc()?;
    let mut version = -1;

    // Read in the entries from the metadata file
    let mut norms = NormsEntries::default();
    let mut input = state.with_file_name(&segment_info.name, meta_extension, |name| {
      state.directory.open_checksum_input(name)
    })?;

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
      let prior_result =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
          version = CodecUtil::check_index_header(
            &mut input,
            meta_codec,
            Lucene90NormsFormat::VERSION_START,
            Lucene90NormsFormat::VERSION_CURRENT,
            segment_info.get_id(),
            &state.segment_suffix,
          )?;
          norms = Self::read_fields(&mut input, &state.field_infos)?;
          Ok(())
        }));
      let prior_result = match prior_result {
        Ok(Ok(())) => None,
        prior_result => Some(prior_result),
      };
      CodecUtil::check_footer_with_error(&mut input, prior_result)
    }));
    let close_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| input.close()));
    IOUtils::use_or_suppress_caught_result(result, close_result)?;

    // Norms have a forward-only access pattern, so pass ReadAdvice::Normal
    // to perform readahead
    let mut data = Some(
      state.with_file_name(&segment_info.name, data_extension, |name| {
        state.directory.open_input(
          name,
          &state.context.with_read_advice_self(ReadAdvice::Normal)?,
        )
      })?,
    );

    // Check header again in the data file
    let mut success = false;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<Self> {
      let data_ref = data
        .as_mut()
        .ok_or_else(|| LuceneError::illegal_state("norms data input is missing"))?;
      let version2 = CodecUtil::check_index_header(
        data_ref,
        data_codec,
        Lucene90NormsFormat::VERSION_START,
        Lucene90NormsFormat::VERSION_CURRENT,
        segment_info.get_id(),
        &state.segment_suffix,
      )?;

      if version != version2 {
        return Err(LuceneError::corrupt_index(format!(
          "Format versions mismatch: meta={version}, data={version2} (resource={data_ref})"
        )));
      }
      // On open, check the footer magic, algorithm ID and stored checksum
      // structure. This can catch truncation without reading the entire
      // data file to recompute its checksum.
      CodecUtil::retrieve_checksum(data_ref)?;

      let data = data
        .take()
        .ok_or_else(|| LuceneError::illegal_state("norms data input is missing"))?;
      success = true;
      Ok(Self {
        norms: Arc::new(norms),
        max_doc,
        data,
        disi_inputs: HashMap::new().into(),
        disi_jump_tables: HashMap::new().into(),
        data_inputs: OnceLock::new(),
      })
    }));
    if !success {
      IOUtils::close_while_handling_exception(data.as_ref());
    }
    unwrap_caught_result!(result)
  }
  fn read_fields<II>(meta: &mut II, field_infos: &Arc<FieldInfos>) -> Result<NormsEntries>
  where
    II: IndexInput,
  {
    let count = field_infos.iter().filter(|info| info.has_norms()).count();
    let mut by_field = HashMap::with_capacity(count);
    let mut values = Vec::with_capacity(count);
    loop {
      let field_number = meta.read_int()?;
      if field_number == -1 {
        break;
      }

      let Some(info) = field_infos.field_info_by_number(field_number)? else {
        return Err(LuceneError::corrupt_index(format!(
          "invalid field number: {field_number} (resource={meta})"
        )));
      };
      if !info.has_norms() {
        return Err(LuceneError::corrupt_index(format!(
          "Invalid field (no norms): {}",
          info.name
        )));
      }
      let info_number = info.number;
      let docs_with_field_offset = meta.read_long()?;
      let docs_with_field_length = meta.read_long()? as usize;
      let jump_table_entry_count = meta.read_short()?;

      let dense_rank_power = meta.read_byte()? as i8;
      let num_docs_with_field = meta.read_int()?.try_convert()? as u32;
      let bytes_per_norm = meta.read_byte()? as i8;

      match bytes_per_norm {
        0 | 1 | 2 | 4 | 8 => {},
        _ => {
          return Err(LuceneError::corrupt_index(format!(
            "Invalid bytesPerValue: {}, field: {}(resource={})",
            bytes_per_norm, info.name, meta
          )));
        },
      }

      let norms_offset = meta.read_long()?;

      let value = NormsEntry {
        dense_rank_power,
        bytes_per_norm,
        docs_with_field_offset,
        docs_with_field_length,
        jump_table_entry_count,
        num_docs_with_field,
        norms_offset,
      };
      match by_field.entry(info_number) {
        Entry::Occupied(slot) => values[*slot.get() as usize] = value,
        Entry::Vacant(slot) => {
          // There is at most one slot per field number.
          slot.insert(values.len() as u32);
          values.push(value);
        },
      }
    }
    Ok(NormsEntries {
      by_field: NormsFieldIndex::from_map(by_field),
      values,
    })
  }
  fn get_data_input(
    &self,
    field_slot: usize,
    entry: &NormsEntry,
  ) -> Result<RandomAccessSliceEnum<I::RandomAccessSlice>> {
    let cache_slot = MERGING.then(|| {
      let slots = self.data_inputs.get_or_init(|| {
        std::iter::repeat_with(OnceLock::new)
          .take(self.norms.values.len())
          .collect()
      });
      &slots[field_slot]
    });
    if let Some(existing) = cache_slot.and_then(OnceLock::get) {
      return Ok(RandomAccessSliceEnum::Shared(Arc::clone(existing)));
    }

    let length = entry.num_docs_with_field as usize * entry.bytes_per_norm as usize;
    let slice = self
      .data
      .random_access_slice(entry.norms_offset.try_convert()?, length)?;
    let input = if let Some(cache_slot) = cache_slot {
      let mut published = false;
      let slice = cache_slot.get_or_init(|| {
        published = true;
        Arc::new(slice)
      });
      let input = RandomAccessSliceEnum::Shared(Arc::clone(slice));
      if !published {
        return Ok(input);
      }
      input
    } else {
      RandomAccessSliceEnum::Owned(slice)
    };

    // Publish the merge slice before prefetching, so it remains reusable if
    // prefetching fails. Following pages are expected to get prefetched
    // through read-ahead.
    let slice = match &input {
      RandomAccessSliceEnum::Shared(slice) => slice.as_ref(),
      RandomAccessSliceEnum::Owned(slice) => slice,
    };
    if slice.length()? > 0 {
      slice.prefetch(0, 1)?;
    }
    Ok(input)
  }
  fn get_disi_jump_table(
    &self,
    field: &Arc<FieldInfo>,
    entry: &NormsEntry,
  ) -> Result<Option<RandomAccessSliceEnum<I::RandomAccessSlice>>> {
    let docs_with_field_offset = entry.docs_with_field_offset as usize;
    let docs_with_field_length = entry.docs_with_field_length;
    let jump_table_entry_count = entry.jump_table_entry_count as i32;
    if MERGING {
      if let Some(cached) = {
        let map = self.disi_jump_tables.lock();
        map.get(&field.number).cloned()
      } {
        return Ok(cached.map(RandomAccessSliceEnum::Shared));
      }

      let created = create_jump_table(
        &self.data,
        docs_with_field_offset,
        docs_with_field_length,
        jump_table_entry_count,
      )?;

      let final_value = {
        let mut map = self.disi_jump_tables.lock();
        map
          .entry(field.number)
          .or_insert_with(|| created.map(Arc::new))
          .clone()
      };

      Ok(final_value.map(RandomAccessSliceEnum::Shared))
    } else {
      let jump_table = create_jump_table(
        &self.data,
        docs_with_field_offset,
        docs_with_field_length,
        jump_table_entry_count,
      )?;
      Ok(jump_table.map(RandomAccessSliceEnum::Owned))
    }
  }
}
pub enum RandomAccessSliceEnum<R> {
  Shared(Arc<R>),
  Owned(R),
}
impl<I, const MERGING: bool> Lucene90NormsProducer<I, MERGING>
where
  I: IndexInput,
{
  fn get_disi_input(
    &self,
    field: &FieldInfo,
    entry: &NormsEntry,
  ) -> Result<SliceEnum<I::IndexInput>> {
    let docs_with_field_offset = entry.docs_with_field_offset as usize;
    let docs_with_field_length = entry.docs_with_field_length;
    let jump_table_entry_count = entry.jump_table_entry_count as i32;
    if MERGING {
      if let Some(existing) = {
        let map = self.disi_inputs.lock();
        map.get(&field.number).cloned()
      } {
        // Give each iterator its own position while sharing the underlying input during
        // interleaved merge reads.
        return Ok(SliceEnum::Shared(IndexInputImpl::new(existing)));
      }

      let new_input = Arc::new(Mutex::new(create_block_slice(
        &self.data,
        "docs",
        docs_with_field_offset,
        docs_with_field_length,
        jump_table_entry_count,
      )?));

      let input = {
        let mut map = self.disi_inputs.lock();
        match map.entry(field.number) {
          Entry::Occupied(entry) => entry.get().clone(),
          Entry::Vacant(entry) => entry.insert(new_input).clone(),
        }
      };
      Ok(SliceEnum::Shared(IndexInputImpl::new(input)))
    } else {
      let input = create_block_slice(
        &self.data,
        "docs",
        docs_with_field_offset,
        docs_with_field_length,
        jump_table_entry_count,
      )?;
      Ok(SliceEnum::Owned(input))
    }
  }
}
pub enum SliceEnum<I> {
  Shared(IndexInputImpl<I>),
  Owned(I),
}
impl<I, const MERGING: bool> Display for Lucene90NormsProducer<I, MERGING>
where
  I: IndexInput,
{
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "Lucene90NormsProducer(fields={})",
      self.norms.values.len()
    )
  }
}

impl<I, const MERGING: bool> CloseableRef for Lucene90NormsProducer<I, MERGING>
where
  I: IndexInput,
{
  fn close(&self) -> Result<()> {
    self.data.close()
  }
}

// Keep one get_norms implementation while fixing its value carrier for each mode.
macro_rules! impl_norms_producer {
  ($merging:literal, $input:ty, $slice:ty, $variant:ident) => {
    impl<I> NormsProducer for Lucene90NormsProducer<I, $merging>
    where
      I: IndexInput,
    {
      type NumericDocValues = Lucene90NormNumericDocValuesEnum<$input, $slice>;
      type MergeInstance = Lucene90NormsProducer<I, true>;

      fn get_norms(&self, field: &Arc<FieldInfo>) -> Result<Self::NumericDocValues> {
        let &slot = self.norms.by_field.get(&field.number).ok_or_else(|| {
          LuceneError::illegal_state(format!("norms entry is missing for field {}", field.name))
        })?;
        let slot = slot as usize;
        let entry = &self.norms.values[slot];
        if entry.docs_with_field_offset == -2 {
          // empty
          return Ok(Lucene90NormNumericDocValuesEnum::Empty(
            DocValues::empty_numeric(),
          ));
        }

        if entry.docs_with_field_offset == -1 {
          // dense
          if entry.bytes_per_norm == 0 {
            let sub_dense_norms = DenseNormsIteratorBaseEnum::Dense(DenseNormsIteratorBaseImpl {
              norms_offset: entry.norms_offset,
            });
            let dense_norms_iterator = DenseNormsIterator::new(self.max_doc, sub_dense_norms);
            return Ok(Lucene90NormNumericDocValuesEnum::Dense(
              dense_norms_iterator,
            ));
          }
          let slice = match self.get_data_input(slot, entry)? {
            RandomAccessSliceEnum::$variant(slice) => slice,
            _ => {
              return Err(LuceneError::illegal_state(
                "norm slice ownership does not match producer mode",
              ));
            },
          };

          return match entry.bytes_per_norm {
            1 => {
              let sub_dense_norms =
                DenseNormsIteratorBaseEnum::Dense1(DenseNormsIteratorBaseImpl1 { slice });
              let dense_norms_iterator = DenseNormsIterator::new(self.max_doc, sub_dense_norms);
              Ok(Lucene90NormNumericDocValuesEnum::Dense(
                dense_norms_iterator,
              ))
            },
            2 => {
              let sub_dense_norms =
                DenseNormsIteratorBaseEnum::Dense2(DenseNormsIteratorBaseImpl2 { slice });
              let dense_norms_iterator = DenseNormsIterator::new(self.max_doc, sub_dense_norms);
              Ok(Lucene90NormNumericDocValuesEnum::Dense(
                dense_norms_iterator,
              ))
            },
            4 => {
              let sub_dense_norms =
                DenseNormsIteratorBaseEnum::Dense3(DenseNormsIteratorBaseImpl4 { slice });
              let dense_norms_iterator = DenseNormsIterator::new(self.max_doc, sub_dense_norms);
              Ok(Lucene90NormNumericDocValuesEnum::Dense(
                dense_norms_iterator,
              ))
            },
            8 => {
              let sub_dense_norms =
                DenseNormsIteratorBaseEnum::Dense4(DenseNormsIteratorBaseImpl8 { slice });
              let dense_norms_iterator = DenseNormsIterator::new(self.max_doc, sub_dense_norms);
              Ok(Lucene90NormNumericDocValuesEnum::Dense(
                dense_norms_iterator,
              ))
            },
            // Metadata validation in read_fields already rejected unsupported norm widths.
            _ => Err(LuceneError::unreachable("invalid bytes_per_norm")),
          };
        }
        // sparse
        let (jump_table, input) = match (
          self.get_disi_jump_table(field, entry)?,
          self.get_disi_input(field, entry)?,
        ) {
          (Some(RandomAccessSliceEnum::$variant(jt)), SliceEnum::$variant(input)) => {
            (Some(jt), input)
          },
          (None, SliceEnum::$variant(input)) => (None, input),
          _ => {
            return Err(LuceneError::illegal_state(
              "should have same ownership: Shared or Owned",
            ));
          },
        };
        let disi = IndexedDISIImpl::from_components(
          input,
          jump_table,
          entry.jump_table_entry_count as i32,
          entry.dense_rank_power,
          entry.num_docs_with_field as i64,
        )?;

        if entry.bytes_per_norm == 0 {
          let sub_sparse_norms = SparseNormsIteratorBaseEnum::Sparse(SparseNormsIteratorBaseImpl {
            norms_offset: entry.norms_offset,
          });
          let sparse_norms_iterator = SparseNormsIterator::new(sub_sparse_norms, disi);
          return Ok(Lucene90NormNumericDocValuesEnum::Sparse(
            sparse_norms_iterator,
          ));
        }

        let slice = match self.get_data_input(slot, entry)? {
          RandomAccessSliceEnum::$variant(slice) => slice,
          _ => {
            return Err(LuceneError::illegal_state(
              "norm slice ownership does not match producer mode",
            ));
          },
        };

        match entry.bytes_per_norm {
          1 => {
            let sub_sparse_norms =
              SparseNormsIteratorBaseEnum::Sparse1(SparseNormsIteratorBaseImpl1 { slice });
            let sparse_norms_iterator = SparseNormsIterator::new(sub_sparse_norms, disi);
            Ok(Lucene90NormNumericDocValuesEnum::Sparse(
              sparse_norms_iterator,
            ))
          },
          2 => {
            let sub_sparse_norms =
              SparseNormsIteratorBaseEnum::Sparse2(SparseNormsIteratorBaseImpl2 { slice });
            let sparse_norms_iterator = SparseNormsIterator::new(sub_sparse_norms, disi);
            Ok(Lucene90NormNumericDocValuesEnum::Sparse(
              sparse_norms_iterator,
            ))
          },
          4 => {
            let sub_sparse_norms =
              SparseNormsIteratorBaseEnum::Sparse3(SparseNormsIteratorBaseImpl4 { slice });
            let sparse_norms_iterator = SparseNormsIterator::new(sub_sparse_norms, disi);
            Ok(Lucene90NormNumericDocValuesEnum::Sparse(
              sparse_norms_iterator,
            ))
          },
          8 => {
            let sub_sparse_norms =
              SparseNormsIteratorBaseEnum::Sparse4(SparseNormsIteratorBaseImpl8 { slice });
            let sparse_norms_iterator = SparseNormsIterator::new(sub_sparse_norms, disi);
            Ok(Lucene90NormNumericDocValuesEnum::Sparse(
              sparse_norms_iterator,
            ))
          },
          // Sparse values use the same widths validated by read_fields.
          _ => Err(LuceneError::unreachable("invalid bytes_per_norm")),
        }
      }

      fn check_integrity(&self) -> Result<()> {
        CodecUtil::checksum_entire_file(&self.data)?;
        Ok(())
      }

      fn get_merge_instance(&self) -> Result<Option<Self::MergeInstance>>
      where
        Self: Sized,
      {
        Ok(Some(Lucene90NormsProducer {
          max_doc: self.max_doc,
          data: self.data.try_clone()?,
          norms: self.norms.clone(),
          disi_inputs: HashMap::new().into(),
          disi_jump_tables: HashMap::new().into(),
          data_inputs: OnceLock::new(),
        }))
      }
    }
  };
}
impl_norms_producer!(false, I::IndexInput, I::RandomAccessSlice, Owned);
impl_norms_producer!(
  true,
  IndexInputImpl<I::IndexInput>,
  Arc<I::RandomAccessSlice>,
  Shared
);

#[derive(Default)]
struct NormsEntries {
  by_field: NormsFieldIndex,
  values: Vec<NormsEntry>,
}

#[derive(Default)]
enum NormsFieldIndex {
  #[default]
  Empty,
  Dense(Box<[u32]>),
  Sparse(HashMap<i32, u32>),
}

impl NormsFieldIndex {
  fn from_map(fields: HashMap<i32, u32>) -> Self {
    let max_field = fields.keys().copied().max().unwrap_or(-1);
    if fields.len() >= 64 && max_field >= 0 && (max_field as usize) < fields.len().saturating_mul(2)
    {
      let mut slots = vec![u32::MAX; max_field as usize + 1];
      for (field, slot) in fields {
        slots[field as usize] = slot;
      }
      Self::Dense(slots.into_boxed_slice())
    } else {
      Self::Sparse(fields)
    }
  }

  fn get(&self, field: &i32) -> Option<&u32> {
    match self {
      Self::Empty => None,
      Self::Dense(slots) => slots
        .get(usize::try_from(*field).ok()?)
        .filter(|&&slot| slot != u32::MAX),
      Self::Sparse(fields) => fields.get(field),
    }
  }
}

#[derive(Clone)]
struct NormsEntry {
  pub dense_rank_power: i8,
  pub bytes_per_norm: i8,
  pub docs_with_field_offset: i64,
  pub docs_with_field_length: usize,
  pub jump_table_entry_count: i16,
  pub num_docs_with_field: u32,
  pub norms_offset: i64,
}
pub struct DenseNormsIterator<R> {
  max_doc: i32,
  doc: i32,
  sub_dense_norms: DenseNormsIteratorBaseEnum<R>,
}
impl<R> DenseNormsIterator<R> {
  fn new(max_doc: i32, sub_dense_norms: DenseNormsIteratorBaseEnum<R>) -> Self {
    Self {
      max_doc,
      doc: -1,
      sub_dense_norms,
    }
  }
}

impl<R> DocValuesIterator for DenseNormsIterator<R>
where
  R: RandomAccessInput,
{
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    self.doc = target;
    Ok(true)
  }
}

impl<R> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for DenseNormsIterator<R>
where
  R: RandomAccessInput,
{
}
impl<R> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess for DenseNormsIterator<R> where
  R: RandomAccessInput
{
}

impl<R> DocIdSetIterator for DenseNormsIterator<R>
where
  R: RandomAccessInput,
{
  fn doc_id(&self) -> i32 {
    self.doc
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.advance(self.doc + 1)
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    if target >= self.max_doc {
      self.doc = NO_MORE_DOCS;
      return Ok(self.doc);
    }
    self.doc = target;
    Ok(self.doc)
  }

  fn cost(&self) -> Result<i64> {
    Ok(self.max_doc as i64)
  }
}

impl<R> NumericDocValues for DenseNormsIterator<R>
where
  R: RandomAccessInput,
{
  #[inline(always)]
  fn long_value(&mut self) -> Result<i64> {
    if let DenseNormsIteratorBaseEnum::Dense1(inner) = &self.sub_dense_norms {
      let slice = &inner.slice;
      return Ok((slice.read_byte(self.doc.try_convert()?)? as i8) as i64);
    }
    self.sub_dense_norms.long_value(self.doc)
  }

  fn visit<V: NumericDocValuesVisitor>(&mut self, visitor: V) -> V::Output {
    macro_rules! visit_dense {
      ($values:expr) => {
        visitor.visit(Some(&mut DenseNormsIteratorView {
          max_doc: self.max_doc,
          doc: &mut self.doc,
          values: $values,
        }))
      };
    }
    match &self.sub_dense_norms {
      DenseNormsIteratorBaseEnum::Dense(values) => visit_dense!(values),
      DenseNormsIteratorBaseEnum::Dense1(values) => visit_dense!(values),
      DenseNormsIteratorBaseEnum::Dense2(values) => visit_dense!(values),
      DenseNormsIteratorBaseEnum::Dense3(values) => visit_dense!(values),
      DenseNormsIteratorBaseEnum::Dense4(values) => visit_dense!(values),
    }
  }
}

/// Borrows the original cursor state and one fixed-width value reader.
struct DenseNormsIteratorView<'a, V> {
  max_doc: i32,
  doc: &'a mut i32,
  values: &'a V,
}

impl<V: DenseNormsIteratorBase> DocValuesIterator for DenseNormsIteratorView<'_, V> {
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    *self.doc = target;
    Ok(true)
  }
}

impl<V> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for DenseNormsIteratorView<'_, V>
{
}
impl<V> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for DenseNormsIteratorView<'_, V>
{
}

impl<V: DenseNormsIteratorBase> DocIdSetIterator for DenseNormsIteratorView<'_, V> {
  fn doc_id(&self) -> i32 {
    *self.doc
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.advance(*self.doc + 1)
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    *self.doc = if target >= self.max_doc {
      NO_MORE_DOCS
    } else {
      target
    };
    Ok(*self.doc)
  }

  fn cost(&self) -> Result<i64> {
    Ok(self.max_doc as i64)
  }
}

impl<V: DenseNormsIteratorBase> NumericDocValues for DenseNormsIteratorView<'_, V> {
  #[inline(always)]
  fn long_value(&mut self) -> Result<i64> {
    self.values.long_value(*self.doc)
  }
}

trait DenseNormsIteratorBase {
  fn long_value(&self, doc: i32) -> Result<i64>;
}
struct DenseNormsIteratorBaseImpl {
  norms_offset: i64,
}
impl DenseNormsIteratorBase for DenseNormsIteratorBaseImpl {
  fn long_value(&self, _doc: i32) -> Result<i64> {
    Ok(self.norms_offset)
  }
}
// Read a signed 8-bit norm by document ID.
struct DenseNormsIteratorBaseImpl1<R> {
  slice: R,
}
impl<R> DenseNormsIteratorBase for DenseNormsIteratorBaseImpl1<R>
where
  R: RandomAccessInput,
{
  #[inline(always)]
  fn long_value(&self, doc: i32) -> Result<i64> {
    Ok((self.slice.read_byte(doc.try_convert()?)? as i8) as i64)
  }
}
// Read a signed 16-bit norm by document ID.
struct DenseNormsIteratorBaseImpl2<R> {
  slice: R,
}
impl<R> DenseNormsIteratorBase for DenseNormsIteratorBaseImpl2<R>
where
  R: RandomAccessInput,
{
  fn long_value(&self, doc: i32) -> Result<i64> {
    Ok(self.slice.read_short((doc.try_convert()?) << 1)? as i64)
  }
}
// Read a signed 32-bit norm by document ID.
struct DenseNormsIteratorBaseImpl4<R> {
  slice: R,
}
impl<R> DenseNormsIteratorBase for DenseNormsIteratorBaseImpl4<R>
where
  R: RandomAccessInput,
{
  fn long_value(&self, doc: i32) -> Result<i64> {
    Ok(self.slice.read_int((doc.try_convert()?) << 2)? as i64)
  }
}
// Read a signed 64-bit norm by document ID.
struct DenseNormsIteratorBaseImpl8<R> {
  slice: R,
}
impl<R> DenseNormsIteratorBase for DenseNormsIteratorBaseImpl8<R>
where
  R: RandomAccessInput,
{
  fn long_value(&self, doc: i32) -> Result<i64> {
    self.slice.read_long((doc.try_convert()?) << 3)
  }
}
enum DenseNormsIteratorBaseEnum<R> {
  Dense(DenseNormsIteratorBaseImpl),
  Dense1(DenseNormsIteratorBaseImpl1<R>),
  Dense2(DenseNormsIteratorBaseImpl2<R>),
  Dense3(DenseNormsIteratorBaseImpl4<R>),
  Dense4(DenseNormsIteratorBaseImpl8<R>),
}
impl<R> DenseNormsIteratorBase for DenseNormsIteratorBaseEnum<R>
where
  R: RandomAccessInput,
{
  fn long_value(&self, doc: i32) -> Result<i64> {
    match self {
      DenseNormsIteratorBaseEnum::Dense(inner) => inner.long_value(doc),
      DenseNormsIteratorBaseEnum::Dense1(inner) => inner.long_value(doc),
      DenseNormsIteratorBaseEnum::Dense2(inner) => inner.long_value(doc),
      DenseNormsIteratorBaseEnum::Dense3(inner) => inner.long_value(doc),
      DenseNormsIteratorBaseEnum::Dense4(inner) => inner.long_value(doc),
    }
  }
}

pub struct SparseNormsIterator<I, R = <I as IndexInput>::RandomAccessSlice>
where
  I: IndexInput,
  R: RandomAccessInput,
{
  sub_sparse_norms: SparseNormsIteratorBaseEnum<R>,
  disi: IndexedDISIImpl<I, R>,
}

impl<I, R> SparseNormsIterator<I, R>
where
  I: IndexInput,
  R: RandomAccessInput,
{
  fn new(sub_sparse_norms: SparseNormsIteratorBaseEnum<R>, disi: IndexedDISIImpl<I, R>) -> Self {
    Self {
      sub_sparse_norms,
      disi,
    }
  }
}

impl<I, R: RandomAccessInput> DocValuesIterator for SparseNormsIterator<I, R>
where
  I: IndexInput,
{
  #[inline(never)]
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    self.disi.advance_exact(target)
  }
}

impl<I, R: RandomAccessInput> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for SparseNormsIterator<I, R>
where
  I: IndexInput,
{
}
impl<I, R: RandomAccessInput> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for SparseNormsIterator<I, R>
where
  I: IndexInput,
{
}

impl<I, R: RandomAccessInput> DocIdSetIterator for SparseNormsIterator<I, R>
where
  I: IndexInput,
{
  fn doc_id(&self) -> i32 {
    self.disi.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.disi.next_doc()
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.disi.advance(target)
  }

  fn cost(&self) -> Result<i64> {
    self.disi.cost()
  }
}

impl<I, R: RandomAccessInput> NumericDocValues for SparseNormsIterator<I, R>
where
  I: IndexInput,
{
  #[inline]
  fn long_value(&mut self) -> Result<i64> {
    self
      .sub_sparse_norms
      .long_value(self.disi.index().try_convert()?)
  }

  fn visit<V: NumericDocValuesVisitor>(&mut self, visitor: V) -> V::Output {
    macro_rules! visit_sparse {
      ($values:expr) => {
        visitor.visit(Some(&mut SparseNormsIteratorView {
          disi: &mut self.disi,
          values: $values,
        }))
      };
    }
    match &self.sub_sparse_norms {
      SparseNormsIteratorBaseEnum::Sparse(values) => visit_sparse!(values),
      SparseNormsIteratorBaseEnum::Sparse1(values) => visit_sparse!(values),
      SparseNormsIteratorBaseEnum::Sparse2(values) => visit_sparse!(values),
      SparseNormsIteratorBaseEnum::Sparse3(values) => visit_sparse!(values),
      SparseNormsIteratorBaseEnum::Sparse4(values) => visit_sparse!(values),
    }
  }
}

/// Borrows the existing sparse iterator and one fixed-width value reader.
struct SparseNormsIteratorView<'a, I: IndexInput, R: RandomAccessInput, V> {
  disi: &'a mut IndexedDISIImpl<I, R>,
  values: &'a V,
}

impl<I: IndexInput, R: RandomAccessInput, V> DocValuesIterator
  for SparseNormsIteratorView<'_, I, R, V>
where
  V: SparseNormsIteratorBase,
{
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    self.disi.advance_exact(target)
  }
}

impl<I: IndexInput, R: RandomAccessInput, V>
  crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for SparseNormsIteratorView<'_, I, R, V>
{
}
impl<I: IndexInput, R: RandomAccessInput, V>
  crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for SparseNormsIteratorView<'_, I, R, V>
{
}

impl<I: IndexInput, R: RandomAccessInput, V> DocIdSetIterator
  for SparseNormsIteratorView<'_, I, R, V>
where
  V: SparseNormsIteratorBase,
{
  fn doc_id(&self) -> i32 {
    self.disi.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.disi.next_doc()
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.disi.advance(target)
  }

  fn cost(&self) -> Result<i64> {
    self.disi.cost()
  }
}

impl<I: IndexInput, R: RandomAccessInput, V> NumericDocValues
  for SparseNormsIteratorView<'_, I, R, V>
where
  V: SparseNormsIteratorBase,
{
  fn long_value(&mut self) -> Result<i64> {
    self.values.long_value(self.disi.index().try_convert()?)
  }
}

trait SparseNormsIteratorBase {
  fn long_value(&self, index: usize) -> Result<i64>;
}
struct SparseNormsIteratorBaseImpl {
  norms_offset: i64,
}
impl SparseNormsIteratorBase for SparseNormsIteratorBaseImpl {
  fn long_value(&self, _index: usize) -> Result<i64> {
    Ok(self.norms_offset)
  }
}
// Read a signed 8-bit norm by ordinal among documents with norms.
struct SparseNormsIteratorBaseImpl1<R> {
  slice: R,
}
impl<R> SparseNormsIteratorBase for SparseNormsIteratorBaseImpl1<R>
where
  R: RandomAccessInput,
{
  fn long_value(&self, index: usize) -> Result<i64> {
    Ok((self.slice.read_byte(index)? as i8) as i64)
  }
}
// Read a signed 16-bit norm by ordinal among documents with norms.
struct SparseNormsIteratorBaseImpl2<R> {
  slice: R,
}
impl<R> SparseNormsIteratorBase for SparseNormsIteratorBaseImpl2<R>
where
  R: RandomAccessInput,
{
  fn long_value(&self, index: usize) -> Result<i64> {
    Ok(self.slice.read_short(index << 1)? as i64)
  }
}
// Read a signed 32-bit norm by ordinal among documents with norms.
struct SparseNormsIteratorBaseImpl4<R> {
  slice: R,
}
impl<R> SparseNormsIteratorBase for SparseNormsIteratorBaseImpl4<R>
where
  R: RandomAccessInput,
{
  fn long_value(&self, index: usize) -> Result<i64> {
    Ok(self.slice.read_int(index << 2)? as i64)
  }
}
// Read a signed 64-bit norm by ordinal among documents with norms.
struct SparseNormsIteratorBaseImpl8<R> {
  slice: R,
}
impl<R> SparseNormsIteratorBase for SparseNormsIteratorBaseImpl8<R>
where
  R: RandomAccessInput,
{
  fn long_value(&self, index: usize) -> Result<i64> {
    self.slice.read_long(index << 3)
  }
}
enum SparseNormsIteratorBaseEnum<R> {
  Sparse(SparseNormsIteratorBaseImpl),
  Sparse1(SparseNormsIteratorBaseImpl1<R>),
  Sparse2(SparseNormsIteratorBaseImpl2<R>),
  Sparse3(SparseNormsIteratorBaseImpl4<R>),
  Sparse4(SparseNormsIteratorBaseImpl8<R>),
}
impl<R> SparseNormsIteratorBase for SparseNormsIteratorBaseEnum<R>
where
  R: RandomAccessInput,
{
  fn long_value(&self, index: usize) -> Result<i64> {
    match self {
      SparseNormsIteratorBaseEnum::Sparse(inner) => inner.long_value(index),
      SparseNormsIteratorBaseEnum::Sparse1(inner) => inner.long_value(index),
      SparseNormsIteratorBaseEnum::Sparse2(inner) => inner.long_value(index),
      SparseNormsIteratorBaseEnum::Sparse3(inner) => inner.long_value(index),
      SparseNormsIteratorBaseEnum::Sparse4(inner) => inner.long_value(index),
    }
  }
}
