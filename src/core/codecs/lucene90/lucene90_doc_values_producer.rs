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
use crate::core::codecs::block_term_state::TermStateEnum;
use crate::core::codecs::doc_values_producer::DocValuesProducer;
use crate::core::codecs::doc_values_producer::{EncodedNumericField, EncodedNumericGroup};
use crate::core::codecs::dummy::dummy_numeric_doc_values::DummyNumericDocValues;
use crate::core::codecs::dummy::dummy_sorted_doc_values::DummySortedDocValues;
use crate::core::codecs::indexed_disi::IndexedDISIImpl;
use crate::core::codecs::lucene90::dov_values_inner_enum::{
  BaseSortedDocValuesEnum, BaseSortedSetDocValuesEnum, DenseBinaryDocValuesBaseEnum,
  DenseNumericDocValuesSubEnum, LongValuesEnums, SparseBinaryDocValuesBaseEnum,
  SparseNumericDocValuesSubEnum,
};
use crate::core::codecs::lucene90_doc_values_format::{
  Lucene90DocValuesFormat, SKIP_INDEX_JUMP_LENGTH_PER_LEVEL,
};
use crate::core::index::base_terms_enum::BaseTermsEnumTermStateImpl;
use crate::core::index::binary_doc_values::BinaryDocValues;
use crate::core::index::doc_values::{DocValues, EmptyBinary, EmptyNumeric};
use crate::core::index::doc_values_iterator::DocValuesIterator;
use crate::core::index::doc_values_skip_index_type::DocValuesSkipIndexType;
use crate::core::index::doc_values_skipper::DocValuesSkipper;
use crate::core::index::doc_values_type::DocValuesType;
use crate::core::index::dummy::dummy_impacts_enum::DummyImpactsEnum;
use crate::core::index::dummy::dummy_postings_enum::DummyPostingsEnum;
use crate::core::index::dummy::dummy_terms_enum::DummyTermsEnum;
use crate::core::index::field_info::FieldInfo;
use crate::core::index::field_infos::FieldInfos;
use crate::core::index::numeric_doc_values::{NumericDocValues, NumericDocValuesVisitor};
use crate::core::index::segment_info::SegmentInfo;
use crate::core::index::segment_read_state::SegmentReadState;
use crate::core::index::singleton_sorted_numeric_doc_values::SingletonSortedNumericDocValues;
use crate::core::index::singleton_sorted_set_doc_values::SingletonSortedSetDocValues;
use crate::core::index::sorted_doc_values::SortedDocValues;
use crate::core::index::sorted_numeric_doc_values::SortedNumericDocValues;
use crate::core::index::sorted_set_doc_values::SortedSetDocValues;
use crate::core::index::terms_enum::{SeekStatus, TermsEnum};
use crate::core::index::{BytesRef, BytesRefCow, BytesRefValue, BytesRefValueEnum};
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::doc_id_set_iterator::NO_MORE_DOCS;
use crate::core::store::directory::Directory;
use crate::core::store::random_access_input::RandomAccessInput;
use crate::core::store::{ByteArrayDataInput, DataInput, IndexInput, ReadAdvice};
use crate::core::util::IOUtils;
use crate::core::util::access::ByteSource;
use crate::core::util::access::{SharedAccessVec, WritableVec};
use crate::core::util::bit_util::BitUtil;
use crate::core::util::bytes_ref_iterator::BytesRefIterator;
use crate::core::util::close::CloseableRef;
use crate::core::util::compress::lz4::LZ4;
use crate::core::util::dummy::dummy_attribute_source::DummyAttributeSource;
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::long_values::{LongValues, Zeroes};
use crate::core::util::packed::direct_monotonic_reader::Meta;
use crate::core::util::packed::direct_monotonic_reader::{DirectMonotonicReader, load_meta};
use crate::core::util::packed::direct_reader::{
  DirectPackedEnum, DirectPackedReader4, DirectPackedReader12, DirectReader, FromSlice,
};
use crate::core::util::{ToInt, TryIntoInt};
use std::borrow::{BorrowMut, Cow};
use std::collections::{HashMap, HashSet, hash_map::Entry};
use std::marker::PhantomData;
use std::sync::Arc;

/// Reads per-document values encoded by the Lucene 9.0 doc values format.
pub struct Lucene90DocValuesProducer<I> {
  entries: Arc<DocValuesEntries>,
  data: Arc<I>,
  max_doc: i32,
  version: i32,
  merging: bool,
}

struct DocValuesEntries {
  numerics: NumericFieldIndex,
  numeric_entries: Box<[NumericEntry]>,
  binaries: HashMap<i32, BinaryEntry>,
  sorted: HashMap<i32, SortedEntry>,
  sorted_sets: HashMap<i32, SortedSetEntry>,
  sorted_numerics: HashMap<i32, SortedNumericEntry>,
  skippers: HashMap<i32, DocValuesSkipperEntry>,
}

enum NumericFieldIndex {
  Dense(Box<[u32]>),
  Sparse(HashMap<i32, u32>),
}

impl NumericFieldIndex {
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
      Self::Dense(slots) => slots
        .get(usize::try_from(*field).ok()?)
        .filter(|&&slot| slot != u32::MAX),
      Self::Sparse(fields) => fields.get(field),
    }
  }
}

impl<I> Lucene90DocValuesProducer<I>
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

    let mut binary_count = 0;
    let mut sorted_count = 0;
    let mut sorted_set_count = 0;
    let mut sorted_numeric_count = 0;
    let mut skipper_count = 0;
    for info in state.field_infos.iter() {
      match info.get_doc_values_type() {
        DocValuesType::Binary => binary_count += 1,
        DocValuesType::Sorted => sorted_count += 1,
        DocValuesType::SortedSet => sorted_set_count += 1,
        DocValuesType::SortedNumeric => sorted_numeric_count += 1,
        _ => {},
      }
      skipper_count +=
        usize::from(info.doc_values_skip_index_type() != &DocValuesSkipIndexType::None);
    }
    let mut numerics = HashMap::new();
    let mut numeric_entries = Vec::new();
    let mut binaries = HashMap::with_capacity(binary_count);
    let mut sorted = HashMap::with_capacity(sorted_count);
    let mut sorted_sets = HashMap::with_capacity(sorted_set_count);
    let mut sorted_numerics = HashMap::with_capacity(sorted_numeric_count);
    let mut skippers = HashMap::with_capacity(skipper_count);

    {
      let mut input = state.with_file_name(&segment_info.name, meta_extension, |name| {
        state.directory.open_checksum_input(name)
      })?;
      let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
        let prior_result =
          std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
            version = CodecUtil::check_index_header(
              &mut input,
              meta_codec,
              Lucene90DocValuesFormat::VERSION_START,
              Lucene90DocValuesFormat::VERSION_CURRENT,
              segment_info.get_id(),
              &state.segment_suffix,
            )?;
            // Read the per-field entries from the metadata input.
            Self::read_fields(
              &mut input,
              &state.field_infos,
              &mut numerics,
              &mut numeric_entries,
              &mut binaries,
              &mut sorted,
              &mut sorted_sets,
              &mut sorted_numerics,
              &mut skippers,
            )
          }));
        let prior_result = match prior_result {
          Ok(Ok(())) => None,
          prior_result => Some(prior_result),
        };
        CodecUtil::check_footer_with_error(&mut input, prior_result)
      }));
      let close_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| input.close()));
      IOUtils::use_or_suppress_caught_result(result, close_result)?;
    }

    // Use ReadAdvice::Normal to allow read-ahead during forward DocValues iteration.
    let mut data = Some(
      state.with_file_name(&segment_info.name, data_extension, |name| {
        state.directory.open_input(
          name,
          &state.context.with_read_advice_self(ReadAdvice::Normal)?,
        )
      })?,
    );
    let mut success = false;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<Self> {
      let data_ref = data
        .as_mut()
        .ok_or_else(|| LuceneError::illegal_state("doc values data input is missing"))?;
      let version2 = CodecUtil::check_index_header(
        data_ref,
        data_codec,
        Lucene90DocValuesFormat::VERSION_START,
        Lucene90DocValuesFormat::VERSION_CURRENT,
        segment_info.get_id(),
        &state.segment_suffix,
      )?;

      if version != version2 {
        return Err(LuceneError::corrupt_index(format!(
          "Format versions mismatch: meta={version}, data={version2} (resource={data_ref})"
        )));
      }
      // Validate the footer and retrieve the stored checksum on open.
      // Reading every byte of .dvd is deferred to check_integrity.
      CodecUtil::retrieve_checksum(data_ref)?;

      let data = Arc::new(
        data
          .take()
          .ok_or_else(|| LuceneError::illegal_state("doc values data input is missing"))?,
      );
      success = true;
      Ok(Self {
        entries: Arc::new(DocValuesEntries {
          numerics: NumericFieldIndex::from_map(numerics),
          numeric_entries: numeric_entries.into_boxed_slice(),
          binaries,
          sorted,
          sorted_sets,
          sorted_numerics,
          skippers,
        }),
        data,
        max_doc,
        version,
        merging: false,
      })
    }));
    if !success {
      IOUtils::close_while_handling_exception(data.as_ref());
    }
    unwrap_caught_result!(result)
  }
  fn with_merging(
    entries: Arc<DocValuesEntries>,
    data: &I,
    max_doc: i32,
    version: i32,
  ) -> Result<Self> {
    Ok(Self {
      entries,
      data: Arc::new(data.try_clone()?),
      max_doc,
      version,
      merging: true,
    })
  }

  #[allow(clippy::too_many_arguments)]
  fn read_fields<II>(
    meta: &mut II,
    infos: &Arc<FieldInfos>,
    numerics: &mut HashMap<i32, u32>,
    numeric_entries: &mut Vec<NumericEntry>,
    binaries: &mut HashMap<i32, BinaryEntry>,
    sorted: &mut HashMap<i32, SortedEntry>,
    sorted_sets: &mut HashMap<i32, SortedSetEntry>,
    sorted_numerics: &mut HashMap<i32, SortedNumericEntry>,
    skippers: &mut HashMap<i32, DocValuesSkipperEntry>,
  ) -> Result<()>
  where
    II: IndexInput,
  {
    let mut tables = (infos.size() >= 64).then(HashSet::new);
    loop {
      let field_number = meta.read_int()?;
      if field_number == -1 {
        break;
      }
      let info = infos.field_info_by_number(field_number)?;
      let Some(info) = info else {
        return Err(LuceneError::corrupt_index(format!(
          "Field number {field_number} not found in field infos, resource {meta}"
        )));
      };
      let type_byte = meta.read_byte()?;

      if info.doc_values_skip_index_type() != &DocValuesSkipIndexType::None {
        let skipper = Self::read_doc_value_skipper_meta(meta)?;
        skippers.insert(info.number, skipper);
      }

      match type_byte {
        t if t == Lucene90DocValuesFormat::NUMERIC => {
          let mut entry = Self::read_numeric(meta)?;
          share_numeric_table(&mut entry, tables.as_mut());
          match numerics.entry(info.number) {
            Entry::Occupied(slot) => numeric_entries[*slot.get() as usize] = entry,
            Entry::Vacant(slot) => {
              let index = numeric_entries.len();
              if index == numeric_entries.capacity() {
                numeric_entries.reserve_exact((index / 2).max(4));
              }
              // There is at most one slot per field number.
              slot.insert(index as u32);
              numeric_entries.push(entry);
            },
          }
        },
        t if t == Lucene90DocValuesFormat::BINARY => {
          let entry = Self::read_binary(meta)?;
          binaries.insert(info.number, entry);
        },
        t if t == Lucene90DocValuesFormat::SORTED => {
          let mut entry = Self::read_sorted(meta)?;
          share_numeric_table(&mut entry.ords_entry, tables.as_mut());
          sorted.insert(info.number, entry);
        },
        t if t == Lucene90DocValuesFormat::SORTED_SET => {
          let mut entry = Self::read_sorted_set(meta)?;
          if let Some(single) = &mut entry.single_value_entry {
            share_numeric_table(&mut single.ords_entry, tables.as_mut());
          }
          if let Some(ords) = &mut entry.ords_entry {
            share_numeric_table(&mut ords.base, tables.as_mut());
          }
          sorted_sets.insert(info.number, entry);
        },
        t if t == Lucene90DocValuesFormat::SORTED_NUMERIC => {
          let mut entry = Self::read_sorted_numeric(meta)?;
          share_numeric_table(&mut entry.base, tables.as_mut());
          sorted_numerics.insert(info.number, entry);
        },
        _ => {
          return Err(LuceneError::corrupt_index(format!(
            "Invalid doc values type: {type_byte}"
          )));
        },
      }
    }
    Ok(())
  }
  fn read_numeric<II>(meta: &mut II) -> Result<NumericEntry>
  where
    II: IndexInput,
  {
    let mut entry = NumericEntry::default();
    Self::read_numeric_with_entry(meta, &mut entry)?;
    Ok(entry)
  }
  fn read_doc_value_skipper_meta<II>(meta: &mut II) -> Result<DocValuesSkipperEntry>
  where
    II: IndexInput,
  {
    let offset = meta.read_long()?;
    let length = meta.read_long()?;
    let max_value = meta.read_long()?;
    let min_value = meta.read_long()?;
    let doc_count = meta.read_int()?;
    let max_doc_id = meta.read_int()?;

    Ok(DocValuesSkipperEntry {
      offset,
      length,
      min_value,
      max_value,
      doc_count,
      max_doc_id,
    })
  }
  fn read_numeric_with_entry<II>(meta: &mut II, entry: &mut NumericEntry) -> Result<()>
  where
    II: IndexInput,
  {
    entry.docs_with_field_offset = meta.read_long()?;
    entry.docs_with_field_length = meta.read_long()? as usize;
    entry.jump_table_entry_count = meta.read_short()?;
    entry.dense_rank_power = meta.read_byte()? as i8;
    entry.num_values = meta.read_long()? as usize;

    let table_size = meta.read_int()?;
    if table_size > 256 {
      return Err(LuceneError::corrupt_index(format!(
        "invalid table size: {table_size} resource {meta}"
      )));
    }

    entry.table = if table_size >= 0 {
      let mut table = Vec::with_capacity(table_size as usize);
      for _ in 0..table_size {
        table.push(meta.read_long()?);
      }
      Option::from(Arc::new(table))
    } else {
      None
    };

    entry.block_shift = if table_size < -1 { -2 - table_size } else { -1 };

    entry.bits_per_value = meta.read_byte()? as i8;
    entry.min_value = meta.read_long()?;
    entry.gcd = meta.read_long()?;
    entry.values_offset = meta.read_long()? as usize;
    entry.values_length = meta.read_long()? as usize;
    entry.value_jump_table_offset = meta.read_long()?;
    Ok(())
  }
  fn read_binary<II>(meta: &mut II) -> Result<BinaryEntry>
  where
    II: IndexInput,
  {
    let data_offset = meta.read_long()? as usize;
    let data_length = meta.read_long()? as usize;
    let docs_with_field_offset = meta.read_long()?;
    let docs_with_field_length = meta.read_long()? as usize;
    let jump_table_entry_count = meta.read_short()?;

    let dense_rank_power = meta.read_byte()?;
    let num_docs_with_field = meta.read_int()?;
    let min_length = meta.read_int()?;
    let max_length = meta.read_int()?;

    let mut addresses_offset = 0;
    let mut addresses_meta = None;
    let mut addresses_length = 0;

    if min_length < max_length {
      addresses_offset = meta.read_long()? as usize;
      // One initial zero plus an end address for each document with a value.
      let num_addresses = num_docs_with_field as i64 + 1;
      let block_shift = meta.read_vint()?;
      addresses_meta = Some(Box::new(load_meta(meta, num_addresses, block_shift)?));
      addresses_length = meta.read_long()? as usize;
    }

    Ok(BinaryEntry {
      data_offset,
      data_length,
      docs_with_field_offset,
      docs_with_field_length,
      jump_table_entry_count,
      dense_rank_power,
      num_docs_with_field,
      min_length,
      max_length,
      addresses_offset,
      addresses_length,
      addresses_meta,
    })
  }
  fn read_sorted<II>(meta: &mut II) -> Result<SortedEntry>
  where
    II: IndexInput,
  {
    let mut ords_entry = NumericEntry::default();
    Self::read_numeric_with_entry(meta, &mut ords_entry)?;
    let mut terms_dict_entry = TermsDictEntry::default();
    Self::read_term_dict_with_entry(meta, &mut terms_dict_entry)?;
    Ok(SortedEntry {
      ords_entry,
      terms_dict_entry: Arc::new(terms_dict_entry),
    })
  }
  fn read_sorted_set<II>(meta: &mut II) -> Result<SortedSetEntry>
  where
    II: IndexInput,
  {
    let multi_valued = meta.read_byte()?;
    let mut entry = SortedSetEntry::default();
    match multi_valued {
      0 => {
        // A single-valued sorted set uses the ordinary sorted format.
        entry.single_value_entry = Some(Box::new(Self::read_sorted(meta)?));
        return Ok(entry);
      },
      1 => {},
      _ => {
        return Err(LuceneError::corrupt_index(format!(
          "Invalid multiValued flag: {multi_valued} resource {meta}"
        )));
      },
    };
    // Multiple values per document require ordinal lists and their addresses.
    let mut ords_entry = SortedNumericEntry::default();
    Self::read_sorted_numeric_with_entry(meta, &mut ords_entry)?;
    let mut terms_dict_entry = TermsDictEntry::default();
    Self::read_term_dict_with_entry(meta, &mut terms_dict_entry)?;

    entry.ords_entry = Some(Box::new(ords_entry));
    entry.terms_dict_entry = Some(Arc::new(terms_dict_entry));
    Ok(entry)
  }
  fn read_term_dict_with_entry<II>(meta: &mut II, entry: &mut TermsDictEntry) -> Result<()>
  where
    II: IndexInput,
  {
    entry.terms_dict_size = meta.read_vlong()?;
    let block_shift = meta.read_int()?;

    let addresses_size =
      (entry.terms_dict_size + (1 << Lucene90DocValuesFormat::TERMS_DICT_BLOCK_LZ4_SHIFT) - 1)
        >> Lucene90DocValuesFormat::TERMS_DICT_BLOCK_LZ4_SHIFT;

    entry.terms_addresses_meta = Some(load_meta(meta, addresses_size, block_shift)?);

    entry.max_term_length = meta.read_int()?;
    entry.max_block_length = meta.read_int()?;
    entry.terms_data_offset = meta.read_long()? as usize;
    entry.terms_data_length = meta.read_long()? as usize;
    entry.terms_addresses_offset = meta.read_long()? as usize;
    entry.terms_addresses_length = meta.read_long()? as usize;
    entry.terms_dict_index_shift = meta.read_int()?;

    let index_size = (entry.terms_dict_size + (1 << entry.terms_dict_index_shift) - 1)
      >> entry.terms_dict_index_shift;

    entry.terms_index_addresses_meta = Some(load_meta(meta, 1 + index_size, block_shift)?);
    entry.terms_index_offset = meta.read_long()? as usize;
    entry.terms_index_length = meta.read_long()? as usize;
    entry.terms_index_addresses_offset = meta.read_long()? as usize;
    entry.terms_index_addresses_length = meta.read_long()? as usize;

    Ok(())
  }
  fn read_sorted_numeric<II>(meta: &mut II) -> Result<SortedNumericEntry>
  where
    II: IndexInput,
  {
    let mut entry = SortedNumericEntry::default();
    Self::read_sorted_numeric_with_entry(meta, &mut entry)?;
    Ok(entry)
  }
  fn read_sorted_numeric_with_entry<II>(meta: &mut II, entry: &mut SortedNumericEntry) -> Result<()>
  where
    II: IndexInput,
  {
    debug_assert!(entry.base == NumericEntry::default());
    let mut numeric_entry = NumericEntry::default();
    Self::read_numeric_with_entry(meta, &mut numeric_entry)?;
    entry.base = numeric_entry;
    entry.num_docs_with_field = meta.read_int()?;

    if entry.num_docs_with_field as usize != entry.base.num_values {
      entry.addresses_offset = meta.read_long()? as usize;
      let block_shift = meta.read_vint()?;
      entry.addresses_meta = Some(Box::new(load_meta(
        meta,
        entry.num_docs_with_field as i64 + 1,
        block_shift,
      )?));
      entry.addresses_length = meta.read_long()? as usize;
    }
    Ok(())
  }

  fn get_numeric(&self, entry: &NumericEntry) -> Result<Lucene90NumericDocValuesEnum<I>> {
    if entry.docs_with_field_offset == -2 {
      // empty
      Ok(Lucene90NumericDocValuesEnum::C(DocValues::empty_numeric()))
    } else if entry.docs_with_field_offset == -1 {
      // dense
      let dense_numeric_doc_values_base_enum = if entry.bits_per_value == 0 {
        DenseNumericDocValuesSubEnum::Dense(DenseNumericDocValuesBaseImpl {
          min_values: entry.min_value,
        })
      } else {
        let slice = self
          .data
          .random_access_slice(entry.values_offset, entry.values_length)?;
        // Prefetch the first page of data. Following pages are expected
        // to get prefetched through read-ahead.
        if slice.length()? > 0 {
          slice.prefetch(0, 1)?
        }
        if entry.block_shift >= 0 {
          // Every document has a value, but each block can use a different bit width.
          DenseNumericDocValuesSubEnum::Dense1(DenseNumericDocValuesBaseImpl1 {
            vbpv_reader: VaryingBPVReader::new(entry, slice, self.data.as_ref(), self.merging)?,
          })
        } else {
          let values = get_direct_reader_instance(
            self.merging,
            Some(slice),
            entry.bits_per_value as i32,
            0,
            entry.num_values,
          )?;
          match entry.table {
            Some(ref table) => {
              DenseNumericDocValuesSubEnum::Dense2(DenseNumericDocValuesBaseImpl2 {
                table: table.clone(),
                values,
              })
            },
            None => {
              // Ordinals usually need neither a scale nor an offset, so the packed value can be
              // returned directly.
              if entry.gcd == 1 && entry.min_value == 0 {
                DenseNumericDocValuesSubEnum::Dense3(DenseNumericDocValuesBaseImpl3 { values })
              } else {
                DenseNumericDocValuesSubEnum::Dense4(DenseNumericDocValuesBaseImpl4 {
                  values,
                  mul: entry.gcd,
                  delta: entry.min_value,
                })
              }
            },
          }
        }
      };
      Ok(Lucene90NumericDocValuesEnum::A(DenseNumericDocValues::new(
        dense_numeric_doc_values_base_enum,
        self.max_doc,
        -1,
      )))
    } else {
      let disi = IndexedDISIImpl::new(
        self.data.as_ref(),
        entry.docs_with_field_offset as usize,
        entry.docs_with_field_length,
        entry.jump_table_entry_count as i32,
        entry.dense_rank_power,
        entry.num_values as i64,
      )?;
      let sparse_numeric_doc_values_base_enum = if entry.bits_per_value == 0 {
        SparseNumericDocValuesSubEnum::Sparse(SparseNumericDocValuesBaseImpl {
          min_values: entry.min_value,
        })
      } else {
        let slice = self
          .data
          .random_access_slice(entry.values_offset, entry.values_length)?;
        // Prefetch the first page of data. Following pages are expected
        // to get prefetched through read-ahead.
        if slice.length()? > 0 {
          slice.prefetch(0, 1)?
        }
        // Sparse values can still use different bit widths in different blocks.
        if entry.block_shift >= 0 {
          SparseNumericDocValuesSubEnum::Sparse1(SparseNumericDocValuesBaseImpl1 {
            vbpv_reader: VaryingBPVReader::new(entry, slice, self.data.as_ref(), self.merging)?,
          })
        } else {
          let values = get_direct_reader_instance(
            self.merging,
            Some(slice),
            entry.bits_per_value as i32,
            0,
            entry.num_values,
          )?;
          match entry.table {
            Some(ref table) => {
              SparseNumericDocValuesSubEnum::Sparse2(SparseNumericDocValuesBaseImpl2 {
                table: table.clone(),
                values,
              })
            },
            None => {
              if entry.gcd == 1 && entry.min_value == 0 {
                SparseNumericDocValuesSubEnum::Sparse3(SparseNumericDocValuesBaseImpl3 { values })
              } else {
                SparseNumericDocValuesSubEnum::Sparse4(SparseNumericDocValuesBaseImpl4 {
                  values,
                  mul: entry.gcd,
                  delta: entry.min_value,
                })
              }
            },
          }
        }
      };
      Ok(Lucene90NumericDocValuesEnum::B(
        SparseNumericDocValues::new(sparse_numeric_doc_values_base_enum, Box::new(disi)),
      ))
    }
  }
  fn get_numeric_values(
    &self,
    entry: &NumericEntry,
  ) -> Result<LongValuesEnums<I::RandomAccessSlice>>
  where
    I: IndexInput,
  {
    let long_values = if entry.bits_per_value == 0 {
      LongValuesEnums::Constant(LongValuesImpl {
        min_values: entry.min_value,
      })
    } else {
      let slice = self
        .data
        .random_access_slice(entry.values_offset, entry.values_length)?;
      // Prefetch the first page of numeric values and leave later pages to read-ahead.
      if slice.length()? > 0 {
        slice.prefetch(0, 1)?
      }
      if entry.block_shift >= 0 {
        LongValuesEnums::Block(LongValuesImpl1 {
          vbpv_reader: VaryingBPVReader::new(entry, slice, self.data.as_ref(), self.merging)?,
        })
      } else {
        let values = get_direct_reader_instance(
          self.merging,
          Some(slice),
          entry.bits_per_value as i32,
          0,
          entry.num_values,
        )?;
        match entry.table {
          Some(ref table) => LongValuesEnums::Table(LongValuesImpl2 {
            table: table.clone(),
            values,
          }),
          None => {
            if entry.gcd != 1 {
              LongValuesEnums::Gcd(LongValuesImpl3 {
                values,
                gcd: entry.gcd,
                min_value: entry.min_value,
              })
            } else if entry.min_value != 0 {
              LongValuesEnums::Delta(LongValuesImpl4 {
                values,
                min_value: entry.min_value,
              })
            } else {
              match values {
                DirectPackedEnum::Direct1(values) => LongValuesEnums::Direct1(values),
                DirectPackedEnum::Direct2(values) => LongValuesEnums::Direct2(values),
                DirectPackedEnum::Direct4(values) => LongValuesEnums::Direct4(values),
                DirectPackedEnum::Direct8(values) => LongValuesEnums::Direct8(values),
                DirectPackedEnum::Direct12(values) => LongValuesEnums::Direct12(values),
                DirectPackedEnum::Direct16(values) => LongValuesEnums::Direct16(values),
                DirectPackedEnum::Direct20(values) => LongValuesEnums::Direct20(values),
                DirectPackedEnum::Direct24(values) => LongValuesEnums::Direct24(values),
                DirectPackedEnum::Direct28(values) => LongValuesEnums::Direct28(values),
                DirectPackedEnum::Direct32(values) => LongValuesEnums::Direct32(values),
                DirectPackedEnum::Direct40(values) => LongValuesEnums::Direct40(values),
                DirectPackedEnum::Direct48(values) => LongValuesEnums::Direct48(values),
                DirectPackedEnum::Direct56(values) => LongValuesEnums::Direct56(values),
                DirectPackedEnum::Direct64(values) => LongValuesEnums::Direct64(values),
                DirectPackedEnum::Merge(values) => LongValuesEnums::Merge(values),
                DirectPackedEnum::Zeroes(values) => LongValuesEnums::Zeroes(values),
              }
            }
          },
        }
      }
    };
    Ok(long_values)
  }

  fn get_sorted(&self, entry: &SortedEntry) -> Result<BaseSortedDocValues<I>> {
    let ords_entry = &entry.ords_entry;

    // Read ordinals directly when the entire stream has one positive
    // bit width. Constant ordinals use the zero-bit numeric path.
    if ords_entry.block_shift < 0 && ords_entry.bits_per_value > 0 {
      if ords_entry.gcd != 1 || ords_entry.min_value != 0 || ords_entry.table.is_some() {
        return Err(LuceneError::illegal_state(
          "Ordinals shouldn't use GCD, offset or table compression",
        ));
      }

      let slice = self
        .data
        .random_access_slice(ords_entry.values_offset, ords_entry.values_length)?;
      // Prefetch the first page of ordinals. Read-ahead can supply the following pages.
      if slice.length()? > 0 {
        slice.prefetch(0, 1)?;
      }

      let values = get_direct_reader_instance(
        self.merging,
        Some(slice),
        ords_entry.bits_per_value as i32,
        0,
        ords_entry.num_values,
      )?;

      let sub = if ords_entry.docs_with_field_offset == -1 {
        //dense
        BaseSortedDocValuesEnum::Dense(DenseBaseSortedDocValues::new(self.max_doc, values))
      } else if ords_entry.docs_with_field_offset >= 0 {
        // A nonnegative offset identifies a nonempty sparse set of documents with ordinals.
        let disi = IndexedDISIImpl::new(
          self.data.as_ref(),
          ords_entry.docs_with_field_offset as usize,
          ords_entry.docs_with_field_length,
          ords_entry.jump_table_entry_count as i32,
          ords_entry.dense_rank_power,
          ords_entry.num_values as i64,
        )?;
        BaseSortedDocValuesEnum::Sparse(SparseBaseSortedDocValues::new(disi, values))
      } else {
        let ords = self.get_numeric(ords_entry)?;
        BaseSortedDocValuesEnum::Impl(BaseSortedDocValuesOrdinals::new(ords, ords_entry))
      };
      return BaseSortedDocValues::new(entry, self.data.clone(), sub, self.merging);
    }

    let ords = self.get_numeric(ords_entry)?;
    let sub = BaseSortedDocValuesEnum::Impl(BaseSortedDocValuesOrdinals::new(ords, ords_entry));
    BaseSortedDocValues::new(entry, self.data.clone(), sub, self.merging)
  }

  fn get_sorted_numeric(
    &self,
    entry: &SortedNumericEntry,
  ) -> Result<Lucene90SortedNumericDocValuesEnum<I>>
  where
    I: IndexInput,
  {
    if entry.base.num_values == entry.num_docs_with_field as usize {
      return Ok(Lucene90SortedNumericDocValuesEnum::C(
        DocValues::singleton_numeric(self.get_numeric(&entry.base)?)?,
      ));
    }

    let addresses_input = self
      .data
      .random_access_slice(entry.addresses_offset, entry.addresses_length)?;
    // Prefetch the first page of data. Following pages are expected to get
    // prefetched through read-ahead.
    if addresses_input.length()? > 0 {
      addresses_input.prefetch(0, 1)?;
    }

    let Some(ref meta) = entry.addresses_meta else {
      return Err(LuceneError::illegal_state("addresses_meta is None"));
    };

    let addresses =
      DirectMonotonicReader::get_instance_with_merging(meta, addresses_input, self.merging)?;

    let values = self.get_numeric_values(&entry.base)?;

    if entry.base.docs_with_field_offset == -1 {
      // dense
      Ok(Lucene90SortedNumericDocValuesEnum::A(
        DenseSortedNumericDocValues::new(self.max_doc, values, addresses),
      ))
    } else {
      // sparse
      let disi = IndexedDISIImpl::new(
        self.data.as_ref(),
        entry.base.docs_with_field_offset as usize,
        entry.base.docs_with_field_length,
        entry.base.jump_table_entry_count as i32,
        entry.base.dense_rank_power,
        entry.num_docs_with_field as i64,
      )?;

      Ok(Lucene90SortedNumericDocValuesEnum::B(
        SpareSortedNumericDocValues::new(disi, values, addresses),
      ))
    }
  }
}

impl<I> CloseableRef for Lucene90DocValuesProducer<I>
where
  I: IndexInput,
{
  fn close(&self) -> Result<()> {
    CloseableRef::close(&self.data)
  }
}

struct Lucene90EncodedNumericField<'a, R> {
  entry: &'a NumericEntry,
  input: R,
  block_size: Option<usize>,
  jump_offset: Option<usize>,
}

impl<R: RandomAccessInput> EncodedNumericField for Lucene90EncodedNumericField<'_, R> {
  fn value_count(&self) -> usize {
    self.entry.num_values
  }

  fn encoded_block_size(&self) -> Option<usize> {
    self.block_size
  }

  fn group_at(&self, first_value: usize, value_count: usize) -> Result<EncodedNumericGroup<'_>> {
    let remaining = self
      .value_count()
      .checked_sub(first_value)
      .ok_or_else(|| LuceneError::illegal_argument("numeric group starts beyond field"))?;
    if value_count == 0 || value_count > remaining {
      return Err(LuceneError::illegal_argument(
        "invalid numeric group length",
      ));
    }

    if let (Some(block_size), Some(jump_offset)) = (self.block_size, self.jump_offset) {
      if first_value % block_size != 0 || value_count != remaining.min(block_size) {
        return Err(LuceneError::illegal_argument(
          "request must cover one encoded numeric block",
        ));
      }
      let invalid = || LuceneError::illegal_state("invalid numeric block range");
      let jump_position = (first_value / block_size)
        .checked_mul(8)
        .and_then(|offset| jump_offset.checked_add(offset))
        .ok_or_else(invalid)?;
      // Jump-table entries are absolute file offsets. Rebase them to the field's
      // value slice before reading the block header.
      let header = usize::try_from(self.input.read_long(jump_position)?)
        .ok()
        .and_then(|offset| offset.checked_sub(self.entry.values_offset))
        .filter(|&offset| jump_offset.saturating_sub(offset) >= 9)
        .ok_or_else(invalid)?;
      let bits_per_value = self.input.read_byte(header)?;
      let base = self.input.read_long(header + 1)?;
      if bits_per_value == 0 {
        return Ok(EncodedNumericGroup::Constant(base));
      }
      if jump_offset - header < 13 {
        return Err(invalid());
      }
      let start = header + 13;
      let len = usize::try_from(self.input.read_int(header + 9)?)
        .ok()
        .filter(|&len| len <= jump_offset - start)
        .ok_or_else(invalid)?;
      return Ok(EncodedNumericGroup::Packed {
        bytes: self.input.read_bytes(start, len)?,
        bits_per_value,
        gcd: self.entry.gcd,
        base,
      });
    }

    let bits_per_value = self.entry.bits_per_value as u8;
    if bits_per_value == 0 {
      return Ok(EncodedNumericGroup::Constant(self.entry.min_value));
    }
    let width = usize::from(bits_per_value);
    let invalid = || LuceneError::illegal_argument("invalid fixed-width numeric window");
    let start_bit = first_value.checked_mul(width).ok_or_else(invalid)?;
    if start_bit % 8 != 0 {
      return Err(invalid());
    }
    let len = value_count
      .checked_mul(width)
      .ok_or_else(invalid)?
      .div_ceil(8);
    let bytes = self.input.read_bytes(start_bit / 8, len)?;
    if let Some(table) = &self.entry.table {
      Ok(EncodedNumericGroup::Table {
        bytes,
        bits_per_value,
        values: table.as_slice(),
      })
    } else {
      Ok(EncodedNumericGroup::Packed {
        bytes,
        bits_per_value,
        gcd: self.entry.gcd,
        base: self.entry.min_value,
      })
    }
  }
}

impl<I> DocValuesProducer for Lucene90DocValuesProducer<I>
where
  I: IndexInput,
{
  type NumericDocValues = Lucene90NumericDocValuesEnum<I>;

  fn open_encoded_numeric_field(
    &self,
    field: &FieldInfo,
  ) -> Result<Option<Box<dyn EncodedNumericField + '_>>> {
    if *field.get_doc_values_type() != DocValuesType::Numeric {
      return Ok(None);
    }
    let Some(slot) = self.entries.numerics.get(&field.number) else {
      return Ok(None);
    };
    let entry = &self.entries.numeric_entries[*slot as usize];
    if entry.docs_with_field_offset != -1 {
      return Ok(None);
    }
    let block_size = if entry.block_shift >= 0 {
      Some(
        1usize
          .checked_shl(entry.block_shift as u32)
          .ok_or_else(|| LuceneError::illegal_state("invalid numeric block shift"))?,
      )
    } else {
      None
    };
    let jump_offset = if block_size.is_some() {
      if entry.value_jump_table_offset == -1 {
        return Err(LuceneError::unsupported_operation(
          "numeric field has no value jump table",
        ));
      }
      let offset = usize::try_from(entry.value_jump_table_offset)
        .ok()
        .and_then(|offset| offset.checked_sub(entry.values_offset))
        .filter(|&offset| offset <= entry.values_length)
        .ok_or_else(|| LuceneError::illegal_state("invalid numeric jump table offset"))?;
      Some(offset)
    } else {
      None
    };
    let input = self
      .data
      .random_access_slice(entry.values_offset, entry.values_length)?;
    Ok(Some(Box::new(Lucene90EncodedNumericField {
      entry,
      input,
      block_size,
      jump_offset,
    })))
  }

  fn get_numeric(&self, field: &Arc<FieldInfo>) -> Result<Lucene90NumericDocValuesEnum<I>> {
    let slot = self.entries.numerics.get(&field.number).ok_or_else(|| {
      LuceneError::illegal_state(format!("Missing numeric entry for field {}", field.number))
    })?;
    self.get_numeric(&self.entries.numeric_entries[*slot as usize])
  }

  type BinaryDocValues = Lucene90BinaryDocValuesEnum<I>;

  fn get_binary(&self, field: &Arc<FieldInfo>) -> Result<Self::BinaryDocValues> {
    let entry = self.entries.binaries.get(&field.number);
    let Some(entry) = entry else {
      return Err(LuceneError::illegal_state(format!(
        "Missing sorted set entry for field {}",
        field.number
      )));
    };
    if entry.docs_with_field_offset == -2 {
      return Ok(Lucene90BinaryDocValuesEnum::Empty(DocValues::empty_binary()));
    }
    let bytes_slice = self
      .data
      .random_access_slice(entry.data_offset, entry.data_length)?;
    // Prefetch the first page of data. Following pages are expected
    // to get prefetched through read-ahead.
    if bytes_slice.length()? > 0 {
      bytes_slice.prefetch(0, 1)?;
    }
    let max_length = entry.max_length as usize;
    if entry.docs_with_field_offset == -1 {
      // Every document has a binary value, so the document ID is its index.
      let dense = if entry.min_length == entry.max_length {
        // fixed length
        let base = DenseBinaryDocValuesBaseImpl {
          bytes_slice,
          length: max_length,
        };
        DenseBinaryDocValuesBaseEnum::Dense(base)
      } else {
        // Variable-length values use adjacent addresses to delimit each document's bytes.
        let addresses_data = self
          .data
          .random_access_slice(entry.addresses_offset, entry.addresses_length)?;
        // Prefetch the first page of data. Following pages are
        // expected to get prefetched through
        // read-ahead.
        if addresses_data.length()? > 0 {
          addresses_data.prefetch(0, 1)?;
        }
        let Some(ref meta) = entry.addresses_meta else {
          return Err(LuceneError::illegal_state("addresses_meta is None"))?;
        };
        let addresses = DirectMonotonicReader::get_instance(meta, addresses_data)?;
        let base = DenseBinaryDocValuesBaseImpl1 {
          bytes_slice,
          addresses,
        };
        DenseBinaryDocValuesBaseEnum::Dense1(base)
      };
      Ok(Lucene90BinaryDocValuesEnum::Dense(
        DenseBinaryDocValues::new(dense, self.max_doc),
      ))
    } else {
      // Map each document with a binary value to its position in the sparse stream.
      let disi = IndexedDISIImpl::new(
        self.data.as_ref(),
        entry.docs_with_field_offset as usize,
        entry.docs_with_field_length,
        entry.jump_table_entry_count as i32,
        entry.dense_rank_power as i8,
        entry.num_docs_with_field as i64,
      )?;

      let sub = if entry.min_length == entry.max_length {
        // fixed-length
        SparseBinaryDocValuesBaseEnum::Sparse(SparseBinaryDocValuesBaseImpl {
          bytes_slice,
          length: max_length,
        })
      } else {
        // variable-length
        let addresses_data = self
          .data
          .random_access_slice(entry.addresses_offset, entry.addresses_length)?;
        // Prefetch the first page of sparse binary addresses and rely on read-ahead for the rest.
        if addresses_data.length()? > 0 {
          addresses_data.prefetch(0, 1)?;
        }
        let Some(ref meta) = entry.addresses_meta else {
          return Err(LuceneError::illegal_state("addresses_meta is None"));
        };

        let addresses = DirectMonotonicReader::get_instance(meta, addresses_data)?;
        SparseBinaryDocValuesBaseEnum::Sparse1(SparseBinaryDocValuesBaseImpl1 {
          bytes_slice,
          addresses,
        })
      };
      Ok(Lucene90BinaryDocValuesEnum::Sparse(
        SparseBinaryDocValues::new(sub, disi),
      ))
    }
  }

  type SortedDocValues = Lucene90SortedDocValuesEnum<I>;

  fn get_sorted(&self, field: &Arc<FieldInfo>) -> Result<Self::SortedDocValues> {
    let entry = self.entries.sorted.get(&field.number).ok_or_else(|| {
      LuceneError::illegal_state(format!("Missing sorted entry for field {}", field.number))
    })?;
    self.get_sorted(entry)
  }

  type SortedNumericDocValues = Lucene90SortedNumericDocValuesEnum<I>;

  fn get_sorted_numeric(&self, field: &Arc<FieldInfo>) -> Result<Self::SortedNumericDocValues> {
    let entry = self
      .entries
      .sorted_numerics
      .get(&field.number)
      .ok_or_else(|| {
        LuceneError::illegal_state(format!(
          "Missing sorted numeric entry for field {}",
          field.number
        ))
      })?;
    self.get_sorted_numeric(entry)
  }

  type SortedSetDocValues = Lucene90SortedSetDocValuesEnum<I>;

  fn get_sorted_set(&self, field: &Arc<FieldInfo>) -> Result<Self::SortedSetDocValues> {
    let field_number = field.number;
    let entry = self.entries.sorted_sets.get(&field_number);
    let Some(entry) = entry else {
      return Err(LuceneError::illegal_state(format!(
        "Missing sorted set entry for field {field_number}"
      )));
    };
    if let Some(ref single_value_entry) = entry.single_value_entry {
      let singleton = DocValues::singleton_sorted(self.get_sorted(single_value_entry)?)?;
      return Ok(Lucene90SortedSetDocValuesEnum::Single(singleton));
    }
    // Use a direct packed reader when the ordinal list has a single
    // positive bit width and no table, scale or offset.
    let Some(ref ords_entry) = entry.ords_entry else {
      return Err(LuceneError::illegal_state("ords_entry is None"))?;
    };
    if ords_entry.base.block_shift < 0 && ords_entry.base.bits_per_value > 0 {
      if ords_entry.base.gcd != 1
        || ords_entry.base.min_value != 0
        || ords_entry.base.table.is_some()
      {
        return Err(LuceneError::illegal_state(
          "Ordinals shouldn't use GCD, offset or table compression",
        ));
      }

      let addresses_input = self
        .data
        .random_access_slice(ords_entry.addresses_offset, ords_entry.addresses_length)?;
      // Prefetch the first page of ordinal list addresses. Read-ahead handles later pages.
      if addresses_input.length()? > 0 {
        addresses_input.prefetch(0, 1)?;
      }
      let Some(ref meta) = ords_entry.addresses_meta else {
        return Err(LuceneError::illegal_state("addresses_meta is None"));
      };

      let addresses = DirectMonotonicReader::get_instance(meta, addresses_input)?;

      let slice = self
        .data
        .random_access_slice(ords_entry.base.values_offset, ords_entry.base.values_length)?;
      // Prefetch the first page of packed ordinals and leave subsequent pages to read-ahead.
      if slice.length()? > 0 {
        slice.prefetch(0, 1)?;
      }
      let values = DirectReader::get_instance(slice, ords_entry.base.bits_per_value as i32)?;

      let sub = if ords_entry.base.docs_with_field_offset == -1 {
        // Dense ordinal lists have an address for every document.
        BaseSortedSetDocValuesEnum::Dense(DenseBaseSortedSetDocValues::new(
          self.max_doc,
          values,
          addresses,
        ))
      } else if ords_entry.base.docs_with_field_offset >= 0 {
        //sparse
        let disi = IndexedDISIImpl::new(
          self.data.as_ref(),
          ords_entry.base.docs_with_field_offset as usize,
          ords_entry.base.docs_with_field_length,
          ords_entry.base.jump_table_entry_count as i32,
          ords_entry.base.dense_rank_power,
          ords_entry.base.num_values as i64,
        )?;
        BaseSortedSetDocValuesEnum::Sparse(SparseBaseSortedSetDocValues::new(
          disi, values, addresses,
        ))
      } else {
        let ords = self.get_sorted_numeric(ords_entry)?;
        BaseSortedSetDocValuesEnum::Impl(BaseSortedSetDocValuesOrdinals::new(ords))
      };
      return Ok(Lucene90SortedSetDocValuesEnum::Multi(
        BaseSortedSetDocValues::new(entry, self.data.clone(), sub, self.merging)?,
      ));
    }

    let ords = self.get_sorted_numeric(ords_entry)?;
    let sub = BaseSortedSetDocValuesEnum::Impl(BaseSortedSetDocValuesOrdinals::new(ords));
    Ok(Lucene90SortedSetDocValuesEnum::Multi(
      BaseSortedSetDocValues::new(entry, self.data.clone(), sub, self.merging)?,
    ))
  }

  type DocValuesSkipper = Lucene90Skipper<I::IndexInput>;

  fn get_skipper(&self, field: &Arc<FieldInfo>) -> Result<Option<Self::DocValuesSkipper>> {
    let entry = self.entries.skippers.get(&field.number).ok_or_else(|| {
      LuceneError::illegal_state(format!("Missing skipper entry for field {}", field.number))
    })?;

    let input = self.data.slice(
      "doc value skipper",
      entry.offset as usize,
      entry.length as usize,
    )?;

    // Prefetch the first page of skip intervals. Later pages can use read-ahead.
    if input.length()? > 0 {
      input.prefetch(0, 1)?;
    }
    Ok(Some(DocValuesSkipperImpl::new(input, *entry)))
  }

  fn check_integrity(&self) -> Result<()> {
    CodecUtil::checksum_entire_file(self.data.as_ref())?;
    Ok(())
  }

  fn get_merge_instance(&self) -> Result<Option<Self>>
  where
    Self: Sized,
  {
    // Share immutable field entries through Arc and clone the data
    // input so the merge reader has its own cursor.
    Ok(Some(Lucene90DocValuesProducer::with_merging(
      self.entries.clone(),
      self.data.as_ref(),
      self.max_doc,
      self.version,
    )?))
  }
}
type NumericTableCache = HashSet<Arc<Vec<i64>>>;

fn share_numeric_table(entry: &mut NumericEntry, cache: Option<&mut NumericTableCache>) {
  let (Some(table), Some(cache)) = (&mut entry.table, cache) else {
    return;
  };
  if let Some(existing) = cache.get(table.as_ref()) {
    *table = Arc::clone(existing);
  } else if cache.len() < 64 {
    cache.insert(Arc::clone(table));
  }
}

#[derive(Debug, Clone, Copy)]
pub struct DocValuesSkipperEntry {
  pub offset: i64,
  pub length: i64,
  pub min_value: i64,
  pub max_value: i64,
  pub doc_count: i32,
  pub max_doc_id: i32,
}
#[derive(Debug, Clone, Default, Eq, PartialEq)]
pub struct NumericEntry {
  pub table: Option<Arc<Vec<i64>>>,
  pub block_shift: i32,
  pub bits_per_value: i8,
  pub docs_with_field_offset: i64,
  pub docs_with_field_length: usize,
  pub jump_table_entry_count: i16,
  pub dense_rank_power: i8,
  pub num_values: usize,
  pub min_value: i64,
  pub gcd: i64,
  pub values_offset: usize,
  pub values_length: usize,
  pub value_jump_table_offset: i64, // -1 if no jump-table
}

pub struct BinaryEntry {
  pub data_offset: usize,
  pub data_length: usize,
  pub docs_with_field_offset: i64,
  pub docs_with_field_length: usize,
  pub jump_table_entry_count: i16,
  pub dense_rank_power: u8,
  pub num_docs_with_field: i32,
  pub min_length: i32,
  pub max_length: i32,
  pub addresses_offset: usize,
  pub addresses_length: usize,
  pub addresses_meta: Option<Box<Meta>>,
}

#[derive(Default)]
pub struct TermsDictEntry {
  pub terms_dict_size: i64,
  pub terms_addresses_meta: Option<Meta>,
  pub max_term_length: i32,
  pub terms_data_offset: usize,
  pub terms_data_length: usize,
  pub terms_addresses_offset: usize,
  pub terms_addresses_length: usize,
  pub terms_dict_index_shift: i32,
  pub terms_index_addresses_meta: Option<Meta>,
  pub terms_index_offset: usize,
  pub terms_index_length: usize,
  pub terms_index_addresses_offset: usize,
  pub terms_index_addresses_length: usize,
  pub max_block_length: i32,
}

pub struct SortedEntry {
  pub ords_entry: NumericEntry,
  pub terms_dict_entry: Arc<TermsDictEntry>,
}

#[derive(Default)]
pub struct SortedSetEntry {
  pub single_value_entry: Option<Box<SortedEntry>>,
  pub ords_entry: Option<Box<SortedNumericEntry>>,
  pub terms_dict_entry: Option<Arc<TermsDictEntry>>,
}
#[derive(Default)]
pub struct SortedNumericEntry {
  pub base: NumericEntry,
  pub num_docs_with_field: i32,
  pub addresses_meta: Option<Box<Meta>>,
  pub addresses_offset: usize,
  pub addresses_length: usize,
}
pub struct DenseNumericDocValues<R, V = DenseNumericDocValuesSubEnum<R>, D = i32> {
  sub: V,
  max_doc: i32,
  doc: D,
  reader: PhantomData<fn() -> R>,
}
impl<R, V, D> DenseNumericDocValues<R, V, D> {
  pub(super) fn new(sub: V, max_doc: i32, doc: D) -> Self {
    Self {
      sub,
      max_doc,
      doc,
      reader: PhantomData,
    }
  }
}

impl<R: RandomAccessInput> DenseNumericDocValues<R> {
  fn visit<V: NumericDocValuesVisitor>(&mut self, visitor: V) -> V::Output {
    self.sub.visit(self.max_doc, &mut self.doc, visitor)
  }
}

impl<R, V, D> DocValuesIterator for DenseNumericDocValues<R, V, D>
where
  V: DenseNumericDocValuesBase,
  D: BorrowMut<i32>,
{
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    *self.doc.borrow_mut() = target;
    Ok(true)
  }
}

impl<R, V, D> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for DenseNumericDocValues<R, V, D>
{
}
impl<R, V, D> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for DenseNumericDocValues<R, V, D>
{
}

impl<R, V, D> DocIdSetIterator for DenseNumericDocValues<R, V, D>
where
  V: DenseNumericDocValuesBase,
  D: BorrowMut<i32>,
{
  fn doc_id(&self) -> i32 {
    *self.doc.borrow()
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.advance(*self.doc.borrow() + 1)
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    let doc = self.doc.borrow_mut();
    if target >= self.max_doc {
      *doc = NO_MORE_DOCS;
    } else {
      *doc = target;
    }
    Ok(*doc)
  }

  fn cost(&self) -> Result<i64> {
    Ok(self.max_doc as i64)
  }
}

impl<R, V, D> NumericDocValues for DenseNumericDocValues<R, V, D>
where
  V: DenseNumericDocValuesBase,
  D: BorrowMut<i32>,
{
  #[inline(always)]
  fn long_value(&mut self) -> Result<i64> {
    self.sub.long_value(*self.doc.borrow())
  }
}

pub struct SparseNumericDocValues<
  I,
  V = SparseNumericDocValuesSubEnum<<I as IndexInput>::RandomAccessSlice>,
  D = Box<IndexedDISIImpl<<I as IndexInput>::IndexInput, <I as IndexInput>::RandomAccessSlice>>,
> where
  I: IndexInput,
{
  sub: V,
  disi: D,
  input: PhantomData<fn() -> I>,
}

impl<I: IndexInput, V, D> SparseNumericDocValues<I, V, D> {
  pub(super) fn new(sub: V, disi: D) -> Self {
    Self {
      sub,
      disi,
      input: PhantomData,
    }
  }
}

impl<I: IndexInput> SparseNumericDocValues<I> {
  fn visit<V: NumericDocValuesVisitor>(&mut self, visitor: V) -> V::Output {
    self.sub.visit::<I, _>(self.disi.as_mut(), visitor)
  }
}

impl<I, V, D> DocValuesIterator for SparseNumericDocValues<I, V, D>
where
  I: IndexInput,
  D: BorrowMut<IndexedDISIImpl<I::IndexInput, I::RandomAccessSlice>>,
{
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    self.disi.borrow_mut().advance_exact(target)
  }
}

impl<I: IndexInput, V, D> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for SparseNumericDocValues<I, V, D>
{
}
impl<I: IndexInput, V, D> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for SparseNumericDocValues<I, V, D>
{
}

impl<I, V, D> DocIdSetIterator for SparseNumericDocValues<I, V, D>
where
  I: IndexInput,
  D: BorrowMut<IndexedDISIImpl<I::IndexInput, I::RandomAccessSlice>>,
{
  fn doc_id(&self) -> i32 {
    self.disi.borrow().doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.disi.borrow_mut().next_doc()
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.disi.borrow_mut().advance(target)
  }

  fn cost(&self) -> Result<i64> {
    self.disi.borrow().cost()
  }
}

impl<I, V, D> NumericDocValues for SparseNumericDocValues<I, V, D>
where
  I: IndexInput,
  V: SparseNumericDocValuesBase<I>,
  D: BorrowMut<IndexedDISIImpl<I::IndexInput, I::RandomAccessSlice>>,
{
  fn long_value(&mut self) -> Result<i64> {
    self.sub.long_value(self.disi.borrow())
  }
}

pub struct DenseBinaryDocValues<R> {
  sub: DenseBinaryDocValuesBaseEnum<R>,
  max_doc: i32,
  doc: i32,
}
impl<R> DenseBinaryDocValues<R> {
  fn new(sub: DenseBinaryDocValuesBaseEnum<R>, max_doc: i32) -> Self {
    Self {
      sub,
      max_doc,
      doc: -1,
    }
  }
}

impl<R> DocValuesIterator for DenseBinaryDocValues<R>
where
  R: RandomAccessInput,
{
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    self.doc = target;
    Ok(true)
  }
}

impl<R> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for DenseBinaryDocValues<R>
where
  R: RandomAccessInput,
{
}
impl<R> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess for DenseBinaryDocValues<R> where
  R: RandomAccessInput
{
}

impl<R> DocIdSetIterator for DenseBinaryDocValues<R>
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
    } else {
      self.doc = target;
    }
    Ok(self.doc)
  }

  fn cost(&self) -> Result<i64> {
    Ok(self.max_doc as i64)
  }
}

impl<R> BinaryDocValues for DenseBinaryDocValues<R>
where
  R: RandomAccessInput,
{
  type Value<'a>
    = BytesRefCow<'a>
  where
    Self: 'a;

  fn binary_value(&self) -> Result<Self::Value<'_>> {
    self.sub.binary_value(self.doc).map(BytesRefCow)
  }
}

pub struct SparseBinaryDocValues<I>
where
  I: IndexInput,
{
  sub: SparseBinaryDocValuesBaseEnum<I::RandomAccessSlice>,
  disi: IndexedDISIImpl<I::IndexInput, I::RandomAccessSlice>,
}

impl<I> SparseBinaryDocValues<I>
where
  I: IndexInput,
{
  fn new(
    sub: SparseBinaryDocValuesBaseEnum<I::RandomAccessSlice>,
    disi: IndexedDISIImpl<I::IndexInput, I::RandomAccessSlice>,
  ) -> Self {
    Self { sub, disi }
  }
}

impl<I> DocValuesIterator for SparseBinaryDocValues<I>
where
  I: IndexInput,
{
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    self.disi.advance_exact(target)
  }
}

impl<I> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for SparseBinaryDocValues<I>
where
  I: IndexInput,
{
}
impl<I> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess for SparseBinaryDocValues<I> where
  I: IndexInput
{
}

impl<I> DocIdSetIterator for SparseBinaryDocValues<I>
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

impl<I> BinaryDocValues for SparseBinaryDocValues<I>
where
  I: IndexInput,
{
  type Value<'a>
    = BytesRefCow<'a>
  where
    Self: 'a;

  fn binary_value(&self) -> Result<Self::Value<'_>> {
    <SparseBinaryDocValuesBaseEnum<I::RandomAccessSlice> as SparseBinaryDocValuesBase<I>>::binary_value(
      &self.sub,
      &self.disi,
    ).map(BytesRefCow)
  }
}

/// Reads numeric blocks with independent minima and bit widths. Sequential
/// access reuses the current block or starts at its end. With a jump table,
/// other block requests, including backward jumps, use the stored absolute
/// offset. Without one the reader can only scan headers forward.
struct VaryingBPVReader<R> {
  // Keep packed values and block offsets in separate random-access views.
  slice: R,
  rank_slice: Option<R>,
  values_offset: usize,
  num_values: usize,

  shift: usize,
  mul: i64,
  mask: usize,

  block: Option<usize>,
  delta: i64,
  offset: usize,
  block_end_offset: usize,
  merging: bool,
  values: Option<DirectPackedEnum<R>>,
}

impl<R> VaryingBPVReader<R>
where
  R: RandomAccessInput,
{
  fn new<I>(
    entry: &NumericEntry,
    slice: I::RandomAccessSlice,
    data: &I,
    merging: bool,
  ) -> Result<Box<Self>>
  where
    I: IndexInput<RandomAccessSlice = R>,
  {
    let rank_slice = if entry.value_jump_table_offset == -1 {
      None
    } else {
      let offset = entry.value_jump_table_offset as usize;
      let slice = data.random_access_slice(offset, data.length()? - offset)?;
      // Prefetch the first jump table page and let read-ahead fetch the rest.
      if slice.length()? > 0 {
        slice.prefetch(0, 1)?;
      }
      Some(slice)
    };
    debug_assert!(entry.block_shift >= 0);
    let shift = entry.block_shift as usize;
    let mul = entry.gcd;
    let mask = (1 << shift) - 1;

    Ok(Box::new(Self {
      slice,
      rank_slice,
      values_offset: entry.values_offset,
      num_values: entry.num_values,
      shift,
      mul,
      mask: mask as usize,
      block: None,
      delta: 0,
      offset: 0,
      block_end_offset: 0,
      merging,
      values: None,
    }))
  }

  #[inline(always)]
  fn get_long_value(&mut self, index: usize) -> Result<i64> {
    let block = index >> self.shift;

    if self.block != Some(block) {
      self.load_block(block)?;
    }
    let v = self
      .values
      .as_mut()
      .ok_or_else(|| LuceneError::illegal_state("values is None"))?;
    Ok(
      self
        .mul
        .wrapping_mul(v.read_from_slice(index & self.mask, Some(&self.slice))?)
        .wrapping_add(self.delta),
    )
  }

  #[cold]
  #[inline(never)]
  fn load_block(&mut self, block: usize) -> Result<()> {
    let mut bits_per_value;
    loop {
      // The previous block's end already points at the next header. Consult the jump table only
      // for a nonsequential request.
      if let Some(ref rank_slice) = self.rank_slice
        && block != self.block.map_or(0, |block| block + 1)
      {
        self.block_end_offset = (rank_slice.read_long(block * BitUtil::LONG_BYTES)? as usize)
          .checked_sub(self.values_offset)
          .ok_or_else(|| LuceneError::illegal_state("underflow?"))?;
        self.block = block.checked_sub(1);
      }

      self.offset = self.block_end_offset;
      bits_per_value = self.slice.read_byte(self.offset)? as i32;
      self.offset += 1;

      self.delta = self.slice.read_long(self.offset)?;
      self.offset += BitUtil::LONG_BYTES;

      if bits_per_value == 0 {
        self.block_end_offset = self.offset;
      } else {
        let length = self.slice.read_int(self.offset)? as usize;
        self.offset += BitUtil::INT_BYTES;
        self.block_end_offset = self.offset + length;
      }

      self.block = Some(self.block.map_or(0, |block| block + 1));
      if self.block == Some(block) {
        break;
      }
    }
    let num_values = std::cmp::min(1 << self.shift, self.num_values - (block << self.shift));

    self.values = if bits_per_value == 0 {
      Some(DirectPackedEnum::Zeroes(Zeroes))
    } else {
      Some(get_direct_reader_instance(
        self.merging,
        None,
        bits_per_value,
        self.offset,
        num_values,
      )?)
    };
    Ok(())
  }
}

pub struct DocValuesSkipperImpl<I> {
  // TODO: Consider storing the actual maximum skip level for the segment so the skipper can
  // size its state accordingly.
  min_doc_id: [i32; Lucene90DocValuesFormat::SKIP_INDEX_MAX_LEVEL],
  max_doc_id: [i32; Lucene90DocValuesFormat::SKIP_INDEX_MAX_LEVEL],
  min_value: [i64; Lucene90DocValuesFormat::SKIP_INDEX_MAX_LEVEL],
  max_value: [i64; Lucene90DocValuesFormat::SKIP_INDEX_MAX_LEVEL],
  doc_count: [i32; Lucene90DocValuesFormat::SKIP_INDEX_MAX_LEVEL],
  levels: usize,
  input: I,
  entry: DocValuesSkipperEntry,
}
impl<I> DocValuesSkipperImpl<I> {
  pub fn new(input: I, entry: DocValuesSkipperEntry) -> Self {
    Self {
      min_doc_id: [-1; Lucene90DocValuesFormat::SKIP_INDEX_MAX_LEVEL],
      max_doc_id: [-1; Lucene90DocValuesFormat::SKIP_INDEX_MAX_LEVEL],
      min_value: [0; Lucene90DocValuesFormat::SKIP_INDEX_MAX_LEVEL],
      max_value: [0; Lucene90DocValuesFormat::SKIP_INDEX_MAX_LEVEL],
      doc_count: [0; Lucene90DocValuesFormat::SKIP_INDEX_MAX_LEVEL],
      levels: 1,
      input,
      entry,
    }
  }
}
impl<I> DocValuesSkipper for DocValuesSkipperImpl<I>
where
  I: IndexInput,
{
  fn advance(&mut self, target: i32) -> Result<()> {
    if target > self.entry.max_doc_id {
      // skipper is exhausted
      for i in 0..Lucene90DocValuesFormat::SKIP_INDEX_MAX_LEVEL {
        self.min_doc_id[i] = NO_MORE_DOCS;
        self.max_doc_id[i] = NO_MORE_DOCS;
      }
    } else {
      // find next interval
      debug_assert!(
        target > self.max_doc_id[0],
        "target must be bigger than current interval"
      );

      let jump_lengths = &*SKIP_INDEX_JUMP_LENGTH_PER_LEVEL;
      loop {
        self.levels = self.input.read_byte()? as usize;

        debug_assert!(
          self.levels <= Lucene90DocValuesFormat::SKIP_INDEX_MAX_LEVEL && self.levels > 0,
          "level out of range [{}]",
          self.levels
        );

        let mut valid = true;

        // Test the largest interval first. Its maximum document ID
        // determines whether the lower levels need to be read.
        for level in (0..self.levels).rev() {
          let max_doc = self.input.read_int()?;
          self.max_doc_id[level] = max_doc;
          if max_doc < target {
            // The target lies beyond this interval. Jump over the remaining data covered by
            // this level.
            IndexInput::skip_bytes(&mut self.input, jump_lengths[level])?;
            valid = false;
            break;
          }
          self.min_doc_id[level] = self.input.read_int()?;
          self.max_value[level] = self.input.read_long()?;
          self.min_value[level] = self.input.read_long()?;
          self.doc_count[level] = self.input.read_int()?;
        }

        if valid {
          // Retain earlier higher-level summaries that still cover the target.
          while self.levels < Lucene90DocValuesFormat::SKIP_INDEX_MAX_LEVEL
            && self.max_doc_id[self.levels] >= target
          {
            self.levels += 1;
          }
          break;
        }
      }
    }
    Ok(())
  }

  fn num_levels(&self) -> usize {
    self.levels
  }

  fn min_doc_id_with_level(&self, level: usize) -> i32 {
    self.min_doc_id[level]
  }

  fn max_doc_id_with_level(&self, level: usize) -> i32 {
    self.max_doc_id[level]
  }

  fn min_value_with_level(&self, level: usize) -> i64 {
    self.min_value[level]
  }

  fn max_value_with_level(&self, level: usize) -> i64 {
    self.max_value[level]
  }

  fn doc_count_with_level(&self, level: usize) -> i32 {
    self.doc_count[level]
  }

  fn min_value(&self) -> i64 {
    self.entry.min_value
  }

  fn max_value(&self) -> i64 {
    self.entry.max_value
  }

  fn doc_count(&self) -> i32 {
    self.entry.doc_count
  }
}

pub trait DenseNumericDocValuesBase {
  fn long_value(&mut self, doc: i32) -> Result<i64>;
}

impl<V: DenseNumericDocValuesBase> DenseNumericDocValuesBase for &mut V {
  #[inline]
  fn long_value(&mut self, doc: i32) -> Result<i64> {
    (**self).long_value(doc)
  }
}
pub struct DenseNumericDocValuesBaseImpl {
  min_values: i64,
}
impl DenseNumericDocValuesBase for DenseNumericDocValuesBaseImpl {
  fn long_value(&mut self, _doc: i32) -> Result<i64> {
    Ok(self.min_values)
  }
}
pub struct DenseNumericDocValuesBaseImpl1<R> {
  vbpv_reader: Box<VaryingBPVReader<R>>,
}
impl<R> DenseNumericDocValuesBase for DenseNumericDocValuesBaseImpl1<R>
where
  R: RandomAccessInput,
{
  fn long_value(&mut self, doc: i32) -> Result<i64> {
    self.vbpv_reader.get_long_value(doc.try_convert()?)
  }
}
pub struct DenseNumericDocValuesBaseImpl2<R> {
  table: Arc<Vec<i64>>,
  values: DirectPackedEnum<R>,
}
impl<R> DenseNumericDocValuesBase for DenseNumericDocValuesBaseImpl2<R>
where
  R: RandomAccessInput,
{
  fn long_value(&mut self, doc: i32) -> Result<i64> {
    Ok(self.table[self.values.get_mut(doc as usize)? as usize])
  }
}
pub struct DenseNumericDocValuesBaseImpl3<R> {
  values: DirectPackedEnum<R>,
}
impl<R> DenseNumericDocValuesBase for DenseNumericDocValuesBaseImpl3<R>
where
  R: RandomAccessInput,
{
  fn long_value(&mut self, doc: i32) -> Result<i64> {
    self.values.get_mut(doc as usize)
  }
}
pub struct DenseNumericDocValuesBaseImpl4<R> {
  values: DirectPackedEnum<R>,
  mul: i64,
  delta: i64,
}
impl<R> DenseNumericDocValuesBase for DenseNumericDocValuesBaseImpl4<R>
where
  R: RandomAccessInput,
{
  fn long_value(&mut self, doc: i32) -> Result<i64> {
    Ok(
      self
        .mul
        .wrapping_mul(self.values.get_mut(doc as usize)?)
        .wrapping_add(self.delta),
    )
  }
}

pub trait SparseNumericDocValuesBase<I>
where
  I: IndexInput,
{
  fn long_value(
    &mut self,
    disi: &IndexedDISIImpl<I::IndexInput, I::RandomAccessSlice>,
  ) -> Result<i64>;
}

impl<I: IndexInput, V: SparseNumericDocValuesBase<I>> SparseNumericDocValuesBase<I> for &mut V {
  #[inline]
  fn long_value(
    &mut self,
    disi: &IndexedDISIImpl<I::IndexInput, I::RandomAccessSlice>,
  ) -> Result<i64> {
    (**self).long_value(disi)
  }
}

pub struct SparseNumericDocValuesBaseImpl {
  min_values: i64,
}
impl<I> SparseNumericDocValuesBase<I> for SparseNumericDocValuesBaseImpl
where
  I: IndexInput,
{
  fn long_value(
    &mut self,
    _disi: &IndexedDISIImpl<I::IndexInput, I::RandomAccessSlice>,
  ) -> Result<i64> {
    Ok(self.min_values)
  }
}
pub struct SparseNumericDocValuesBaseImpl1<R> {
  vbpv_reader: Box<VaryingBPVReader<R>>,
}
impl<I> SparseNumericDocValuesBase<I> for SparseNumericDocValuesBaseImpl1<I::RandomAccessSlice>
where
  I: IndexInput,
{
  fn long_value(
    &mut self,
    disi: &IndexedDISIImpl<I::IndexInput, I::RandomAccessSlice>,
  ) -> Result<i64> {
    let index = disi.index_u();
    self.vbpv_reader.get_long_value(index)
  }
}
pub struct SparseNumericDocValuesBaseImpl2<R> {
  table: Arc<Vec<i64>>,
  values: DirectPackedEnum<R>,
}
impl<I> SparseNumericDocValuesBase<I> for SparseNumericDocValuesBaseImpl2<I::RandomAccessSlice>
where
  I: IndexInput,
{
  fn long_value(
    &mut self,
    disi: &IndexedDISIImpl<I::IndexInput, I::RandomAccessSlice>,
  ) -> Result<i64> {
    Ok(self.table[self.values.get_mut(disi.index_u())? as usize])
  }
}
pub struct SparseNumericDocValuesBaseImpl3<R> {
  values: DirectPackedEnum<R>,
}
impl<I> SparseNumericDocValuesBase<I> for SparseNumericDocValuesBaseImpl3<I::RandomAccessSlice>
where
  I: IndexInput,
{
  fn long_value(
    &mut self,
    disi: &IndexedDISIImpl<I::IndexInput, I::RandomAccessSlice>,
  ) -> Result<i64> {
    self.values.get_mut(disi.index_u())
  }
}
pub struct SparseNumericDocValuesBaseImpl4<R> {
  values: DirectPackedEnum<R>,
  mul: i64,
  delta: i64,
}
impl<I> SparseNumericDocValuesBase<I> for SparseNumericDocValuesBaseImpl4<I::RandomAccessSlice>
where
  I: IndexInput,
{
  fn long_value(
    &mut self,
    disi: &IndexedDISIImpl<I::IndexInput, I::RandomAccessSlice>,
  ) -> Result<i64> {
    Ok(
      self
        .mul
        .wrapping_mul(self.values.get_mut(disi.index_u())?)
        .wrapping_add(self.delta),
    )
  }
}

pub struct LongValuesImpl {
  min_values: i64,
}
impl LongValues for LongValuesImpl {
  fn get_mut(&mut self, index: usize) -> Result<i64> {
    self.get(index)
  }

  fn get(&self, _index: usize) -> Result<i64> {
    Ok(self.min_values)
  }
}
pub struct LongValuesImpl1<R> {
  vbpv_reader: Box<VaryingBPVReader<R>>,
}
impl<R> LongValues for LongValuesImpl1<R>
where
  R: RandomAccessInput,
{
  fn get_mut(&mut self, index: usize) -> Result<i64> {
    self.vbpv_reader.get_long_value(index)
  }
}
pub struct LongValuesImpl2<R> {
  table: Arc<Vec<i64>>,
  values: DirectPackedEnum<R>,
}
impl<R> LongValues for LongValuesImpl2<R>
where
  R: RandomAccessInput,
{
  fn get_mut(&mut self, index: usize) -> Result<i64> {
    Ok(self.table[self.values.get_mut(index)? as usize])
  }
}
pub struct LongValuesImpl3<R> {
  values: DirectPackedEnum<R>,
  gcd: i64,
  min_value: i64,
}
impl<R> LongValues for LongValuesImpl3<R>
where
  R: RandomAccessInput,
{
  fn get_mut(&mut self, index: usize) -> Result<i64> {
    Ok(
      self
        .gcd
        .wrapping_mul(self.values.get_mut(index)?)
        .wrapping_add(self.min_value),
    )
  }
}
pub struct LongValuesImpl4<R> {
  values: DirectPackedEnum<R>,
  min_value: i64,
}
impl<R> LongValues for LongValuesImpl4<R>
where
  R: RandomAccessInput,
{
  fn get_mut(&mut self, index: usize) -> Result<i64> {
    Ok(self.values.get_mut(index)?.wrapping_add(self.min_value))
  }
}

pub trait DenseBinaryDocValuesBase {
  fn binary_value(&self, doc: i32) -> Result<Cow<'_, [u8]>>;
}

pub struct DenseBinaryDocValuesBaseImpl<R> {
  bytes_slice: R,
  length: usize,
}
impl<R> DenseBinaryDocValuesBase for DenseBinaryDocValuesBaseImpl<R>
where
  R: RandomAccessInput,
{
  fn binary_value(&self, doc: i32) -> Result<Cow<'_, [u8]>> {
    self
      .bytes_slice
      .read_bytes(doc as usize * self.length, self.length)
  }
}
pub struct DenseBinaryDocValuesBaseImpl1<R> {
  bytes_slice: R,
  addresses: DirectMonotonicReader<R>,
}
impl<R> DenseBinaryDocValuesBase for DenseBinaryDocValuesBaseImpl1<R>
where
  R: RandomAccessInput,
{
  fn binary_value(&self, doc: i32) -> Result<Cow<'_, [u8]>> {
    let start_offset = self.addresses.get(doc as usize)?;
    let length = (self.addresses.get((doc + 1) as usize)? - start_offset) as usize;
    self.bytes_slice.read_bytes(start_offset as usize, length)
  }
}

pub trait SparseBinaryDocValuesBase<I>
where
  I: IndexInput,
{
  fn binary_value(
    &self,
    disi: &IndexedDISIImpl<I::IndexInput, I::RandomAccessSlice>,
  ) -> Result<Cow<'_, [u8]>>;
}
pub struct SparseBinaryDocValuesBaseImpl<R> {
  bytes_slice: R,
  length: usize,
}
impl<I> SparseBinaryDocValuesBase<I> for SparseBinaryDocValuesBaseImpl<I::RandomAccessSlice>
where
  I: IndexInput,
{
  fn binary_value(
    &self,
    disi: &IndexedDISIImpl<I::IndexInput, I::RandomAccessSlice>,
  ) -> Result<Cow<'_, [u8]>> {
    let length = self.length;
    let pos = disi.index_u() * length;
    self.bytes_slice.read_bytes(pos, length)
  }
}
pub struct SparseBinaryDocValuesBaseImpl1<R> {
  bytes_slice: R,
  addresses: DirectMonotonicReader<R>,
}
impl<I> SparseBinaryDocValuesBase<I> for SparseBinaryDocValuesBaseImpl1<I::RandomAccessSlice>
where
  I: IndexInput,
{
  fn binary_value(
    &self,
    disi: &IndexedDISIImpl<I::IndexInput, I::RandomAccessSlice>,
  ) -> Result<Cow<'_, [u8]>> {
    let index = disi.index() as usize;
    let start_offset = self.addresses.get(index)?;
    let length = (self.addresses.get(index + 1)? - start_offset) as usize;
    self.bytes_slice.read_bytes(start_offset as usize, length)
  }
}

pub struct DenseBaseSortedDocValues<R> {
  doc: i32,
  max_doc: i32,
  value: DirectPackedEnum<R>,
}
impl<R> DenseBaseSortedDocValues<R> {
  fn new(max_doc: i32, value: DirectPackedEnum<R>) -> Self {
    Self {
      doc: -1,
      max_doc,
      value,
    }
  }
}

impl<R> DocValuesIterator for DenseBaseSortedDocValues<R>
where
  R: RandomAccessInput,
{
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    self.doc = target;
    Ok(true)
  }
}

impl<R> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for DenseBaseSortedDocValues<R>
where
  R: RandomAccessInput,
{
}
impl<R> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for DenseBaseSortedDocValues<R>
where
  R: RandomAccessInput,
{
}

impl<R> DocIdSetIterator for DenseBaseSortedDocValues<R>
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
    } else {
      self.doc = target;
    }
    Ok(self.doc)
  }

  fn cost(&self) -> Result<i64> {
    Ok(self.max_doc as i64)
  }
}

impl<R> SortedDocValues for DenseBaseSortedDocValues<R>
where
  R: RandomAccessInput,
{
  type OrdValue<'a>
    = Cow<'a, BytesRef<Vec<u8>>>
  where
    Self: 'a;

  #[inline(always)]
  fn ord_value(&mut self) -> Result<i32> {
    Ok(self.value.get_mut(self.doc as usize)? as i32)
  }

  type TermsEnum<'a>
    = DummyTermsEnum
  where
    R: 'a;

  fn terms_enum(&mut self) -> Result<Self::TermsEnum<'_>> {
    Err(LuceneError::unsupported_operation(""))
  }
}

pub struct SparseBaseSortedDocValues<I>
where
  I: IndexInput,
{
  disi: IndexedDISIImpl<I::IndexInput, I::RandomAccessSlice>,
  value: DirectPackedEnum<I::RandomAccessSlice>,
}

impl<I> SparseBaseSortedDocValues<I>
where
  I: IndexInput,
{
  fn new(
    disi: IndexedDISIImpl<I::IndexInput, I::RandomAccessSlice>,
    value: DirectPackedEnum<I::RandomAccessSlice>,
  ) -> Self {
    Self { disi, value }
  }
}

impl<I> DocValuesIterator for SparseBaseSortedDocValues<I>
where
  I: IndexInput,
{
  #[inline(always)]
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    self.disi.advance_exact(target)
  }
}

impl<I> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for SparseBaseSortedDocValues<I>
where
  I: IndexInput,
{
}
impl<I> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for SparseBaseSortedDocValues<I>
where
  I: IndexInput,
{
}

impl<I> DocIdSetIterator for SparseBaseSortedDocValues<I>
where
  I: IndexInput,
{
  fn doc_id(&self) -> i32 {
    self.disi.doc_id()
  }

  #[inline(always)]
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

impl<I> SortedDocValues for SparseBaseSortedDocValues<I>
where
  I: IndexInput,
{
  type OrdValue<'a>
    = Cow<'a, BytesRef<Vec<u8>>>
  where
    Self: 'a;

  fn ord_value(&mut self) -> Result<i32> {
    Ok(self.value.get_mut(self.disi.index_u())? as i32)
  }

  type TermsEnum<'a>
    = DummyTermsEnum
  where
    I: 'a;

  fn terms_enum(&mut self) -> Result<Self::TermsEnum<'_>> {
    Err(LuceneError::unsupported_operation(""))
  }
}
pub struct BaseSortedDocValuesOrdinals<I>
where
  I: IndexInput,
{
  ords: Lucene90NumericDocValuesEnum<I>,
  constant_ord: Option<i32>,
}

impl<I> BaseSortedDocValuesOrdinals<I>
where
  I: IndexInput,
{
  fn new(ords: Lucene90NumericDocValuesEnum<I>, entry: &NumericEntry) -> Self {
    // Zero-bit numeric readers return min_value. Empty readers have no ordinal.
    let constant_ord = (entry.bits_per_value == 0 && entry.docs_with_field_offset != -2)
      .then_some(entry.min_value as i32);
    Self { ords, constant_ord }
  }
}

impl<I> DocValuesIterator for BaseSortedDocValuesOrdinals<I>
where
  I: IndexInput,
{
  #[inline(always)]
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    self.ords.advance_exact(target)
  }
}

impl<I> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for BaseSortedDocValuesOrdinals<I>
where
  I: IndexInput,
{
}
impl<I> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for BaseSortedDocValuesOrdinals<I>
where
  I: IndexInput,
{
}

impl<I> DocIdSetIterator for BaseSortedDocValuesOrdinals<I>
where
  I: IndexInput,
{
  fn doc_id(&self) -> i32 {
    self.ords.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.ords.next_doc()
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.ords.advance(target)
  }

  fn cost(&self) -> Result<i64> {
    self.ords.cost()
  }
}

impl<I> SortedDocValues for BaseSortedDocValuesOrdinals<I>
where
  I: IndexInput,
{
  type OrdValue<'a>
    = Cow<'a, BytesRef<Vec<u8>>>
  where
    Self: 'a;

  fn ord_value(&mut self) -> Result<i32> {
    if let Some(ord) = self.constant_ord {
      return Ok(ord);
    }
    Ok(self.ords.long_value()? as i32)
  }

  type TermsEnum<'a>
    = DummyTermsEnum
  where
    I: 'a;

  fn terms_enum(&mut self) -> Result<Self::TermsEnum<'_>> {
    Err(LuceneError::unsupported_operation(""))
  }
}

pub struct BaseSortedDocValues<I>
where
  I: IndexInput,
{
  terms_enum: TermsDict<I>,
  sub: BaseSortedDocValuesState<I>,
  data: Arc<I>,
  merging: bool,
}

enum BaseSortedDocValuesState<I>
where
  I: IndexInput,
{
  Sparse4 {
    disi: IndexedDISIImpl<I::IndexInput, I::RandomAccessSlice>,
    values: DirectPackedReader4<I::RandomAccessSlice>,
  },
  Dense12 {
    doc: i32,
    max_doc: i32,
    values: DirectPackedReader12<I::RandomAccessSlice>,
  },
  General(BaseSortedDocValuesEnum<I>),
}

impl<I> BaseSortedDocValues<I>
where
  I: IndexInput,
{
  fn new(
    entry: &SortedEntry,
    data: Arc<I>,
    sub: BaseSortedDocValuesEnum<I>,
    merging: bool,
  ) -> Result<Self> {
    let terms_enum = TermsDict::new(entry.terms_dict_entry.clone(), data.as_ref(), merging)?;
    let sub = match sub {
      BaseSortedDocValuesEnum::Sparse(SparseBaseSortedDocValues {
        disi,
        value: DirectPackedEnum::Direct4(values),
      }) => BaseSortedDocValuesState::Sparse4 { disi, values },
      BaseSortedDocValuesEnum::Dense(DenseBaseSortedDocValues {
        doc,
        max_doc,
        value: DirectPackedEnum::Direct12(values),
      }) => BaseSortedDocValuesState::Dense12 {
        doc,
        max_doc,
        values,
      },
      sub => BaseSortedDocValuesState::General(sub),
    };
    Ok(Self {
      terms_enum,
      sub,
      data,
      merging,
    })
  }
}

impl<I> DocValuesIterator for BaseSortedDocValues<I>
where
  I: IndexInput,
{
  #[inline(always)]
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    match &mut self.sub {
      BaseSortedDocValuesState::Sparse4 { disi, .. } => disi.advance_exact(target),
      BaseSortedDocValuesState::Dense12 { doc, .. } => {
        *doc = target;
        Ok(true)
      },
      BaseSortedDocValuesState::General(sub) => sub.advance_exact(target),
    }
  }
}

impl<I> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for BaseSortedDocValues<I>
where
  I: IndexInput,
{
}
impl<I> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess for BaseSortedDocValues<I> where
  I: IndexInput
{
}

impl<I> DocIdSetIterator for BaseSortedDocValues<I>
where
  I: IndexInput,
{
  fn doc_id(&self) -> i32 {
    match &self.sub {
      BaseSortedDocValuesState::Sparse4 { disi, .. } => disi.doc_id(),
      BaseSortedDocValuesState::Dense12 { doc, .. } => *doc,
      BaseSortedDocValuesState::General(sub) => sub.doc_id(),
    }
  }

  #[inline(always)]
  fn next_doc(&mut self) -> Result<i32> {
    match &mut self.sub {
      BaseSortedDocValuesState::Sparse4 { disi, .. } => disi.next_doc(),
      BaseSortedDocValuesState::Dense12 { doc, .. } => {
        let target = *doc + 1;
        self.advance(target)
      },
      BaseSortedDocValuesState::General(sub) => sub.next_doc(),
    }
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    match &mut self.sub {
      BaseSortedDocValuesState::Sparse4 { disi, .. } => disi.advance(target),
      BaseSortedDocValuesState::Dense12 { doc, max_doc, .. } => {
        *doc = if target >= *max_doc {
          NO_MORE_DOCS
        } else {
          target
        };
        Ok(*doc)
      },
      BaseSortedDocValuesState::General(sub) => sub.advance(target),
    }
  }

  fn cost(&self) -> Result<i64> {
    match &self.sub {
      BaseSortedDocValuesState::Sparse4 { disi, .. } => disi.cost(),
      BaseSortedDocValuesState::Dense12 { max_doc, .. } => Ok(*max_doc as i64),
      BaseSortedDocValuesState::General(sub) => sub.cost(),
    }
  }
}

impl<I> SortedDocValues for BaseSortedDocValues<I>
where
  I: IndexInput,
{
  type OrdValue<'a>
    = &'a BytesRef<Vec<u8>>
  where
    Self: 'a;

  #[inline(always)]
  fn ord_value(&mut self) -> Result<i32> {
    match &mut self.sub {
      BaseSortedDocValuesState::Sparse4 { disi, values } => Ok(values.get(disi.index_u())? as i32),
      BaseSortedDocValuesState::Dense12 { doc, values, .. } => {
        Ok(values.get(*doc as usize)? as i32)
      },
      BaseSortedDocValuesState::General(sub) => sub.ord_value(),
    }
  }

  fn lookup_ord(&mut self, ord: i32) -> Result<Self::OrdValue<'_>> {
    self.terms_enum.seek_exact_with_ord(ord as i64)?;
    self.terms_enum.term()
  }

  fn get_value_count(&self) -> Result<i32> {
    let v: i32 = self.terms_enum.entry.terms_dict_size.try_convert()?;
    Ok(v)
  }

  fn lookup_term<BS: ByteSource>(&mut self, key: &BytesRef<BS>) -> Result<i32> {
    match self.terms_enum.seek_ceil(key)? {
      SeekStatus::Found => {
        let v = self.terms_enum.ord()?.try_convert()?;
        Ok(v)
      },
      SeekStatus::NotFound | SeekStatus::End => {
        let v = (-1 - self.terms_enum.ord()?).try_convert()?;
        Ok(v)
      },
    }
  }
  type TermsEnum<'a>
    = TermsDict<I, &'a TermsDictEntry>
  where
    I: 'a;

  fn terms_enum(&mut self) -> Result<Self::TermsEnum<'_>> {
    TermsDict::new(
      self.terms_enum.entry.as_ref(),
      self.data.as_ref(),
      self.merging,
    )
  }
}
pub struct DenseBaseSortedSetDocValues<R> {
  max_doc: i32,
  doc: i32,
  curr: i64,
  count: i32,
  value: DirectPackedEnum<R>,
  addresses: DirectMonotonicReader<R>,
}
impl<R> DenseBaseSortedSetDocValues<R> {
  fn new(max_doc: i32, value: DirectPackedEnum<R>, addresses: DirectMonotonicReader<R>) -> Self {
    Self {
      max_doc,
      doc: -1,
      curr: 0,
      count: 0,
      value,
      addresses,
    }
  }
}

impl<R> DocValuesIterator for DenseBaseSortedSetDocValues<R>
where
  R: RandomAccessInput,
{
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    let end = self
      .addresses
      .get_adjacent(target as usize, &mut self.curr)?;
    self.count = (end - self.curr) as i32;
    self.doc = target;
    Ok(true)
  }
}

impl<R> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for DenseBaseSortedSetDocValues<R>
where
  R: RandomAccessInput,
{
}
impl<R> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for DenseBaseSortedSetDocValues<R>
where
  R: RandomAccessInput,
{
}

impl<R> DocIdSetIterator for DenseBaseSortedSetDocValues<R>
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
      return Ok(NO_MORE_DOCS);
    }
    let end = self
      .addresses
      .get_adjacent(target as usize, &mut self.curr)?;
    self.count = (end - self.curr) as i32;
    self.doc = target;

    Ok(self.doc)
  }

  fn cost(&self) -> Result<i64> {
    Ok(self.max_doc as i64)
  }
}

impl<R> SortedSetDocValues for DenseBaseSortedSetDocValues<R>
where
  R: RandomAccessInput,
{
  type OrdValue<'a>
    = &'a BytesRef<Vec<u8>>
  where
    Self: 'a;

  fn next_ord(&mut self) -> Result<i64> {
    let ord = self.value.get(self.curr as usize)?;
    self.curr += 1;
    Ok(ord)
  }

  fn doc_value_count(&mut self) -> Result<i32> {
    Ok(self.count)
  }

  type TermsEnum<'a>
    = DummyTermsEnum
  where
    R: 'a;

  fn terms_enum(&mut self) -> Result<Self::TermsEnum<'_>> {
    Err(LuceneError::unsupported_operation(""))
  }

  type SortedDocValues = DummySortedDocValues;
}

pub struct SparseBaseSortedSetDocValues<I>
where
  I: IndexInput,
{
  disi: IndexedDISIImpl<I::IndexInput, I::RandomAccessSlice>,
  set: bool,
  curr: i64,
  count: i32,
  value: DirectPackedEnum<I::RandomAccessSlice>,
  addresses: DirectMonotonicReader<I::RandomAccessSlice>,
}

impl<I> SparseBaseSortedSetDocValues<I>
where
  I: IndexInput,
{
  fn new(
    disi: IndexedDISIImpl<I::IndexInput, I::RandomAccessSlice>,
    value: DirectPackedEnum<I::RandomAccessSlice>,
    addresses: DirectMonotonicReader<I::RandomAccessSlice>,
  ) -> Self {
    Self {
      disi,
      set: false,
      curr: 0,
      count: 0,
      value,
      addresses,
    }
  }
  fn set(&mut self) -> Result<()> {
    if !self.set {
      let index = self.disi.index_u();
      let end = self.addresses.get_adjacent(index, &mut self.curr)?;
      self.count = (end - self.curr) as i32;
      self.set = true;
    }
    Ok(())
  }
}

impl<I> DocValuesIterator for SparseBaseSortedSetDocValues<I>
where
  I: IndexInput,
{
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    self.set = false;
    self.disi.advance_exact(target)
  }
}

impl<I> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for SparseBaseSortedSetDocValues<I>
where
  I: IndexInput,
{
}
impl<I> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for SparseBaseSortedSetDocValues<I>
where
  I: IndexInput,
{
}

impl<I> DocIdSetIterator for SparseBaseSortedSetDocValues<I>
where
  I: IndexInput,
{
  fn doc_id(&self) -> i32 {
    self.disi.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.set = false;
    self.disi.next_doc()
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.set = false;
    self.disi.advance(target)
  }

  fn cost(&self) -> Result<i64> {
    self.disi.cost()
  }
}

impl<I> SortedSetDocValues for SparseBaseSortedSetDocValues<I>
where
  I: IndexInput,
{
  type OrdValue<'a>
    = &'a BytesRef<Vec<u8>>
  where
    Self: 'a;

  fn next_ord(&mut self) -> Result<i64> {
    self.set()?;
    let ord = self.value.get(self.curr as usize)?;
    self.curr += 1;
    Ok(ord)
  }

  fn doc_value_count(&mut self) -> Result<i32> {
    self.set()?;
    Ok(self.count)
  }

  type TermsEnum<'a>
    = DummyTermsEnum
  where
    I: 'a;

  fn terms_enum(&mut self) -> Result<Self::TermsEnum<'_>> {
    Err(LuceneError::unsupported_operation(""))
  }

  type SortedDocValues = DummySortedDocValues;
}

pub struct BaseSortedSetDocValuesOrdinals<I>
where
  I: IndexInput,
{
  ords: Lucene90SortedNumericDocValuesEnum<I>,
}

impl<I> BaseSortedSetDocValuesOrdinals<I>
where
  I: IndexInput,
{
  fn new(ords: Lucene90SortedNumericDocValuesEnum<I>) -> Self {
    Self { ords }
  }
}

impl<I> DocValuesIterator for BaseSortedSetDocValuesOrdinals<I>
where
  I: IndexInput,
{
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    self.ords.advance_exact(target)
  }
}

impl<I> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for BaseSortedSetDocValuesOrdinals<I>
where
  I: IndexInput,
{
}
impl<I> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for BaseSortedSetDocValuesOrdinals<I>
where
  I: IndexInput,
{
}

impl<I> DocIdSetIterator for BaseSortedSetDocValuesOrdinals<I>
where
  I: IndexInput,
{
  fn doc_id(&self) -> i32 {
    self.ords.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.ords.next_doc()
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.ords.advance(target)
  }

  fn cost(&self) -> Result<i64> {
    self.ords.cost()
  }
}

impl<I> SortedSetDocValues for BaseSortedSetDocValuesOrdinals<I>
where
  I: IndexInput,
{
  type OrdValue<'a>
    = &'a BytesRef<Vec<u8>>
  where
    Self: 'a;

  fn next_ord(&mut self) -> Result<i64> {
    self.ords.next_value()
  }

  fn doc_value_count(&mut self) -> Result<i32> {
    self.ords.doc_value_count()
  }
  type TermsEnum<'a>
    = DummyTermsEnum
  where
    I: 'a;

  fn terms_enum(&mut self) -> Result<Self::TermsEnum<'_>> {
    Err(LuceneError::unsupported_operation(""))
  }

  type SortedDocValues = DummySortedDocValues;
}

pub struct BaseSortedSetDocValues<I>
where
  I: IndexInput,
{
  terms_enum: TermsDict<I>,
  sub: BaseSortedSetDocValuesEnum<I>,
  data: Arc<I>,
  merging: bool,
}

impl<I> BaseSortedSetDocValues<I>
where
  I: IndexInput,
{
  fn new(
    entry: &SortedSetEntry,
    data: Arc<I>,
    sub: BaseSortedSetDocValuesEnum<I>,
    merging: bool,
  ) -> Result<Self> {
    let terms_dict_entry = entry
      .terms_dict_entry
      .as_ref()
      .ok_or_else(|| LuceneError::illegal_state("TermsDictEntry's terms_dict_entry is None"))?
      .clone();
    let terms_enum = TermsDict::new(terms_dict_entry, data.as_ref(), merging)?;
    Ok(Self {
      terms_enum,
      sub,
      data,
      merging,
    })
  }
}

impl<I> DocValuesIterator for BaseSortedSetDocValues<I>
where
  I: IndexInput,
{
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    self.sub.advance_exact(target)
  }
}

impl<I> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for BaseSortedSetDocValues<I>
where
  I: IndexInput,
{
}
impl<I> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess for BaseSortedSetDocValues<I> where
  I: IndexInput
{
}

impl<I> DocIdSetIterator for BaseSortedSetDocValues<I>
where
  I: IndexInput,
{
  fn doc_id(&self) -> i32 {
    self.sub.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.sub.next_doc()
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.sub.advance(target)
  }

  fn cost(&self) -> Result<i64> {
    self.sub.cost()
  }
}

impl<I> SortedSetDocValues for BaseSortedSetDocValues<I>
where
  I: IndexInput,
{
  type OrdValue<'a>
    = &'a BytesRef<Vec<u8>>
  where
    Self: 'a;

  #[inline(always)]
  fn next_ord(&mut self) -> Result<i64> {
    self.sub.next_ord()
  }

  fn doc_value_count(&mut self) -> Result<i32> {
    self.sub.doc_value_count()
  }

  fn lookup_ord(&mut self, ord: i64) -> Result<Self::OrdValue<'_>> {
    self.terms_enum.seek_exact_with_ord(ord)?;
    self.terms_enum.term()
  }

  fn get_value_count(&self) -> Result<i64> {
    Ok(self.terms_enum.entry.terms_dict_size)
  }

  fn lookup_term<BS: ByteSource>(&mut self, key: &BytesRef<BS>) -> Result<i64> {
    match self.terms_enum.seek_ceil(key)? {
      SeekStatus::Found => Ok(self.terms_enum.ord()?),
      SeekStatus::NotFound | SeekStatus::End => {
        let ord = self.terms_enum.ord()?;
        Ok(-1 - ord)
      },
    }
  }

  type TermsEnum<'a>
    = TermsDict<I, &'a TermsDictEntry>
  where
    I: 'a;

  fn terms_enum(&mut self) -> Result<Self::TermsEnum<'_>> {
    let terms_dict_entry = self.terms_enum.entry.as_ref();
    TermsDict::new(terms_dict_entry, self.data.as_ref(), self.merging)
  }

  type SortedDocValues = DummySortedDocValues;
}

pub struct TermsDict<I, E = Arc<TermsDictEntry>>
where
  I: IndexInput,
{
  entry: E,
  block_addresses: DirectMonotonicReader<I::RandomAccessSlice>,
  bytes: I::IndexInput,
  block_mask: u64,
  index_addresses: DirectMonotonicReader<I::RandomAccessSlice>,
  index_bytes: I::RandomAccessSlice,
  term: BytesRef<Vec<u8>>,
  ord: i64,
  block_input: ByteArrayDataInput<Vec<u8>>,
  block_buffer_capacity: usize,
  block_buffer_offset: usize,
  block_buffer_length: usize,
  current_compressed_block_start: Option<usize>,
  current_compressed_block_end: Option<usize>,
}

impl<I, E> TermsDict<I, E>
where
  I: IndexInput,
  E: std::ops::Deref<Target = TermsDictEntry>,
{
  const LZ4_DECOMPRESSOR_PADDING: i32 = 7;

  pub fn new(entry: E, data: &I, merging: bool) -> Result<Self> {
    let addresses_slice =
      data.random_access_slice(entry.terms_addresses_offset, entry.terms_addresses_length)?;

    let Some(ref meta) = entry.terms_addresses_meta else {
      return Err(LuceneError::illegal_state(
        "TermsDictEntry's terms_addresses_meta is None",
      ));
    };

    let block_addresses =
      DirectMonotonicReader::get_instance_with_merging(meta, addresses_slice, merging)?;

    let bytes = data.slice("terms", entry.terms_data_offset, entry.terms_data_length)?;

    let block_mask = (1u64 << Lucene90DocValuesFormat::TERMS_DICT_BLOCK_LZ4_SHIFT) - 1;

    let index_addresses_slice = data.random_access_slice(
      entry.terms_index_addresses_offset,
      entry.terms_index_addresses_length,
    )?;

    let Some(ref meta) = entry.terms_index_addresses_meta else {
      return Err(LuceneError::illegal_state(
        "TermsDictEntry's terms_index_addresses_meta is None",
      ));
    };

    let index_addresses =
      DirectMonotonicReader::get_instance_with_merging(meta, index_addresses_slice, merging)?;

    let index_bytes =
      data.random_access_slice(entry.terms_index_offset, entry.terms_index_length)?;

    let term = BytesRef::with_capacity(entry.max_term_length as usize)?;
    // Reserve space for the uncompressed first term, the largest
    // decoded tail and seven padding bytes for the LZ4 decoder.
    let buffer_size =
      (entry.max_block_length + entry.max_term_length + Self::LZ4_DECOMPRESSOR_PADDING) as usize;

    let block_input = ByteArrayDataInput::with_bytes(Vec::new());

    let sub = Self {
      entry,
      block_addresses,
      bytes,
      block_mask,
      index_addresses,
      index_bytes,
      term,
      ord: -1,
      block_input,
      block_buffer_capacity: buffer_size,
      block_buffer_offset: 0,
      block_buffer_length: buffer_size,
      current_compressed_block_start: None,
      current_compressed_block_end: None,
    };
    Ok(sub)
  }

  fn get_term_from_index(&mut self, index: usize) -> Result<&BytesRef<Vec<u8>>> {
    debug_assert!(
      index <= ((self.entry.terms_dict_size - 1) as usize >> self.entry.terms_dict_index_shift),
      "index {index} out of range"
    );

    let start = self.index_addresses.get_mut(index)? as usize;
    let end = self.index_addresses.get_mut(index + 1)? as usize;
    let len = end - start;
    self.term.length = len;

    self.term.bytes.access_mut(|bytes| {
      bytes[..len].copy_from_slice(&self.index_bytes.read_bytes(start, len)?);
      // Help the compiler infer types.
      Ok::<(), LuceneError>(())
    })?;

    Ok(&self.term)
  }
  fn seek_terms_index<BS: ByteSource>(&mut self, text: &BytesRef<BS>) -> Result<i64> {
    let mut lo: i64 = 0;
    let mut hi: i64 = (self.entry.terms_dict_size - 1) >> self.entry.terms_dict_index_shift;

    while lo <= hi {
      let mid = (lo + hi) >> 1;
      let term = self.get_term_from_index(mid as usize)?;
      let cmp = term.compare_to(text).to_int();
      if cmp <= 0 {
        lo = mid + 1;
      } else {
        hi = mid - 1;
      }
    }

    debug_assert!(
      hi < 0
        || self
          .get_term_from_index(hi as usize)?
          .compare_to(text)
          .to_int()
          <= 0,
      "hi check failed"
    );
    debug_assert!(
      hi == ((self.entry.terms_dict_size - 1) >> self.entry.terms_dict_index_shift)
        || self
          .get_term_from_index((hi + 1) as usize)?
          .compare_to(text)
          .to_int()
          > 0,
      "hi+1 check failed"
    );
    // return -1 iff empty term dict
    debug_assert!(
      (hi < 0) ^ (self.entry.terms_dict_size > 0),
      "empty term dict assertion failed"
    );
    Ok(hi)
  }
  fn get_first_term_from_block(&mut self, block: usize) -> Result<&BytesRef<Vec<u8>>> {
    debug_assert!(
      block
        <= (((self.entry.terms_dict_size - 1) as usize)
          >> Lucene90DocValuesFormat::TERMS_DICT_BLOCK_LZ4_SHIFT)
    );

    let block_address = self.block_addresses.get_mut(block)?;
    self.bytes.seek(block_address as usize)?;

    let len = self.bytes.read_vint()?.try_convert()?;
    self.term.length = len;
    self.term.bytes.access_mut(|bytes| {
      self.bytes.read_bytes(bytes, 0, len)?;
      // Help the compiler infer types.
      Ok::<(), LuceneError>(())
    })?;

    Ok(&self.term)
  }
  fn seek_block<BS: ByteSource>(&mut self, text: &BytesRef<BS>) -> Result<i64> {
    let index = self.seek_terms_index(text)?;

    if index == -1 {
      // Empty term dictionary
      self.ord = 0;
      return Ok(-2);
    }

    let ord_lo = index << self.entry.terms_dict_index_shift;
    let ord_hi = std::cmp::min(
      self.entry.terms_dict_size,
      ord_lo + (1 << self.entry.terms_dict_index_shift),
    ) - 1;

    let mut block_lo =
      (ord_lo as u64 >> Lucene90DocValuesFormat::TERMS_DICT_BLOCK_LZ4_SHIFT) as i64;
    let mut block_hi =
      (ord_hi as u64 >> Lucene90DocValuesFormat::TERMS_DICT_BLOCK_LZ4_SHIFT) as i64;

    while block_lo <= block_hi {
      let block_mid = ((block_lo + block_hi) as u64 >> 1) as i64;
      let term = self.get_first_term_from_block(block_mid as usize)?;
      let cmp = term.compare_to(text).to_int();
      if cmp <= 0 {
        block_lo = block_mid + 1;
      } else {
        block_hi = block_mid - 1;
      }
    }

    debug_assert!(
      block_hi < 0
        || self
          .get_first_term_from_block(block_hi as usize)?
          .compare_to(text)
          .to_int()
          <= 0
    );
    debug_assert!(
      block_hi
        == ((self.entry.terms_dict_size - 1) as u64
          >> Lucene90DocValuesFormat::TERMS_DICT_BLOCK_LZ4_SHIFT) as i64
        || self
          .get_first_term_from_block((block_hi + 1) as usize)?
          .compare_to(text)
          .to_int()
          > 0
    );
    // read the block only if term dict is not empty
    debug_assert!(self.entry.terms_dict_size > 0);
    // Select the last block whose first term is at most the target.
    // Before the first term, position at block zero but return -1 so
    // seek_ceil can report a miss with the first term already loaded.
    let block = std::cmp::max(block_hi, 0);
    let block_address = self.block_addresses.get_mut(block as usize)?;
    self.ord = block << Lucene90DocValuesFormat::TERMS_DICT_BLOCK_LZ4_SHIFT;
    self.bytes.seek(block_address as usize)?;
    self.decompress_block()?;

    Ok(block_hi)
  }
  fn decompress_block(&mut self) -> Result<()> {
    // The binary search probes only uncompressed first terms. Now
    // read the selected first term and prepare its tail for iteration.
    self.term.length = self.bytes.read_vint()? as usize;
    self.term.bytes.access_mut(|bytes| {
      self.bytes.read_bytes(bytes, 0, self.term.length)?;
      // Help the compiler infer types.
      Ok::<(), LuceneError>(())
    })?;
    let offset = self.bytes.get_file_pointer()?;
    if offset + 1 < self.entry.terms_data_length {
      // Avoid decompressing again if reading the same block
      if self.current_compressed_block_start != Some(offset) {
        let block_buffer_offset = self.term.length;
        let block_buffer_len = self.bytes.read_vint()?;

        self.block_buffer_offset = block_buffer_offset;
        self.block_buffer_length = block_buffer_len as usize;
        // Copy the first term into the buffer as the LZ4 dictionary
        // and decompress the remaining entries immediately after it.
        if self.block_input.bytes.is_empty() {
          self.block_input.bytes.resize(self.block_buffer_capacity, 0);
        }
        self.block_input.bytes.access_mut(|buffer_bytes| {
          self.term.bytes.access(|term_bytes| {
            let copy_source = &term_bytes[..block_buffer_offset];
            buffer_bytes[..copy_source.len()].copy_from_slice(copy_source);
          })
        });
        self.block_input.bytes.access_mut(|buffer_bytes| {
          LZ4::decompress(
            &mut self.bytes,
            block_buffer_len,
            buffer_bytes,
            block_buffer_offset as i32,
          )?;
          // Help the compiler infer types.
          Ok::<(), LuceneError>(())
        })?;

        self.current_compressed_block_start = Some(offset);
        self.current_compressed_block_end = Some(self.bytes.get_file_pointer()?);
      } else {
        // Seek to block end if already decompressed
        self
          .bytes
          .seek(self.current_compressed_block_end.ok_or_else(|| {
            LuceneError::illegal_argument("current_compressed_block_end not initialized yet")
          })?)?;
      }

      // Start the suffix reader past the first term, which is already in self.term.
      self
        .block_input
        .reset_meta(self.block_buffer_offset, self.block_buffer_length);
    }

    Ok(())
  }
}

impl<I, E> BytesRefIterator for TermsDict<I, E>
where
  I: IndexInput,
  E: std::ops::Deref<Target = TermsDictEntry>,
{
  type Value<'a>
    = &'a BytesRef<Vec<u8>>
  where
    Self: 'a;

  fn next(&mut self) -> Result<Option<Self::Value<'_>>> {
    self.ord += 1;
    if self.ord >= self.entry.terms_dict_size {
      return Ok(None);
    }

    if (self.ord & self.block_mask as i64) == 0 {
      self.decompress_block()?;
    } else {
      let input = &mut self.block_input;
      let token = input.read_byte()? as i32;
      let mut prefix_length = token & 0x0F;
      let mut suffix_length = 1 + (token >> 4);

      if prefix_length == 15 {
        prefix_length += input.read_vint()?;
      }
      if suffix_length == 16 {
        suffix_length += input.read_vint()?;
      }

      self.term.length = (prefix_length + suffix_length) as usize;
      self.term.bytes.access_mut(|bytes| {
        input.read_bytes(bytes, prefix_length as usize, suffix_length as usize)?;
        // Help the compiler infer types.
        Ok::<(), LuceneError>(())
      })?;
    }
    Ok(Some(&self.term))
  }
}

impl<I, E> TermsEnum for TermsDict<I, E>
where
  I: IndexInput,
  E: std::ops::Deref<Target = TermsDictEntry>,
{
  type AttributeSource<'a>
    = &'a DummyAttributeSource
  where
    Self: 'a;
  type AttributeSourceMut<'a>
    = &'a mut DummyAttributeSource
  where
    Self: 'a;

  fn attributes(&self) -> Result<Self::AttributeSource<'_>> {
    Err(LuceneError::unsupported_operation(""))
  }

  fn attributes_mut(&mut self) -> Result<Self::AttributeSourceMut<'_>> {
    Err(LuceneError::unsupported_operation(""))
  }

  fn seek_exact<BS: ByteSource>(&mut self, term: &BytesRef<BS>) -> Result<bool> {
    Ok(self.seek_ceil(term)? == SeekStatus::Found)
  }

  type PreparedSeek<BS: ByteSource> = crate::core::index::terms_enum::SeekExact;

  fn prepare_seek_exact<BS: ByteSource>(
    &mut self,
    _text: &BytesRef<BS>,
  ) -> Result<Option<Self::PreparedSeek<BS>>> {
    Ok(Some(crate::core::index::terms_enum::SeekExact))
  }

  fn seek_ceil<BS: ByteSource>(&mut self, text: &BytesRef<BS>) -> Result<SeekStatus> {
    let block = self.seek_block(text)?;
    if block == -2 {
      // empty terms dict
      debug_assert!(self.entry.terms_dict_size == 0);
      return Ok(SeekStatus::End);
    } else if block == -1 {
      // before the first term
      return Ok(SeekStatus::NotFound);
    }

    loop {
      let cmp = self.term.compare_to(text).to_int();
      if cmp == 0 {
        return Ok(SeekStatus::Found);
      } else if cmp > 0 {
        return Ok(SeekStatus::NotFound);
      }

      if self.next()?.is_none() {
        return Ok(SeekStatus::End);
      }
    }
  }

  fn seek_exact_with_ord(&mut self, ord: i64) -> Result<()> {
    if ord < 0 || ord >= self.entry.terms_dict_size {
      return Err(LuceneError::illegal_state(format!(
        "Invalid ordinal {} (max {})",
        ord, self.entry.terms_dict_size
      )));
    }

    // Signed shift since ord is -1 when unpositioned
    let current_block_index = self.ord >> Lucene90DocValuesFormat::TERMS_DICT_BLOCK_LZ4_SHIFT;
    let block_index = ord >> Lucene90DocValuesFormat::TERMS_DICT_BLOCK_LZ4_SHIFT;

    if ord < self.ord || block_index != current_block_index {
      // The looked up ord is before the current ord or belongs to a
      // different block, seek again
      let block_address = self.block_addresses.get_mut(block_index as usize)?;
      self.bytes.seek(block_address as usize)?;
      self.ord = (block_index << Lucene90DocValuesFormat::TERMS_DICT_BLOCK_LZ4_SHIFT) - 1;
    }
    // Scan forward to the desired ordinal
    while self.ord < ord {
      self.next()?;
    }
    Ok(())
  }

  fn seek_exact_with_state<BS: ByteSource>(
    &mut self,
    term: &BytesRef<BS>,
    _state: &TermStateEnum,
  ) -> Result<()> {
    if !self.seek_exact(term)? {
      return Err(LuceneError::illegal_state(format!(
        "term {} does not exist",
        term
      )));
    }
    Ok(())
  }

  fn term(&self) -> Result<Self::Value<'_>> {
    Ok(&self.term)
  }

  fn ord(&self) -> Result<i64> {
    Ok(self.ord)
  }

  fn doc_freq(&mut self) -> Result<i32> {
    Err(LuceneError::unsupported_operation(""))
  }

  fn total_term_freq(&mut self) -> Result<i64> {
    Ok(-1)
  }

  type PostingsEnum = DummyPostingsEnum;

  fn postings_with_flags(
    &mut self,
    _reuse: Option<Self::PostingsEnum>,
    _flags: i32,
  ) -> Result<Self::PostingsEnum> {
    Err(LuceneError::unsupported_operation(""))
  }

  type ImpactsEnum = DummyImpactsEnum;

  fn impacts(&mut self, _flags: i32) -> Result<Self::ImpactsEnum> {
    Err(LuceneError::unsupported_operation(""))
  }

  fn term_state(&mut self) -> Result<TermStateEnum> {
    Ok(BaseTermsEnumTermStateImpl.into())
  }
}

pub struct DenseSortedNumericDocValues<R> {
  max_doc: i32,
  start: i64,
  end: i64,
  doc: i32,
  count: i32,
  values: LongValuesEnums<R>,
  addresses: DirectMonotonicReader<R>,
}
impl<R> DenseSortedNumericDocValues<R> {
  fn new(max_doc: i32, values: LongValuesEnums<R>, addresses: DirectMonotonicReader<R>) -> Self {
    Self {
      max_doc,
      start: 0,
      end: 0,
      doc: -1,
      count: 0,
      values,
      addresses,
    }
  }
}

impl<R> DocValuesIterator for DenseSortedNumericDocValues<R>
where
  R: RandomAccessInput,
{
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    let target_index = target as usize;
    self.start = self.addresses.get_mut(target_index)?;
    self.end = self.addresses.get_mut(target_index + 1)?;
    self.count = (self.end - self.start) as i32;
    self.doc = target;
    Ok(true)
  }
}

impl<R> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for DenseSortedNumericDocValues<R>
where
  R: RandomAccessInput,
{
}
impl<R> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for DenseSortedNumericDocValues<R>
where
  R: RandomAccessInput,
{
}

impl<R> DocIdSetIterator for DenseSortedNumericDocValues<R>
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
      return Ok(NO_MORE_DOCS);
    }

    self.start = self.addresses.get_mut(target as usize)?;
    self.end = self.addresses.get_mut((target + 1) as usize)?;
    self.count = (self.end - self.start) as i32;
    self.doc = target;

    Ok(self.doc)
  }

  fn cost(&self) -> Result<i64> {
    Ok(self.max_doc as i64)
  }
}

impl<R> SortedNumericDocValues for DenseSortedNumericDocValues<R>
where
  R: RandomAccessInput,
{
  fn next_value(&mut self) -> Result<i64> {
    let value = self.values.get_mut(self.start as usize)?;
    self.start += 1;
    Ok(value)
  }

  fn doc_value_count(&mut self) -> Result<i32> {
    Ok(self.count)
  }
  type NumericDocValues = DummyNumericDocValues;
}
pub struct SpareSortedNumericDocValues<I>
where
  I: IndexInput,
{
  disi: Box<IndexedDISIImpl<I::IndexInput, I::RandomAccessSlice>>,
  values: LongValuesEnums<I::RandomAccessSlice>,
  addresses: DirectMonotonicReader<I::RandomAccessSlice>,
  set: bool,
  start: i64,
  end: i64,
  count: i32,
}
impl<I> SpareSortedNumericDocValues<I>
where
  I: IndexInput,
{
  pub fn new(
    disi: IndexedDISIImpl<I::IndexInput, I::RandomAccessSlice>,
    values: LongValuesEnums<I::RandomAccessSlice>,
    addresses: DirectMonotonicReader<I::RandomAccessSlice>,
  ) -> Self {
    Self {
      disi: Box::new(disi),
      values,
      addresses,
      set: false,
      start: 0,
      end: 0,
      count: 0,
    }
  }

  fn set(&mut self) -> Result<()> {
    if !self.set {
      let index = self.disi.index_u();
      self.start = self.addresses.get_mut(index)?;
      self.end = self.addresses.get_mut((index) + 1)?;
      self.count = (self.end - self.start) as i32;
      self.set = true;
    }
    Ok(())
  }
}
impl<I> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for SpareSortedNumericDocValues<I>
where
  I: IndexInput,
{
}
impl<I> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for SpareSortedNumericDocValues<I>
where
  I: IndexInput,
{
}

impl<I> DocIdSetIterator for SpareSortedNumericDocValues<I>
where
  I: IndexInput,
{
  fn doc_id(&self) -> i32 {
    self.disi.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.set = false;
    self.disi.next_doc()
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.set = false;
    self.disi.advance(target)
  }

  fn cost(&self) -> Result<i64> {
    self.disi.cost()
  }
}

impl<I> DocValuesIterator for SpareSortedNumericDocValues<I>
where
  I: IndexInput,
{
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    self.set = false;
    self.disi.advance_exact(target)
  }
}
impl<I> SortedNumericDocValues for SpareSortedNumericDocValues<I>
where
  I: IndexInput,
{
  fn next_value(&mut self) -> Result<i64> {
    self.set()?;
    let value = self.values.get_mut(self.start as usize)?;
    self.start += 1;
    Ok(value)
  }

  fn doc_value_count(&mut self) -> Result<i32> {
    self.set()?;
    Ok(self.count)
  }

  type NumericDocValues = DummyNumericDocValues;
}

// 1. NumericDocValues
macro_rules! numeric_doc_values_cursors {
  ($i:ident; $($variant:ident($cursor:ty)),+ $(,)?) => {
    pub enum Lucene90NumericDocValuesEnum<$i: IndexInput> {
      $($variant($cursor)),+
    }

    impl<$i: IndexInput> DocValuesIterator for Lucene90NumericDocValuesEnum<$i> {
      #[inline(always)]
      fn advance_exact(&mut self, target: i32) -> Result<bool> {
        match self { $(Self::$variant(values) => values.advance_exact(target)),+ }
      }
    }

    impl<$i: IndexInput> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
      for Lucene90NumericDocValuesEnum<$i>
    {
    }
    impl<$i: IndexInput> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
      for Lucene90NumericDocValuesEnum<$i>
    {
    }

    impl<$i: IndexInput> DocIdSetIterator for Lucene90NumericDocValuesEnum<$i> {
      #[inline]
      fn doc_id(&self) -> i32 {
        match self { $(Self::$variant(values) => values.doc_id()),+ }
      }

      #[inline]
      fn next_doc(&mut self) -> Result<i32> {
        match self { $(Self::$variant(values) => values.next_doc()),+ }
      }

      #[inline]
      fn advance(&mut self, target: i32) -> Result<i32> {
        match self { $(Self::$variant(values) => values.advance(target)),+ }
      }

      #[inline]
      fn slow_advance(&mut self, target: i32) -> Result<i32> {
        match self { $(Self::$variant(values) => values.slow_advance(target)),+ }
      }

      #[inline]
      fn cost(&self) -> Result<i64> {
        match self { $(Self::$variant(values) => values.cost()),+ }
      }
    }

    impl<$i: IndexInput> NumericDocValues for Lucene90NumericDocValuesEnum<$i> {
      #[inline(always)]
      fn long_value(&mut self) -> Result<i64> {
        match self { $(Self::$variant(values) => values.long_value()),+ }
      }

      fn visit<V: NumericDocValuesVisitor>(&mut self, visitor: V) -> V::Output {
        match self { $(Self::$variant(values) => values.visit(visitor)),+ }
      }
    }
  };
}

numeric_doc_values_cursors! {
  I;
  A(DenseNumericDocValues<I::RandomAccessSlice>),
  B(SparseNumericDocValues<I>),
  C(EmptyNumeric),
}

// 2.SortedNumericDocValues
pub enum Lucene90SortedNumericDocValuesEnum<I>
where
  I: IndexInput,
{
  A(DenseSortedNumericDocValues<I::RandomAccessSlice>),
  B(SpareSortedNumericDocValues<I>),
  C(SingletonSortedNumericDocValues<Lucene90NumericDocValuesEnum<I>>),
}

impl<I> DocValuesIterator for Lucene90SortedNumericDocValuesEnum<I>
where
  I: IndexInput,
{
  #[inline]
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    match self {
      Self::A(values) => values.advance_exact(target),
      Self::B(values) => values.advance_exact(target),
      Self::C(values) => values.advance_exact(target),
    }
  }
}

impl<I> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for Lucene90SortedNumericDocValuesEnum<I>
where
  I: IndexInput,
{
}
impl<I> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for Lucene90SortedNumericDocValuesEnum<I>
where
  I: IndexInput,
{
}

impl<I> DocIdSetIterator for Lucene90SortedNumericDocValuesEnum<I>
where
  I: IndexInput,
{
  #[inline]
  fn doc_id(&self) -> i32 {
    match self {
      Self::A(values) => values.doc_id(),
      Self::B(values) => values.doc_id(),
      Self::C(values) => values.doc_id(),
    }
  }

  #[inline]
  fn next_doc(&mut self) -> Result<i32> {
    match self {
      Self::A(values) => values.next_doc(),
      Self::B(values) => values.next_doc(),
      Self::C(values) => values.next_doc(),
    }
  }

  #[inline]
  fn advance(&mut self, target: i32) -> Result<i32> {
    match self {
      Self::A(values) => values.advance(target),
      Self::B(values) => values.advance(target),
      Self::C(values) => values.advance(target),
    }
  }

  #[inline]
  fn slow_advance(&mut self, target: i32) -> Result<i32> {
    match self {
      Self::A(values) => values.slow_advance(target),
      Self::B(values) => values.slow_advance(target),
      Self::C(values) => values.slow_advance(target),
    }
  }

  #[inline]
  fn cost(&self) -> Result<i64> {
    match self {
      Self::A(values) => values.cost(),
      Self::B(values) => values.cost(),
      Self::C(values) => values.cost(),
    }
  }
}

impl<I> SortedNumericDocValues for Lucene90SortedNumericDocValuesEnum<I>
where
  I: IndexInput,
{
  #[inline]
  fn next_value(&mut self) -> Result<i64> {
    match self {
      Self::A(values) => values.next_value(),
      Self::B(values) => values.next_value(),
      Self::C(values) => values.next_value(),
    }
  }

  #[inline]
  fn doc_value_count(&mut self) -> Result<i32> {
    match self {
      Self::A(values) => values.doc_value_count(),
      Self::B(values) => values.doc_value_count(),
      Self::C(values) => values.doc_value_count(),
    }
  }

  #[inline]
  fn is_single_valued(&self) -> bool {
    match self {
      Self::A(values) => values.is_single_valued(),
      Self::B(values) => values.is_single_valued(),
      Self::C(values) => values.is_single_valued(),
    }
  }

  type NumericDocValues = Lucene90NumericDocValuesEnum<I>;

  #[inline]
  fn get_numeric_doc_values(&mut self) -> Result<Self::NumericDocValues> {
    match self {
      Self::A(_) | Self::B(_) => Err(LuceneError::unsupported_operation("")),
      Self::C(values) => values.get_numeric_doc_values(),
    }
  }
}

// 3. BinaryDocValues
pub enum Lucene90BinaryDocValuesEnum<I>
where
  I: IndexInput,
{
  Dense(DenseBinaryDocValues<I::RandomAccessSlice>),
  Sparse(SparseBinaryDocValues<I>),
  Empty(EmptyBinary),
}

impl<I> DocValuesIterator for Lucene90BinaryDocValuesEnum<I>
where
  I: IndexInput,
{
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    match self {
      Self::Dense(values) => values.advance_exact(target),
      Self::Sparse(values) => values.advance_exact(target),
      Self::Empty(values) => values.advance_exact(target),
    }
  }
}

impl<I> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for Lucene90BinaryDocValuesEnum<I>
where
  I: IndexInput,
{
}
impl<I> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for Lucene90BinaryDocValuesEnum<I>
where
  I: IndexInput,
{
}

impl<I> DocIdSetIterator for Lucene90BinaryDocValuesEnum<I>
where
  I: IndexInput,
{
  fn doc_id(&self) -> i32 {
    match self {
      Self::Dense(values) => values.doc_id(),
      Self::Sparse(values) => values.doc_id(),
      Self::Empty(values) => values.doc_id(),
    }
  }

  fn next_doc(&mut self) -> Result<i32> {
    match self {
      Self::Dense(values) => values.next_doc(),
      Self::Sparse(values) => values.next_doc(),
      Self::Empty(values) => values.next_doc(),
    }
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    match self {
      Self::Dense(values) => values.advance(target),
      Self::Sparse(values) => values.advance(target),
      Self::Empty(values) => values.advance(target),
    }
  }

  fn slow_advance(&mut self, target: i32) -> Result<i32> {
    match self {
      Self::Dense(values) => values.slow_advance(target),
      Self::Sparse(values) => values.slow_advance(target),
      Self::Empty(values) => values.slow_advance(target),
    }
  }

  fn cost(&self) -> Result<i64> {
    match self {
      Self::Dense(values) => values.cost(),
      Self::Sparse(values) => values.cost(),
      Self::Empty(values) => values.cost(),
    }
  }
}

impl<I> BinaryDocValues for Lucene90BinaryDocValuesEnum<I>
where
  I: IndexInput,
{
  type Value<'a>
    = crate::core::index::BytesRefValueEnum2<BytesRefCow<'a>, &'a BytesRef<Vec<u8>>>
  where
    Self: 'a;

  fn binary_value(&self) -> Result<Self::Value<'_>> {
    match self {
      Self::Dense(values) => values
        .binary_value()
        .map(crate::core::index::BytesRefValueEnum2::A),
      Self::Sparse(values) => values
        .binary_value()
        .map(crate::core::index::BytesRefValueEnum2::A),
      Self::Empty(values) => values
        .binary_value()
        .map(crate::core::index::BytesRefValueEnum2::B),
    }
  }
}

// 4. SortedSetDocValues
pub enum Lucene90SortedSetDocValuesEnum<I>
where
  I: IndexInput,
{
  Single(SingletonSortedSetDocValues<BaseSortedDocValues<I>>),
  Multi(BaseSortedSetDocValues<I>),
}

pub enum Lucene90SortedSetTermsEnum<A, B> {
  Single(A),
  Multi(B),
}

impl<A, B> BytesRefIterator for Lucene90SortedSetTermsEnum<A, B>
where
  A: TermsEnum,
  B: TermsEnum,
{
  type Value<'a>
    = BytesRefValueEnum<'a>
  where
    Self: 'a;

  fn next(&mut self) -> Result<Option<Self::Value<'_>>> {
    match self {
      Self::Single(terms) => terms
        .next()
        .map(|value| value.map(BytesRefValue::into_value)),
      Self::Multi(terms) => terms
        .next()
        .map(|value| value.map(BytesRefValue::into_value)),
    }
  }

  fn set_next(&mut self) -> Result<bool> {
    match self {
      Self::Single(terms) => terms.set_next(),
      Self::Multi(terms) => terms.set_next(),
    }
  }
}

impl<A, B> TermsEnum for Lucene90SortedSetTermsEnum<A, B>
where
  A: TermsEnum,
  B: TermsEnum,
{
  type AttributeSource<'a>
    = A::AttributeSource<'a>
  where
    Self: 'a;
  type AttributeSourceMut<'a>
    = A::AttributeSourceMut<'a>
  where
    Self: 'a;

  fn attributes(&self) -> Result<Self::AttributeSource<'_>> {
    match self {
      Self::Single(terms) => terms.attributes(),
      Self::Multi(_) => Err(LuceneError::unsupported_operation("")),
    }
  }

  fn attributes_mut(&mut self) -> Result<Self::AttributeSourceMut<'_>> {
    match self {
      Self::Single(terms) => terms.attributes_mut(),
      Self::Multi(_) => Err(LuceneError::unsupported_operation("")),
    }
  }

  fn seek_exact<BS: ByteSource>(&mut self, term: &BytesRef<BS>) -> Result<bool> {
    match self {
      Self::Single(terms) => terms.seek_exact(term),
      Self::Multi(terms) => terms.seek_exact(term),
    }
  }

  crate::core::index::terms_enum::prepare_seek_exact_enum!(
    Single(A) => A,
    Multi(B) => B,
  );

  fn seek_ceil<BS: ByteSource>(&mut self, term: &BytesRef<BS>) -> Result<SeekStatus> {
    match self {
      Self::Single(terms) => terms.seek_ceil(term),
      Self::Multi(terms) => terms.seek_ceil(term),
    }
  }

  fn seek_exact_with_ord(&mut self, ord: i64) -> Result<()> {
    match self {
      Self::Single(terms) => terms.seek_exact_with_ord(ord),
      Self::Multi(terms) => terms.seek_exact_with_ord(ord),
    }
  }

  fn seek_exact_with_state<BS: ByteSource>(
    &mut self,
    term: &BytesRef<BS>,
    state: &TermStateEnum,
  ) -> Result<()> {
    match self {
      Self::Single(terms) => terms.seek_exact_with_state(term, state),
      Self::Multi(terms) => terms.seek_exact_with_state(term, state),
    }
  }

  fn term(&self) -> Result<Self::Value<'_>> {
    match self {
      Self::Single(terms) => terms.term().map(BytesRefValue::into_value),
      Self::Multi(terms) => terms.term().map(BytesRefValue::into_value),
    }
  }

  fn ord(&self) -> Result<i64> {
    match self {
      Self::Single(terms) => terms.ord(),
      Self::Multi(terms) => terms.ord(),
    }
  }

  fn doc_freq(&mut self) -> Result<i32> {
    match self {
      Self::Single(terms) => terms.doc_freq(),
      Self::Multi(terms) => terms.doc_freq(),
    }
  }

  fn total_term_freq(&mut self) -> Result<i64> {
    match self {
      Self::Single(terms) => terms.total_term_freq(),
      Self::Multi(terms) => terms.total_term_freq(),
    }
  }

  type PostingsEnum = DummyPostingsEnum;

  fn postings_with_flags(
    &mut self,
    _reuse: Option<Self::PostingsEnum>,
    _flags: i32,
  ) -> Result<Self::PostingsEnum> {
    Err(LuceneError::unsupported_operation(""))
  }

  type ImpactsEnum = DummyImpactsEnum;

  fn impacts(&mut self, _flags: i32) -> Result<Self::ImpactsEnum> {
    Err(LuceneError::unsupported_operation(""))
  }

  fn term_state(&mut self) -> Result<TermStateEnum> {
    match self {
      Self::Single(terms) => terms.term_state(),
      Self::Multi(terms) => terms.term_state(),
    }
  }
}

impl<I> DocValuesIterator for Lucene90SortedSetDocValuesEnum<I>
where
  I: IndexInput,
{
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    match self {
      Self::Single(values) => values.advance_exact(target),
      Self::Multi(values) => values.advance_exact(target),
    }
  }
}

impl<I> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for Lucene90SortedSetDocValuesEnum<I>
where
  I: IndexInput,
{
}
impl<I> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for Lucene90SortedSetDocValuesEnum<I>
where
  I: IndexInput,
{
}

impl<I> DocIdSetIterator for Lucene90SortedSetDocValuesEnum<I>
where
  I: IndexInput,
{
  fn doc_id(&self) -> i32 {
    match self {
      Self::Single(values) => values.doc_id(),
      Self::Multi(values) => values.doc_id(),
    }
  }

  fn next_doc(&mut self) -> Result<i32> {
    match self {
      Self::Single(values) => values.next_doc(),
      Self::Multi(values) => values.next_doc(),
    }
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    match self {
      Self::Single(values) => values.advance(target),
      Self::Multi(values) => values.advance(target),
    }
  }

  fn slow_advance(&mut self, target: i32) -> Result<i32> {
    match self {
      Self::Single(values) => values.slow_advance(target),
      Self::Multi(values) => values.slow_advance(target),
    }
  }

  fn cost(&self) -> Result<i64> {
    match self {
      Self::Single(values) => values.cost(),
      Self::Multi(values) => values.cost(),
    }
  }
}

impl<I> SortedSetDocValues for Lucene90SortedSetDocValuesEnum<I>
where
  I: IndexInput,
{
  type OrdValue<'a>
    = &'a BytesRef<Vec<u8>>
  where
    Self: 'a;

  #[inline(always)]
  fn next_ord(&mut self) -> Result<i64> {
    match self {
      Self::Single(values) => values.next_ord(),
      Self::Multi(values) => values.next_ord(),
    }
  }

  #[inline(always)]
  fn doc_value_count(&mut self) -> Result<i32> {
    match self {
      Self::Single(values) => values.doc_value_count(),
      Self::Multi(values) => values.doc_value_count(),
    }
  }

  fn lookup_ord(&mut self, ord: i64) -> Result<Self::OrdValue<'_>> {
    match self {
      Self::Single(values) => values.lookup_ord(ord),
      Self::Multi(values) => values.lookup_ord(ord),
    }
  }

  fn get_value_count(&self) -> Result<i64> {
    match self {
      Self::Single(values) => values.get_value_count(),
      Self::Multi(values) => values.get_value_count(),
    }
  }

  fn lookup_term<BS: ByteSource>(&mut self, key: &BytesRef<BS>) -> Result<i64> {
    match self {
      Self::Single(values) => values.lookup_term(key),
      Self::Multi(values) => values.lookup_term(key),
    }
  }

  type TermsEnum<'a>
    = Lucene90SortedSetTermsEnum<
    <SingletonSortedSetDocValues<BaseSortedDocValues<I>> as SortedSetDocValues>::TermsEnum<'a>,
    <BaseSortedSetDocValues<I> as SortedSetDocValues>::TermsEnum<'a>,
  >
  where
    I: 'a;

  fn terms_enum(&mut self) -> Result<Self::TermsEnum<'_>> {
    match self {
      Self::Single(values) => values.terms_enum().map(Lucene90SortedSetTermsEnum::Single),
      Self::Multi(values) => values.terms_enum().map(Lucene90SortedSetTermsEnum::Multi),
    }
  }

  fn is_single_valued(&self) -> bool {
    match self {
      Self::Single(values) => values.is_single_valued(),
      Self::Multi(values) => values.is_single_valued(),
    }
  }

  type SortedDocValues = BaseSortedDocValues<I>;

  fn get_sorted_doc_values(&mut self) -> Result<Self::SortedDocValues> {
    match self {
      Self::Single(values) => values.get_sorted_doc_values(),
      Self::Multi(_) => Err(LuceneError::unsupported_operation("")),
    }
  }
}
// 5. SortedDocValues
pub type Lucene90SortedDocValuesEnum<I> = BaseSortedDocValues<I>;

// 6. skipper
pub type Lucene90Skipper<I> = DocValuesSkipperImpl<I>;

fn get_direct_reader_instance<R>(
  merging: bool,
  slice: Option<R>,
  bits_per_value: i32,
  offset: usize,
  num_values: usize,
) -> Result<DirectPackedEnum<R>>
where
  R: RandomAccessInput,
{
  if merging {
    Ok(DirectReader::get_merge_instance_with_base_offset(
      slice,
      bits_per_value,
      offset,
      num_values,
    ))
  } else {
    DirectReader::get_instance_with_offset(slice, bits_per_value, offset)
  }
}
