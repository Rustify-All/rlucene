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
use crate::core::analysis::token_stream::TokenStreamVisitor;
use crate::core::index::{
  binary_doc_values::BinaryDocValues, doc_values_iterator::DocValuesIterator,
  numeric_doc_values::NumericDocValues, sorted_doc_values::SortedDocValues,
  sorted_doc_values_terms_enum::SortedDocValuesTermsEnum,
  sorted_numeric_doc_values::SortedNumericDocValues, sorted_set_doc_values::SortedSetDocValues,
  sorted_set_doc_values_terms_enum::SortedSetDocValuesTermsEnum,
};
use crate::core::util::int_block_pool::{
  AllocatorI32, INT_BLOCK_MASK, INT_BLOCK_SHIFT, INT_BLOCK_SIZE, IntBlockPool,
};
use crate::core::{
  analysis::{
    analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents},
    token_stream::{TokenStream, TokenStreamAttributes},
  },
  document::field_type::FieldType,
  index::{
    BytesRef, BytesRefValue,
    doc_values_skip_index_type::DocValuesSkipIndexType,
    doc_values_type::DocValuesType,
    field_info::{EMPTY_FIELD_ATTRIBUTES, FieldInfo},
    field_invert_state::FieldInvertState,
    index_options::IndexOptions,
    index_reader::{IndexReader, IndexReaderContextType},
    indexable_field::{BinaryValueEnum, IndexableField},
    indexable_field_type::IndexableFieldType,
    vector_encoding::VectorEncoding,
  },
  search::{
    collection_statistics::CollectionStatistics,
    index_searcher::{IndexSearcher, get_default_similarity},
    query::IntoQuery,
    similarities_impl::{
      bm25_similarity::BM25Similarity,
      similarities::{BoxSimScorer, SimScorerEnum2, Similarity},
      tf_idf_similarity::TFIDFSimilarity,
    },
    term_statistics::TermStatistics,
  },
  util::{
    access::ByteSource,
    array_util::ArrayUtil,
    attribute_source::{AttributeKey, AttributeSource, Attributes},
    byte_block_pool::{BYTE_BLOCK_SIZE, ByteBlockPool},
    bytes_ref_array::BytesRefArray,
    bytes_ref_block_pool::{BytesRefBlockPool, BytesRefBlockPoolPosition},
    bytes_ref_hash::{BytesRefHash, BytesStartArray, DEFAULT_CAPACITY, DirectBytesStartArray},
    close::Closeable,
    counter::{AtomicCounter, SharedCounter},
    error::lucene_error::{LuceneError, Result},
    io_utils::IOUtils,
    number::Number,
    recycling_byte_block_allocator::RecyclingByteBlockAllocator,
    recycling_int_block_allocator::RecyclingIntBlockAllocator,
    sortable_bytes_ref_array::SortableBytesRefArray,
    version::LATEST,
  },
};
use crate::core::{
  codecs::{
    block_term_state::TermStateEnum, dummy::dummy_doc_values_skipper::DummyDocValuesSkipper,
    stored_fields_writer::StoredFieldsWriter, term_vectors_reader::DefaultTermVectorsReader,
  },
  index::{
    BytesRefValueEnum,
    automaton_terms_enum::AutomatonTermsEnum,
    dummy::dummy_cache_helper::DummyCacheHelper,
    field_infos::FieldInfos,
    fields::Fields,
    filtered_terms_enum::FilteredTermsEnum,
    index_reader::{IndexReaderBase, LeafReaderContextKind},
    index_reader_context::{IRCLeafReader, IndexReaderContext},
    leaf_metadata::LeafMetaData,
    leaf_reader::LeafReader,
    leaf_reader_context::LeafReaderContext,
    ord_term_state::OrdTermState,
    postings_enum::PostingsEnum,
    slow_impacts_enum::SlowImpactsEnum,
    stored_field_visitor::{Status, StoredFieldVisitor},
    stored_fields::{RawStoredFieldsReader, StoredFields},
    term::Term,
    term_vectors::{RawTermVectors, TermVectors},
    terms::Terms,
    terms_enum::{SeekExact, SeekStatus, TermsEnum},
  },
  search::{
    collector::Collector,
    collector_manager::CollectorManager,
    doc_id_set_iterator::{
      BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions, NO_MORE_DOCS,
    },
    knn_collector::KnnCollector,
    leaf_collector::LeafCollector,
    scorable::Scorable,
    score_mode::ScoreMode,
    weight::Weight,
  },
  store::dummy::dummy_index_input::DummyIndexInput,
  util::{
    automation::compiled_automaton::CompiledAutomaton,
    bits::Bits,
    bytes_ref_iterator::BytesRefIterator,
    dummy::dummy_bits::DummyBits,
    iterator::{VecIter, VecIteratorExt},
  },
};
use crate::core::{
  index::{
    byte_vector_values::{ByteVectorValue, ByteVectorValues},
    float_vector_values::{FloatVectorValue, FloatVectorValues},
    knn_vector_values::{DenseDocIndexIterator, KnnVectorValues, create_dense_iterator},
    point_values::{IntersectVisitor, PointTree, PointValues},
  },
  search::vector_scorer::VectorScorer,
  util::clone::TryClone,
};
use parking_lot::RwLock;
use std::borrow::Cow;
use std::{
  collections::BTreeMap,
  fmt::{self, Display, Write},
  panic::{AssertUnwindSafe, catch_unwind},
  sync::{Arc, OnceLock},
};

/// High-performance, single-document, in-memory Lucene full-text search index.
///
/// # Overview
///
/// A `MemoryIndex` can replace a RAM-resident [`Directory`](crate::core::store::directory::Directory)
/// for real-time matching that combines structured and fuzzy full-text search.
/// Historical search runs occasional queries over large, persistent archives.
/// Prospective search runs many queries over each small, transient document
/// as it arrives. Think of a function that takes text and a query and returns
/// a relevance score, such as `search(text: &str, query: Query) -> Result<f32>`.
/// Applications include Nux XQuery-based XML message queues, publish-subscribe
/// systems for blogs and news feeds, chat, data acquisition and distribution,
/// application-level routers, firewalls and classifiers.
///
/// An index holds at most one document with zero or more named fields.
/// [`add_field`](Self::add_field) splits and transforms each field's text into
/// zero or more terms according to the analyzer. An analyzer can split on
/// whitespace, normalize text to lowercase for case-insensitive matching,
/// remove common stop words such as "he", "in" and "and" that do little to
/// distinguish documents, or stem "fishing" to "fish". Analyzers can also
/// resolve synonyms and inflections or consult a thesaurus at indexing time,
/// query time or both. See the [Lucene Analyzer Intro](http://today.java.net/pub/a/today/2003/07/30/LuceneIntro.html).
///
/// Arbitrary Lucene queries can select fields by name and match their indexed
/// terms. The original text passed to `add_field` is discarded after analysis.
/// See the [Lucene query syntax](crate::queryparser::classic::query_parser::QueryParser)
/// and [Query Parser Rules](http://today.java.net/pub/a/today/2003/11/07/QueryParserRules.html).
///
/// For background see Bob Wyman's [Prospective Search](http://bobwyman.pubsub.com/main/2005/05/mary_hodder_poi.html),
/// Jim Gray's [A Call to Arms – Custom subscriptions](http://www.acmqueue.org/modules.php?name=Content&pa=showpage&pid=293&page=4)
/// and Tim Bray's [On Search, the Series](http://www.tbray.org/ongoing/When/200x/2003/07/30/OnSearchTOC).
///
/// # Example usage
///
/// Use `StandardAnalyzer` for both the fields and the query. The default
/// query field is `content`.
///
/// ```rust
/// use rlucene::core::analysis::standard::standard_analyzer::StandardAnalyzer;
/// use rlucene::memory::index::memory::memory_index::MemoryIndex;
/// use rlucene::queryparser::classic::query_parser::QueryParser;
///
/// let analyzer = StandardAnalyzer::new();
/// let mut index = MemoryIndex::new()?;
/// index.add_field("content", "Readings about Salmons and other select Alaska fishing Manuals", &analyzer)?;
/// index.add_field("author", "Tales of James", &analyzer)?;
/// let parser = QueryParser::new("content", analyzer);
/// let score = index.search(parser.parse("+author:james +salmon~ +fish* manual~")?)?;
/// if score > 0.0 {
///     println!("it's a match");
/// } else {
///     println!("no match found");
/// }
/// println!("indexData={}", index.to_string_debug()?);
/// # Ok::<(), rlucene::core::util::error::lucene_error::LuceneError>(())
/// ```
///
/// # Matching XML documents
///
/// To combine structured XML filtering with full-text search, first select
/// the books matching `/books/book[author="James"]`. Index the text of each
/// book's abstract separately, search for `+salmon~ +fish* manual~`, and
/// order the books with positive scores by decreasing relevance. The same
/// procedure works with any query.
///
/// # Thread safety
///
/// While building the index, serialize additions and queries. Finish adding
/// fields and call [`freeze`](Self::freeze) before querying the index
/// concurrently.
///
/// # Performance notes
///
/// The single-document data structures plug directly into the Lucene search
/// framework. Directory overhead in both time and space is particularly
/// noticeable for small and medium-sized texts. Indexing a field with N tokens
/// takes O(N) time in the best case and O(N log N) in the worst case.
///
/// Performance depends on the text size and query workload. To locate
/// bottlenecks, sample CPU usage and inspect the call stacks associated
/// with the most frequent samples.
pub struct MemoryIndex {
  data: Arc<MemoryData>,
  frozen: bool,
  default_field_type: FieldType,
  max_reused_bytes: usize,
}

/// Index into `LEVEL_SIZE_ARRAY` for the next slice level.
const NEXT_LEVEL_ARRAY: [usize; 10] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 9];

/// Level sizes for int slices.
const LEVEL_SIZE_ARRAY: [i32; 10] = [2, 4, 8, 16, 16, 32, 32, 64, 64, 128];

/// The first level size for new slices.
const FIRST_LEVEL_SIZE: i32 = LEVEL_SIZE_ARRAY[0];

/// An integer block pool that stores postings in linked slices.
pub(crate) struct SlicedIntBlockPool<A> {
  pool: IntBlockPool<A>,
}

impl<A: AllocatorI32> SlicedIntBlockPool<A> {
  pub(crate) fn new(allocator: A) -> Self {
    Self {
      pool: IntBlockPool::with_typed_allocator(allocator),
    }
  }

  /// Slice buffers must be filled with zeros so a non-zero final value marks the end of a slice.
  fn assert_slice_buffer(buffer: &[i32]) -> bool {
    for &value in buffer {
      if value != 0 {
        return false;
      }
    }
    true
  }

  /// Creates an integer slice of the given size and returns its offset within
  /// the current block. Add the block offset for use with a [`SliceReader`].
  fn new_slice(&mut self, size: i32) -> Result<i32> {
    let pool = &mut self.pool;
    if pool.int_upto > INT_BLOCK_SIZE - size {
      pool.next_buffer()?;
      debug_assert!(Self::assert_slice_buffer(
        &pool.buffers[pool.buffers.len() - 1]
      ));
    }

    let upto = pool.int_upto;
    pool.int_upto += size;
    let buffer_upto = pool.buffers.len() - 1;
    pool.buffers[buffer_upto][(pool.int_upto - 1) as usize] = 16;
    Ok(upto)
  }

  /// Allocates a new slice from the given offset. Identify the old slice by block index
  /// so that growing the pool does not require holding a mutable reference to a block.
  fn alloc_slice(&mut self, slice: usize, slice_offset: usize) -> Result<i32> {
    let pool = &mut self.pool;
    let level = (pool.buffers[slice][slice_offset] & 15) as usize;
    let new_level = NEXT_LEVEL_ARRAY[level];
    let new_size = LEVEL_SIZE_ARRAY[new_level];
    // Maybe allocate another block.
    if pool.int_upto > INT_BLOCK_SIZE - new_size {
      pool.next_buffer()?;
      debug_assert!(Self::assert_slice_buffer(
        &pool.buffers[pool.buffers.len() - 1]
      ));
    }

    let new_upto = pool.int_upto;
    let offset = new_upto + pool.int_offset;
    pool.int_upto += new_size;
    // Write the forwarding address at the end of the last slice.
    pool.buffers[slice][slice_offset] = offset;

    // Bit 4 distinguishes the marker from an unused zero slot. The low
    // four bits select the level when this slice needs a successor.
    let buffer_upto = pool.buffers.len() - 1;
    pool.buffers[buffer_upto][(pool.int_upto - 1) as usize] = 16 | new_level as i32;

    Ok(new_upto)
  }

  pub(crate) fn reset(&mut self, zero_fill_buffers: bool, reuse_first: bool) {
    self.pool.reset(zero_fill_buffers, reuse_first);
  }
}

/// Internal writer for multiple integer slices in a block pool. The writer
/// and [`SliceReader`] borrow the pool per operation so they can be interleaved
/// without retaining conflicting borrows.
pub(crate) struct SliceWriter {
  offset: i32,
}

impl SliceWriter {
  pub(crate) fn new() -> Self {
    Self { offset: 0 }
  }

  /// Resumes writing a slice at its saved offset.
  pub(crate) fn reset(&mut self, slice_offset: i32) {
    self.offset = slice_offset;
  }

  /// Writes one integer at the saved offset. On reaching the end marker,
  /// link a new slice and write the value at its first slot.
  pub(crate) fn write_int<A: AllocatorI32>(
    &mut self,
    value: i32,
    sliced_int_block_pool: &mut SlicedIntBlockPool<A>,
  ) -> Result<()> {
    let block = (self.offset >> INT_BLOCK_SHIFT) as usize;
    let mut ints = &mut sliced_int_block_pool.pool.buffers[block];
    let mut relative_offset = (self.offset & INT_BLOCK_MASK) as usize;
    if ints[relative_offset] != 0 {
      // End of slice, allocate a new one.
      relative_offset = sliced_int_block_pool.alloc_slice(block, relative_offset)? as usize;
      let buffer_upto = sliced_int_block_pool.pool.buffers.len() - 1;
      ints = &mut sliced_int_block_pool.pool.buffers[buffer_upto];
      self.offset = relative_offset as i32 + sliced_int_block_pool.pool.int_offset;
    }
    ints[relative_offset] = value;
    self.offset += 1;
    Ok(())
  }

  /// Starts a new slice and returns the start offset used to initialize a [`SliceReader`].
  pub(crate) fn start_new_slice<A: AllocatorI32>(
    &mut self,
    sliced_int_block_pool: &mut SlicedIntBlockPool<A>,
  ) -> Result<i32> {
    self.offset =
      sliced_int_block_pool.new_slice(FIRST_LEVEL_SIZE)? + sliced_int_block_pool.pool.int_offset;
    Ok(self.offset)
  }

  /// Returns the current offset. Use it as the end offset for a [`SliceReader`]
  /// or to reset the writer after writing another slice.
  pub(crate) fn get_current_offset(&self) -> i32 {
    self.offset
  }
}

/// Internal reader for integer slices written by a [`SliceWriter`].
pub(crate) struct SliceReader {
  upto: i32,
  buffer_upto: usize,
  buffer_offset: i32,
  limit: i32,
  level: usize,
  end: i32,
}

impl SliceReader {
  /// Creates a reader. Supply the pool on each call to [`Self::read_int`].
  pub(crate) fn new() -> Self {
    Self {
      upto: 0,
      buffer_upto: 0,
      buffer_offset: 0,
      limit: 0,
      level: 0,
      end: 0,
    }
  }

  /// Starts reading at the absolute offset `start_offset` in the pool.
  /// The exclusive `end_offset` bounds the entire sequence of linked slices.
  pub(crate) fn reset(&mut self, start_offset: i32, end_offset: i32) {
    self.buffer_upto = (start_offset / INT_BLOCK_SIZE) as usize;
    self.buffer_offset = self.buffer_upto as i32 * INT_BLOCK_SIZE;
    self.end = end_offset;
    self.level = 0;

    self.upto = start_offset & INT_BLOCK_MASK;

    let first_size = LEVEL_SIZE_ARRAY[0];
    // The exclusive end of the last possible slice can wrap an i32.
    if start_offset.wrapping_add(first_size) >= end_offset {
      // There is only this one slice to read.
      self.limit = end_offset & INT_BLOCK_MASK;
    } else {
      self.limit = self.upto + first_size - 1;
    }
  }

  /// Returns `true` at the exclusive end of the entire sequence of linked
  /// slices. Stop calling [`Self::read_int`] until the reader is reset.
  pub(crate) fn end_of_slice(&self) -> bool {
    debug_assert!(self.upto + self.buffer_offset <= self.end);
    self.upto + self.buffer_offset == self.end
  }

  /// Reads the next integer, following a forwarding address if the current
  /// slice is exhausted. Check [`Self::end_of_slice`] before reading.
  pub(crate) fn read_int<A>(&mut self, sliced_int_block_pool: &SlicedIntBlockPool<A>) -> i32 {
    debug_assert!(!self.end_of_slice());
    debug_assert!(self.upto <= self.limit);
    if self.upto == self.limit {
      self.next_slice(sliced_int_block_pool);
    }
    let value = sliced_int_block_pool.pool.buffers[self.buffer_upto][self.upto as usize];
    self.upto += 1;
    value
  }

  fn next_slice<A>(&mut self, sliced_int_block_pool: &SlicedIntBlockPool<A>) {
    // Skip to our next slice.
    let next_index = sliced_int_block_pool.pool.buffers[self.buffer_upto][self.limit as usize];
    self.level = NEXT_LEVEL_ARRAY[self.level];
    let new_size = LEVEL_SIZE_ARRAY[self.level];

    self.buffer_upto = (next_index / INT_BLOCK_SIZE) as usize;
    self.buffer_offset = self.buffer_upto as i32 * INT_BLOCK_SIZE;
    self.upto = next_index & INT_BLOCK_MASK;

    if next_index.wrapping_add(new_size) >= self.end {
      // We are advancing to the final slice.
      debug_assert!(self.end - next_index > 0);
      self.limit = self.end - self.buffer_offset;
    } else {
      // Reserve one int (four bytes) at the end of this slice for the forwarding address.
      self.limit = self.upto + new_size - 1;
    }
  }
}

struct MemoryData {
  /// Maps each field name to the corresponding entry in `infos`.
  /// Compare keys in UTF-16 code unit order to preserve Lucene's field
  /// ordering for supplementary characters. Only the key is encoded.
  /// The field metadata retains the original name.
  fields: BTreeMap<Vec<u16>, usize>,
  infos: Vec<Info>,
  store_offsets: bool,
  store_payloads: bool,
  byte_block_pool: ByteBlockPool,
  sliced_int_block_pool: SlicedIntBlockPool<RecyclingIntBlockAllocator>,
  postings_writer: SliceWriter,
  payloads_bytes_refs: Option<BytesRefArray>, // Present only when storing payloads.
  norm_similarity: RwLock<Arc<MemorySimilarity>>,
}

impl MemoryIndex {
  /// Creates an empty index without offsets or payloads.
  pub fn new() -> Result<Self> {
    Self::with_offsets(false)
  }

  /// Constructs an empty index. Set `store_offsets` to record the start and end
  /// character offsets of each token so the Lucene highlighter can highlight
  /// matches. To store payloads as well, use [`Self::with_options`].
  pub fn with_offsets(store_offsets: bool) -> Result<Self> {
    Self::with_options(store_offsets, false)
  }

  /// Constructs an empty index. At each position, `store_offsets` enables term
  /// offsets and `store_payloads` enables term payloads.
  pub fn with_options(store_offsets: bool, store_payloads: bool) -> Result<Self> {
    Self::with_max_reused_bytes(store_offsets, store_payloads, 0)
  }

  /// Creates an index with the options of [`Self::with_options`] and a
  /// recycling budget for [`Self::reset`]. Up to half of `max_reused_bytes`
  /// is reserved for whole byte blocks. The remaining budget is rounded
  /// down to a whole number of integer blocks.
  ///
  /// The limit applies to blocks cached for reuse. It excludes payload
  /// storage and buffers still in use by readers of a previous document.
  pub fn with_max_reused_bytes(
    store_offsets: bool,
    store_payloads: bool,
    max_reused_bytes: usize,
  ) -> Result<Self> {
    let mut default_field_type = FieldType::new();
    default_field_type.set_index_options(if store_offsets {
      IndexOptions::DocsAndFreqsAndPositionsAndOffsets
    } else {
      IndexOptions::DocsAndFreqsAndPositions
    })?;
    default_field_type.set_store_term_vectors(true)?;
    Ok(Self {
      data: Arc::new(MemoryData::new(
        store_offsets,
        store_payloads,
        max_reused_bytes,
      )?),
      frozen: false,
      default_field_type,
      max_reused_bytes,
    })
  }
}

impl MemoryData {
  fn new(store_offsets: bool, store_payloads: bool, max_reused_bytes: usize) -> Result<Self> {
    let bytes_used = Arc::new(AtomicCounter::new());
    let max_buffered_byte_blocks = max_reused_bytes / 2 / BYTE_BLOCK_SIZE as usize;
    let max_buffered_int_blocks = (max_reused_bytes
      - max_buffered_byte_blocks * BYTE_BLOCK_SIZE as usize)
      / (INT_BLOCK_SIZE as usize * size_of::<i32>());
    debug_assert!(
      max_buffered_byte_blocks * BYTE_BLOCK_SIZE as usize
        + max_buffered_int_blocks * INT_BLOCK_SIZE as usize * size_of::<i32>()
        <= max_reused_bytes
    );
    let byte_block_pool = ByteBlockPool::new(RecyclingByteBlockAllocator::with_counter(
      max_buffered_byte_blocks,
      bytes_used.clone(),
    ));
    let sliced_int_block_pool = SlicedIntBlockPool::new(RecyclingIntBlockAllocator::with_counter(
      INT_BLOCK_SIZE as usize,
      max_buffered_int_blocks,
      bytes_used.clone(),
    ));
    Ok(Self {
      fields: BTreeMap::new(),
      infos: Vec::new(),
      store_offsets,
      store_payloads,
      byte_block_pool,
      sliced_int_block_pool,
      postings_writer: SliceWriter::new(),
      // TODO Refactor BytesRefArray to support the max_reused_bytes limit.
      payloads_bytes_refs: if store_payloads {
        Some(BytesRefArray::new(bytes_used)?)
      } else {
        None
      },
      norm_similarity: RwLock::new(Arc::default()),
    })
  }
}

impl MemoryIndex {
  /// Tokenizes `text` with `analyzer` and indexes the resulting terms under
  /// `field_name`. This is equivalent to adding an indexed, tokenized,
  /// unstored, non-keyword field with term vectors containing positions
  /// and, optionally, offsets.
  pub fn add_field<A: Analyzer>(
    &mut self,
    field_name: &str,
    text: &str,
    analyzer: &A,
  ) -> Result<()> {
    let mut stream = analyzer.token_stream_from_text(field_name, text.into())?;
    let (id, data) = self.get_info(field_name, &self.default_field_type.clone())?;
    let position_gap = analyzer.get_position_increment_gap(field_name);
    let offset_gap = analyzer.get_offset_gap(field_name);
    Self::store_terms(
      data,
      id,
      &mut *stream,
      position_gap,
      offset_gap,
      #[cfg(not(test))]
      |stream, visitor| stream.visit_after_reset(visitor),
      #[cfg(test)]
      |stream, visitor| visitor.visit(stream),
    )
  }

  /// Builds and returns an index by adding each field of `document` in
  /// iteration order using the supplied `analyzer`.
  pub fn from_document<F: IndexableField, A: Analyzer, D: IntoIterator<Item = F>>(
    document: D,
    analyzer: &A,
  ) -> Result<Self> {
    Self::from_document_with_options(document, analyzer, false, false, 0)
  }

  /// Builds an index from `document` using `analyzer`. At each position,
  /// `store_offsets` enables term offsets and `store_payloads` enables payloads.
  pub fn from_document_with_offsets_and_payloads<
    F: IndexableField,
    A: Analyzer,
    D: IntoIterator<Item = F>,
  >(
    document: D,
    analyzer: &A,
    store_offsets: bool,
    store_payloads: bool,
  ) -> Result<Self> {
    Self::from_document_with_options(document, analyzer, store_offsets, store_payloads, 0)
  }

  /// Builds an index from `document` using `analyzer`. Set `store_offsets`
  /// and `store_payloads` to record term offsets and payloads, respectively.
  /// `max_reused_bytes` limits the byte and integer blocks recycled by
  /// [`Self::reset`], as in [`Self::with_max_reused_bytes`].
  pub fn from_document_with_options<F: IndexableField, A: Analyzer, D: IntoIterator<Item = F>>(
    document: D,
    analyzer: &A,
    store_offsets: bool,
    store_payloads: bool,
    max_reused_bytes: usize,
  ) -> Result<Self> {
    let mut index = Self::with_max_reused_bytes(store_offsets, store_payloads, max_reused_bytes)?;
    for field in document {
      index.add_indexable_field(field, analyzer)?;
    }
    Ok(index)
  }

  /// Fields that supply their own tokens or binary values need no analyzer.
  pub fn from_document_without_analyzer<F: IndexableField, D: IntoIterator<Item = F>>(
    document: D,
  ) -> Result<Self> {
    Self::from_document(document, &NoAnalyzer::default())
  }

  /// Emits each keyword as a single token without analysis. Offsets count
  /// UTF-16 code units and allow one space between successive keywords.
  /// The stream consumes the supplied iterator once. Resetting the stream
  /// does not rewind it. Pass it to [`Self::add_field_stream`], optionally
  /// wrapped in a token filter.
  pub fn keyword_token_stream<T: ToString, I: IntoIterator<Item = T>>(
    &self,
    keywords: I,
  ) -> impl TokenStream<Attrs = Attributes> + use<T, I> {
    // TODO Deprecate this method and move it to AnalyzerUtil?
    KeywordTokenStream {
      iter: keywords.into_iter(),
      start: 0,
      att: Attributes::default(),
    }
  }
}

struct KeywordTokenStream<I> {
  iter: I,
  start: i32,
  att: Attributes,
}

impl<I> Closeable for KeywordTokenStream<I> {
  fn close(&mut self) -> Result<()> {
    Ok(())
  }
}

impl<I: Iterator> TokenStream for KeywordTokenStream<I>
where
  I::Item: ToString,
{
  type Attrs = Attributes;
  fn increment_token(&mut self) -> Result<bool> {
    let Some(keyword) = self.iter.next() else {
      return Ok(false);
    };
    let term = keyword.to_string();
    let end = self.start.wrapping_add(term.encode_utf16().count() as i32);
    self.att.set_string_token(&term, end)?;
    self.att.set_offset(self.start, end)?;
    self.start = end.wrapping_add(1); // Separate words by one blank character.
    Ok(true)
  }
  fn end(&mut self) -> Result<()> {
    self.default_end()
  }
  fn get_attribute_source(&self) -> &Attributes {
    &self.att
  }
  fn get_attribute_source_mut(&mut self) -> &mut Attributes {
    &mut self.att
  }
}

enum DocValuesValue<'a> {
  Binary(BinaryValueEnum<'a>),
  Numeric(Number),
}

impl MemoryIndex {
  /// Asks the field for a token stream using `analyzer`. If an indexed
  /// field supplies no stream, it must supply a binary value, which is
  /// indexed as a single term.
  ///
  /// The field type also determines which doc values, packed points, stored
  /// values and vectors to record. These are processed after the terms.
  pub fn add_indexable_field<F: IndexableField, A: Analyzer>(
    &mut self,
    mut field: F,
    analyzer: &A,
  ) -> Result<()> {
    let (id, data) = self.get_info(field.name(), &field.field_type())?;
    let offset_gap = analyzer.get_offset_gap(field.name());
    let has_stream = {
      let mut reuse = None;
      let token_stream = field.token_stream(analyzer, &mut reuse)?;
      let position_gap = analyzer.get_position_increment_gap(&data.infos[id].field_info.name);
      if let Some(mut stream) = token_stream {
        Self::store_terms(
          data,
          id,
          &mut stream,
          position_gap,
          offset_gap,
          #[cfg(not(test))]
          |stream, visitor| stream.visit_after_reset(visitor),
          #[cfg(test)]
          |stream, visitor| visitor.visit(stream),
        )?;
        true
      } else {
        false
      }
    };
    if !has_stream && *field.field_type().index_options() != IndexOptions::None {
      let term = field.binary_value()?.ok_or_else(|| {
        LuceneError::illegal_argument("Indexed field must provide a TokenStream or a binary value")
      })?;
      Self::store_term(data, id, &term.as_bytes_ref())?;
    }
    let ft = field.field_type();
    let doc_values_type = *ft.doc_values_type();
    let doc_values_value = match doc_values_type {
      DocValuesType::None => None,
      DocValuesType::Binary | DocValuesType::Sorted | DocValuesType::SortedSet => {
        field.binary_value()?.map(DocValuesValue::Binary)
      },
      DocValuesType::Numeric | DocValuesType::SortedNumeric => {
        field.numeric_value()?.map(DocValuesValue::Numeric)
      },
    };
    if let Some(value) = doc_values_value {
      Self::store_doc_values(data, id, doc_values_type, value)?;
    }
    if ft.point_dimension_count() > 0 {
      let point = field
        .binary_value()?
        .ok_or_else(|| LuceneError::illegal_argument("missing packed point value"))?;
      Self::store_point_values(&mut data.infos[id], &point.as_bytes_ref());
    }
    if ft.stored() {
      Self::store_values(&mut data.infos[id], &field)?;
    }
    if ft.vector_dimension() > 0 {
      Self::store_vector_values(&mut data.infos[id], &field)?;
    }
    Ok(())
  }

  /// Adds a field that needs no text analysis, such as a field supplying
  /// its own token stream. Returns an error if the field requests analysis.
  pub fn add_indexable_field_without_analyzer<F: IndexableField>(
    &mut self,
    field: F,
  ) -> Result<()> {
    self.add_indexable_field(field, &NoAnalyzer::default())
  }

  /// Indexes `stream` as an unstored, tokenized field with term vectors.
  /// Repeated values use a position gap of zero and an offset gap of one.
  /// Once the field is set up, the stream is closed even if processing fails.
  /// For untokenized keywords use [`Self::keyword_token_stream`] or a stream
  /// that emits a single token for each entire input.
  pub fn add_field_stream<S: TokenStream>(&mut self, name: &str, stream: &mut S) -> Result<()> {
    self.add_field_stream_with_position_gap(name, stream, 0)
  }

  /// Indexes and closes the stream as in [`add_field_stream`](Self::add_field_stream).
  /// When the field occurs more than once, add `position_increment_gap`
  /// between values and use an offset gap of one.
  pub fn add_field_stream_with_position_gap<S: TokenStream>(
    &mut self,
    name: &str,
    stream: &mut S,
    position_increment_gap: i32,
  ) -> Result<()> {
    self.add_field_stream_with_gaps(name, stream, position_increment_gap, 1)
  }

  /// Indexes terms as in [`Self::add_field_stream`] with explicit gaps.
  /// If the field already has tokens, start from its last position plus
  /// `position_increment_gap` and its last end offset plus `offset_gap`.
  /// The first token still contributes its own position increment.
  ///
  /// Field setup can fail before processing begins, for example if the
  /// index is frozen or a reader holds the current data. After setup,
  /// the stream is closed even if resetting or consuming it fails.
  pub fn add_field_stream_with_gaps<S: TokenStream>(
    &mut self,
    name: &str,
    stream: &mut S,
    position_increment_gap: i32,
    offset_gap: i32,
  ) -> Result<()> {
    let (id, data) = self.get_info(name, &self.default_field_type.clone())?;
    Self::store_terms(
      data,
      id,
      stream,
      position_increment_gap,
      offset_gap,
      |stream, visitor| visitor.visit(stream),
    )
  }

  fn get_info<FT: IndexableFieldType>(
    &mut self,
    name: &str,
    ft: &FT,
  ) -> Result<(usize, &mut MemoryData)> {
    if self.frozen {
      return Err(LuceneError::illegal_argument(
        "Cannot call addField() when MemoryIndex is frozen",
      ));
    }
    let index_options = *self.default_field_type.index_options();
    let data = Arc::get_mut(&mut self.data).ok_or_else(|| {
      LuceneError::illegal_state(
        "Cannot call addField() while a reader or cursor holds the current MemoryIndex data",
      )
    })?;
    let key = name.encode_utf16().collect::<Vec<_>>();
    let id = match data.fields.get(&key) {
      Some(&id) => id,
      None => {
        let id = data.infos.len();
        let fi = Self::create_field_info(name, id, ft, data.store_payloads, index_options)?;
        data.infos.push(Info::new(fi)?);
        data.fields.insert(key, id);
        id
      },
    };
    let info = &mut data.infos[id];
    if ft.point_dimension_count() != info.field_info.get_point_dimension_count()
      && ft.point_dimension_count() > 0
    {
      let dimensions = ft.point_dimension_count();
      let index_dimensions = ft.point_index_dimension_count();
      let bytes = ft.point_num_bytes();
      info
        .field_info_mut()?
        .set_point_dimensions(dimensions, index_dimensions, bytes)?;
    }
    let dv = *ft.doc_values_type();
    let current = *info.field_info.get_doc_values_type();
    if dv != current && dv != DocValuesType::None {
      if current != DocValuesType::None {
        return Err(LuceneError::illegal_argument(format!(
          "cannot change DocValues type from {} to {} for field \"{}\"",
          dv_name(current),
          dv_name(dv),
          name
        )));
      }
      info.field_info_mut()?.set_doc_values_type(dv)?;
    }
    // Adding another value leaves the field's preparation and cached norm intact.
    Ok((id, data))
  }

  fn create_field_info<FT: IndexableFieldType>(
    name: &str,
    ord: usize,
    ft: &FT,
    store_payloads: bool,
    index_options: IndexOptions,
  ) -> Result<FieldInfo> {
    FieldInfo::new(
      name,
      ord as i32,
      ft.store_term_vectors(),
      ft.omit_norms(),
      store_payloads,
      index_options,
      *ft.doc_values_type(),
      *ft.doc_values_skip_index_type(),
      -1,
      EMPTY_FIELD_ATTRIBUTES.clone(),
      ft.point_dimension_count(),
      ft.point_index_dimension_count(),
      ft.point_num_bytes(),
      ft.vector_dimension(),
      *ft.vector_encoding(),
      *ft.vector_similarity_function(),
      false,
      false,
    )
  }

  fn store_point_values(info: &mut Info, point_value: &BytesRef<&[u8]>) {
    info.point_values.push(point_value.as_byte_slice().to_vec());
  }

  fn store_vector_values<F: IndexableField>(info: &mut Info, field: &F) -> Result<()> {
    let name = field.name();
    let field_info = &info.field_info;
    let dim = field_info.get_vector_dimension() as usize;
    match field_info.get_vector_encoding() {
      VectorEncoding::BYTE(_) => {
        if !matches!(
          field.field_type().vector_encoding(),
          VectorEncoding::BYTE(_)
        ) {
          return Err(LuceneError::illegal_argument(format!(
            "Field [{name}] is not a byte vector field, but the field info is configured for byte vectors"
          )));
        }
        if info.byte_vector.is_some() {
          return Err(LuceneError::illegal_argument(format!(
            "Only one value per field allowed for byte vector field [{name}]"
          )));
        }
        info.byte_vector = Some(
          field
            .byte_vector_value()?
            .get(..dim)
            .ok_or_else(|| LuceneError::illegal_argument("invalid vector dimension"))?
            .to_vec(),
        );
      },
      VectorEncoding::FLOAT32(_) => {
        if !matches!(
          field.field_type().vector_encoding(),
          VectorEncoding::FLOAT32(_)
        ) {
          return Err(LuceneError::illegal_argument(format!(
            "Field [{name}] is not a float vector field, but the field info is configured for float vectors"
          )));
        }
        if info.float_vector.is_some() {
          return Err(LuceneError::illegal_argument(format!(
            "Only one value per field allowed for float vector field [{name}]"
          )));
        }
        info.float_vector = Some(
          field
            .float_vector_value()?
            .get(..dim)
            .ok_or_else(|| LuceneError::illegal_argument("invalid vector dimension"))?
            .to_vec(),
        );
      },
    }
    Ok(())
  }

  fn store_values<F: IndexableField>(info: &mut Info, field: &F) -> Result<()> {
    if let Some(bytes) = field.binary_value()? {
      info
        .stored_values
        .push(StoredValue::Binary(bytes.into_owned()));
    } else if let Some(n) = field.numeric_value()? {
      info.stored_values.push(StoredValue::Number(n));
    } else if let Some(s) = field.string_value()? {
      info.stored_values.push(StoredValue::String(s.into_owned()));
    }
    Ok(())
  }

  fn store_doc_values(
    data: &mut MemoryData,
    id: usize,
    doc_values_type: DocValuesType,
    value: DocValuesValue<'_>,
  ) -> Result<()> {
    let info = &mut data.infos[id];
    let fi = &info.field_info;
    let existing_doc_values_type = *fi.get_doc_values_type();
    if existing_doc_values_type == DocValuesType::None {
      // When adding the first doc values, this fallback uses has_payloads()
      // for both the omit-norms and payload flags.
      info.field_info = Arc::new(FieldInfo::new(
        &fi.name,
        fi.number,
        fi.has_term_vectors(),
        fi.has_payloads(),
        fi.has_payloads(),
        *fi.get_index_options(),
        doc_values_type,
        DocValuesSkipIndexType::None,
        -1,
        fi.attributes(),
        fi.get_point_dimension_count(),
        fi.get_point_index_dimension_count(),
        fi.get_point_num_bytes(),
        fi.get_vector_dimension(),
        *fi.get_vector_encoding(),
        *fi.get_vector_similarity_function(),
        fi.is_soft_deletes_field(),
        fi.is_parent_field(),
      )?);
    } else if existing_doc_values_type != doc_values_type {
      return Err(LuceneError::illegal_argument(format!(
        "Can't add [{}] doc values field [{}], because [{}] doc values field already exists",
        dv_name(doc_values_type),
        fi.name,
        dv_name(existing_doc_values_type)
      )));
    }

    let field_name = &info.field_info.name;
    let duplicate = || {
      LuceneError::illegal_argument(format!(
        "Only one value per field allowed for [{}] doc values field [{}]",
        dv_name(doc_values_type),
        field_name
      ))
    };
    match (doc_values_type, value) {
      (DocValuesType::Numeric | DocValuesType::SortedNumeric, DocValuesValue::Numeric(number)) => {
        let values = info.numeric_producer.dv_long_values.get_mut();
        if doc_values_type == DocValuesType::Numeric && !values.is_empty() {
          return Err(duplicate());
        }
        values.push(
          number
            .to_i64()
            .ok_or_else(|| LuceneError::illegal_argument("expected integer doc value"))?,
        );
      },
      (DocValuesType::Binary | DocValuesType::Sorted, DocValuesValue::Binary(bytes)) => {
        if info.binary_producer.dv_bytes_values_set.is_some() {
          return Err(duplicate());
        }
        info.binary_producer.dv_bytes_values_set = Some(Arc::new(bytes.into_owned()));
      },
      (DocValuesType::SortedSet, DocValuesValue::Binary(bytes)) => {
        let values = &mut info.bytes_ref_hash_producer.dv_bytes_ref_hash_values_set;
        let set = match values {
          Some(set) => set,
          None => values.insert(RwLock::new(SortedBytesRefHash::new(BytesRefHash::new()?))),
        };
        set
          .get_mut()
          .add(&bytes.as_bytes_ref(), &mut data.byte_block_pool)?;
      },
      _ => {
        return Err(LuceneError::unsupported_operation(format!(
          "unknown doc values type [{}]",
          dv_name(doc_values_type)
        )));
      },
    }
    Ok(())
  }

  fn store_term(data: &mut MemoryData, id: usize, term: &BytesRef<&[u8]>) -> Result<()> {
    let info = &mut data.infos[id];
    info.num_tokens += 1;
    let terms = info.terms.get_mut();
    let ord = terms.add(term, &mut data.byte_block_pool)?;
    let slice = &mut terms.hash.bytes_start_array;
    let writer = &mut data.postings_writer;
    let pool = &mut data.sliced_int_block_pool;
    let ord = if ord < 0 {
      let ord = (-ord - 1) as usize;
      writer.reset(slice.end[ord]);
      ord
    } else {
      let ord = ord as usize;
      slice.start[ord] = writer.start_new_slice(pool)?;
      ord
    };
    slice.freq[ord] += 1;
    info.max_term_frequency = info.max_term_frequency.max(slice.freq[ord]);
    info.sum_total_term_freq += 1;
    let pos = info.last_position;
    info.last_position += 1;
    writer.write_int(pos, pool)?; // Assign a position to the unanalyzed binary term.
    if data.store_offsets {
      // A binary term has no source character range. Store two zero offsets.
      writer.write_int(0, pool)?;
      writer.write_int(0, pool)?;
    }
    if data.store_payloads {
      writer.write_int(-1, pool)?; // No payload for a binary term.
    }
    slice.end[ord] = writer.get_current_offset();
    Ok(())
  }

  fn store_terms<S, V>(
    data: &mut MemoryData,
    id: usize,
    stream: &mut S,
    position_increment_gap: i32,
    offset_gap: i32,
    visit: V,
  ) -> Result<()>
  where
    S: TokenStream,
    V: FnOnce(&mut S, StoreTerms<'_>) -> Result<i32>,
  {
    let info = &data.infos[id];
    let mut pos = -1;
    let mut offset = 0;
    if info.num_tokens > 0 {
      pos = info.last_position + position_increment_gap;
      offset = info.last_offset + offset_gap;
    }
    let store_payloads = data.store_payloads;

    let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
      let attributes = stream.get_attribute_source_mut();
      // Check for a term before installing the packed attributes. An
      // empty stream may supply no term attribute, but adding a position
      // or offset attribute can also make the term attribute visible.
      let has_term = attributes.has_attribute(AttributeKey::TermToBytesRef);
      attributes.ensure_packed_token_attributes(&[AttributeKey::PositionIncrement]);
      attributes.ensure_packed_token_attributes(&[AttributeKey::Offset]);
      if store_payloads {
        attributes.ensure_payload_attribute();
      }
      stream.reset()?;
      let pos = visit(
        stream,
        StoreTerms {
          data: &mut *data,
          has_term,
          id,
          pos,
          offset,
        },
      )?;
      stream.end()?;
      let info = &mut data.infos[id];
      if info.num_tokens > 0 {
        info.last_position = pos;
        info.last_offset = stream.get_attribute_source().end_offset()? + offset;
      }
      Ok(())
    }));
    let close_result = catch_unwind(AssertUnwindSafe(|| stream.close()));
    IOUtils::use_or_suppress_caught_result(result, close_result)
  }
}

struct StoreTerms<'a> {
  data: &'a mut MemoryData,
  has_term: bool,
  id: usize,
  pos: i32,
  offset: i32,
}

impl TokenStreamVisitor for StoreTerms<'_> {
  type Output = Result<i32>;

  fn visit<S: TokenStream + ?Sized>(self, stream: &mut S) -> Result<i32> {
    let Self {
      data,
      has_term,
      id,
      mut pos,
      offset,
    } = self;
    let info = &mut data.infos[id];
    let terms = info.terms.get_mut();
    let writer = &mut data.postings_writer;
    let pool = &mut data.sliced_int_block_pool;
    while stream.increment_token()? {
      info.num_tokens += 1;
      let att = stream.get_attribute_source_mut();
      let pos_incr = att.get_position_increment()?;
      if pos_incr == 0 {
        info.num_overlap_tokens += 1;
      }
      pos += pos_incr;
      if !has_term {
        return Err(LuceneError::illegal_argument("missing term attribute"));
      }
      let term = att
        .get_bytes_ref()?
        .ok_or_else(|| LuceneError::illegal_argument("missing term attribute"))?;
      // For debugging, trace each token here with eprintln!("token='{term:?}'").
      let ord = terms.add(term, &mut data.byte_block_pool)?;
      let slice = &mut terms.hash.bytes_start_array;
      let ord = if ord < 0 {
        let ord = (-ord - 1) as usize;
        writer.reset(slice.end[ord]);
        ord
      } else {
        let ord = ord as usize;
        slice.start[ord] = writer.start_new_slice(pool)?;
        ord
      };
      slice.freq[ord] += 1;
      info.max_term_frequency = info.max_term_frequency.max(slice.freq[ord]);
      info.sum_total_term_freq += 1;
      writer.write_int(pos, pool)?;
      if data.store_offsets {
        writer.write_int(att.start_offset()? + offset, pool)?;
        writer.write_int(att.end_offset()? + offset, pool)?;
      }
      if data.store_payloads {
        let payload = att.get_payload()?;
        let payloads = data
          .payloads_bytes_refs
          .as_mut()
          .ok_or_else(|| LuceneError::illegal_state("missing payload storage"))?;
        // Store an index into the shared payload array. Both absent and
        // empty payloads use the sentinel -1 in the postings slice.
        let p_index = match payload {
          Some(bytes) if bytes.length > 0 => payloads.append(bytes)? as i32,
          _ => -1,
        };
        writer.write_int(p_index, pool)?;
      }
      slice.end[ord] = writer.get_current_offset();
    }
    Ok(pos)
  }
}

pub type MemoryIndexSearcher =
  IndexSearcher<IndexReaderContextType<MemoryIndexReader>, MemorySimilarity>;
impl MemoryIndex {
  /// Sets the similarity used for field norms and by subsequently created searchers.
  /// Supply a custom [`Similarity::compute_norm`] implementation to change
  /// how norms are calculated.
  pub fn set_similarity<S: Similarity + ?Sized>(&mut self, similarity: Arc<S>) -> Result<()> {
    if self.frozen {
      return Err(LuceneError::illegal_argument(
        "Cannot set Similarity when MemoryIndex is frozen",
      ));
    }
    let data = &self.data;
    let mut current = data.norm_similarity.write();
    let identity = Arc::as_ptr(&similarity).cast::<()>();
    if current.identity() == identity || Arc::as_ptr(&*current).cast() == identity {
      return Ok(());
    }
    let next = if identity == Arc::as_ptr(get_default_similarity()).cast() {
      Arc::default()
    } else {
      Arc::new(MemorySimilarity {
        inner: SimilarityKind::Custom(Box::new(SimilarityAdapter(similarity))),
      })
    };
    let old = std::mem::replace(&mut *current, next);
    // Invalidate any cached norms, including those used by existing readers.
    for &id in data.fields.values() {
      *data.infos[id].norm.write() = None;
    }
    drop(current);
    drop(old);
    Ok(())
  }

  /// Creates a searcher that can run arbitrary Lucene queries and collect hits.
  /// The searcher uses the similarity configured at the time it is created.
  /// Its reader shares the current document. To add more fields, first drop
  /// the reader and any cursors that hold that document. Use [`reset`](Self::reset)
  /// to start a new document while existing readers continue to use the old one.
  pub fn create_searcher(&self) -> Result<MemoryIndexSearcher> {
    let reader = MemoryIndexReader::new(self.data.clone())?;
    // The searcher retains the reader through its context, keeping it open.
    let mut searcher = IndexSearcher::new_with_executor(
      reader.get_context()?,
      None,
      self.data.norm_similarity.read().clone(),
    )?;
    searcher.set_query_cache(None);
    Ok(searcher)
  }

  /// Prepares the index for concurrent searches by sorting terms, preparing
  /// doc values and points, and computing norms with the current similarity.
  /// The index is marked frozen before preparation begins. Even if preparation
  /// fails, adding fields and changing the similarity require [`Self::reset`].
  pub fn freeze(&mut self) -> Result<()> {
    self.frozen = true;
    let data = &self.data;
    for &id in data.fields.values() {
      data.infos[id].freeze(data)?;
    }
    Ok(())
  }

  /// Matches an arbitrary Lucene query against this index and returns its
  /// relevance score. A miss returns `0.0`. Higher scores indicate better
  /// matches. The collector does not normalize scores to `[0.0, 1.0]`.
  pub fn search<Q: IntoQuery>(&self, query: Q) -> Result<f32> {
    self
      .create_searcher()?
      .search_with_collector_manager(query, &ScoreCollectorManager)
  }
}

struct ScoreCollectorManager;
struct ScoreCollector(f32);
impl CollectorManager for ScoreCollectorManager {
  type C = ScoreCollector;
  type T = f32;
  fn new_collector(&self) -> Result<Self::C> {
    Ok(ScoreCollector(0.0)) // Initially zero for a document that does not match.
  }
  fn reduce(&self, collectors: Vec<Self::C>) -> Result<f32> {
    Ok(collectors.first().map_or(0.0, |c| c.0))
  }
}

impl Collector for ScoreCollector {
  type LeafCollector<'a, IRC>
    = &'a mut Self
  where
    IRC: IndexReaderContext + 'a;
  fn get_leaf_collector<'a, W, IRC, SIM>(
    &'a mut self,
    _context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _weight: Option<&W>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::LeafCollector<'a, IRC>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext,
    W: Weight<IRC, SIM> + ?Sized,
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(self)
  }
  fn score_mode(&self) -> ScoreMode {
    ScoreMode::Complete
  }
}

impl Display for ScoreCollector {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str("MemoryIndex.ScoreCollector")
  }
}

impl LeafCollector for ScoreCollector {
  type CompetitiveIterator<'a> = MemoryPostingsEnum;
  fn collect<SC: Scorable + ?Sized>(&mut self, _doc: i32, scorer: &mut SC) -> Result<()> {
    self.0 = scorer.score()?;
    Ok(())
  }
}

impl MemoryIndex {
  /// Returns a string representation of the index data for debugging.
  ///
  /// This format is experimental.
  pub fn to_string_debug(&self) -> Result<String> {
    let data = &self.data;
    let mut out = String::with_capacity(256);
    let (mut sum_terms, mut sum_positions) = (0, 0);
    for &id in data.fields.values() {
      let info = &data.infos[id];
      let name = &info.field_info.name;
      writeln!(out, "{name}:")?;
      info.sort_terms(&data.byte_block_pool)?;
      let terms = info.terms.read();
      let slice = &terms.hash.bytes_start_array;
      let mut reader = SliceReader::new();
      for i in 0..terms.hash.size() {
        let ord = terms.sorted_id(i as i64)?;
        let term = terms.bytes(ord, &data.byte_block_pool)?;
        let ord = ord as usize;
        write!(
          out,
          "\t'{}':{}: [",
          HexBytes(term.as_byte_slice()),
          slice.freq[ord]
        )?;
        reader.reset(slice.start[ord], slice.end[ord]);
        let pool = &data.sliced_int_block_pool;
        while !reader.end_of_slice() {
          write!(out, "({}", reader.read_int(pool))?;
          if data.store_offsets {
            write!(
              out,
              ", {}, {}",
              reader.read_int(pool),
              reader.read_int(pool)
            )?;
          }
          if let Some(payloads) = &data.payloads_bytes_refs {
            let index = reader.read_int(pool);
            if index >= 0 {
              write!(
                out,
                ", {}",
                HexBytes(payloads.get(index as usize)?.as_bytes_ref().as_byte_slice())
              )?;
            }
          }
          out.push(')');
          if !reader.end_of_slice() {
            out.push_str(", ");
          }
        }
        out.push_str("]\n");
      }
      writeln!(
        out,
        "\tterms={}, positions={}",
        terms.hash.size(),
        info.num_tokens
      )?;
      sum_terms += terms.hash.size();
      sum_positions += info.num_tokens;
    }
    write!(
      out,
      "\nfields={}, terms={sum_terms}, positions={sum_positions}",
      data.fields.len()
    )?;
    Ok(out)
  }
}

struct HexBytes<'a>(&'a [u8]);
impl Display for HexBytes<'_> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str("[")?;
    for (i, b) in self.0.iter().enumerate() {
      if i > 0 {
        f.write_str(" ")?;
      }
      write!(f, "{b:x}")?;
    }
    f.write_str("]")
  }
}

#[derive(Clone)]
enum StoredValue {
  Binary(BytesRef<Vec<u8>>),
  Number(Number),
  String(String),
}

enum SortedIds {
  Current,
  BeforeRehash(Vec<i32>),
}

struct SortedBytesRefHash<B> {
  hash: BytesRefHash<B>,
  /// Term IDs in ascending order of term text, computed on demand.
  sorted_ids: Option<SortedIds>,
}

impl<B: BytesStartArray> SortedBytesRefHash<B> {
  fn new(hash: BytesRefHash<B>) -> Self {
    Self {
      hash,
      sorted_ids: None,
    }
  }

  fn add<BS: ByteSource>(&mut self, bytes: &BytesRef<BS>, pool: &mut ByteBlockPool) -> Result<i32> {
    let sorted_ids = &mut self.sorted_ids;
    self.hash.add_with_rehash(bytes, pool, |ids| {
      // Preserve the original sorted view when the hash grows.
      if matches!(sorted_ids, Some(SortedIds::Current)) {
        *sorted_ids = Some(SortedIds::BeforeRehash(ids));
      }
    })
  }

  fn sort(lock: &RwLock<Self>, pool: &ByteBlockPool) -> Result<()> {
    if lock.read().sorted_ids.is_some() {
      return Ok(());
    }
    let mut state = lock.write();
    if state.sorted_ids.is_none() {
      state.hash.sort(pool)?;
      state.sorted_ids = Some(SortedIds::Current);
    }
    Ok(())
  }

  fn sorted_id(&self, ord: i64) -> Result<i32> {
    let ids = match &self.sorted_ids {
      Some(SortedIds::Current) => &self.hash.ids,
      Some(SortedIds::BeforeRehash(ids)) => ids,
      None => return Err(LuceneError::illegal_state("term hash has not been sorted")),
    };
    let id = ids.get(ord as usize).copied().ok_or_else(|| {
      LuceneError::array_index_out_of_bounds(format!(
        "ordinal {ord} out of bounds for sorted IDs of length {}",
        ids.len()
      ))
    })?;
    if id < 0 || id as usize >= self.hash.size() {
      return Err(LuceneError::array_index_out_of_bounds(format!(
        "term ID {id} out of bounds for hash of size {}",
        self.hash.size()
      )));
    }
    Ok(id)
  }

  fn bytes<'a>(&self, id: i32, pool: &'a ByteBlockPool) -> Result<BytesRef<&'a [u8]>> {
    Ok(BytesRefBlockPool::new().borrow_bytes_ref(self.hash.byte_start(id)?, pool))
  }
}

/// Index data for one field, including the tokenized terms and their positions.
struct Info {
  field_info: Arc<FieldInfo>,
  norm: RwLock<Option<i64>>,
  /// Maps each term to its positions. The hash owns the parallel slice array.
  // Despite its name, this is a hash, distinct from the Terms reader trait.
  terms: RwLock<SortedBytesRefHash<SliceByteStartArray>>,
  /// Number of tokens added to this field.
  num_tokens: i32,
  /// Number of overlapping tokens in this field.
  num_overlap_tokens: i32,
  sum_total_term_freq: i64,
  max_term_frequency: i32,
  /// Last position encountered, for fields with multiple values.
  last_position: i32,
  /// Last offset encountered, for fields with multiple values.
  last_offset: i32,
  bytes_ref_hash_producer: BytesRefHashDocValuesProducer,
  binary_producer: BinaryDocValuesProducer,
  numeric_producer: NumericDocValuesProducer,
  // Initialization also marks the doc values as prepared.
  prepared_points: OnceLock<PreparedPoints>,
  stored_values: Vec<StoredValue>,
  point_values: Vec<Vec<u8>>,
  /// The float vector for this field. The vector count is zero or one.
  float_vector: Option<Vec<f32>>,
  /// The byte vector for this field. The vector count is zero or one.
  byte_vector: Option<Vec<u8>>,
}

// Readers share Info. Sort point ordinals so the packed values can stay in place.
#[derive(Default)]
struct PreparedPoints {
  points: Vec<usize>,
  min_packed_value: Vec<u8>,
  max_packed_value: Vec<u8>,
}

impl Info {
  // A previously opened reader retains its FieldInfos.
  fn field_info_mut(&mut self) -> Result<&mut FieldInfo> {
    if Arc::get_mut(&mut self.field_info).is_none() {
      self.field_info = Arc::new(copy_field_info(&self.field_info)?);
    }
    Arc::get_mut(&mut self.field_info)
      .ok_or_else(|| LuceneError::illegal_state("shared field info during indexing"))
  }

  fn new(fi: FieldInfo) -> Result<Self> {
    Ok(Self {
      field_info: Arc::new(fi),
      norm: RwLock::new(None),
      terms: RwLock::new(SortedBytesRefHash::new(
        BytesRefHash::from_bytes_start_array(
          DEFAULT_CAPACITY,
          SliceByteStartArray::new(DEFAULT_CAPACITY),
        )?,
      )),
      num_tokens: 0,
      num_overlap_tokens: 0,
      sum_total_term_freq: 0,
      max_term_frequency: 0,
      last_position: 0,
      last_offset: 0,
      bytes_ref_hash_producer: BytesRefHashDocValuesProducer::default(),
      binary_producer: BinaryDocValuesProducer::default(),
      numeric_producer: NumericDocValuesProducer::default(),
      prepared_points: OnceLock::new(),
      stored_values: Vec::new(),
      point_values: Vec::new(),
      float_vector: None,
      byte_vector: None,
    })
  }

  fn freeze(&self, data: &MemoryData) -> Result<()> {
    self.sort_terms(&data.byte_block_pool)?;
    self.prepare_doc_values_and_point_values(&data.byte_block_pool)?;
    self.get_norm_doc_values(data)?;
    Ok(())
  }

  /// Sorts hashed terms in ascending order, reusing the hash's storage. Many
  /// queries need no sorted view at all, so defer this work until the first
  /// request. Even when a sorted view is needed, hashing followed by sorting
  /// and binary search saves time and space compared with maintaining an
  /// ordered map. Such a map would simplify the implementation. More
  /// sophisticated alternatives include tries (prefix trees).
  fn sort_terms(&self, pool: &ByteBlockPool) -> Result<()> {
    SortedBytesRefHash::sort(&self.terms, pool)
  }

  fn prepare_doc_values_and_point_values(&self, pool: &ByteBlockPool) -> Result<&PreparedPoints> {
    if let Some(points) = self.prepared_points.get() {
      return Ok(points);
    }
    let dv_type = *self.field_info.get_doc_values_type();
    if matches!(
      dv_type,
      DocValuesType::Numeric | DocValuesType::SortedNumeric
    ) {
      self.numeric_producer.prepare_for_usage();
    }
    if dv_type == DocValuesType::SortedSet {
      self.bytes_ref_hash_producer.prepare_for_usage(pool)?;
    }
    Ok(self.prepared_points.get_or_init(|| {
      let mut values = PreparedPoints::default();
      let points = &self.point_values;
      if let Some(first) = points.first() {
        values.points = (0..points.len()).collect();
        let num_dimensions = self.field_info.get_point_dimension_count();
        let width = self.field_info.get_point_num_bytes();
        if num_dimensions == 1 {
          // PointInSetQuery's merge visitor expects increasing values in one
          // dimension. Visiting them out of order would cause missed matches.
          values
            .points
            .sort_unstable_by(|&a, &b| points[a].cmp(&points[b]));
          values.min_packed_value = points[values.points[0]].clone();
          values.max_packed_value = points[values.points[points.len() - 1]].clone();
        } else {
          values.min_packed_value = first.clone();
          values.max_packed_value = first.clone();
          for point in points {
            for ((value, min), max) in point
              .chunks_exact(width)
              .zip(values.min_packed_value.chunks_exact_mut(width))
              .zip(values.max_packed_value.chunks_exact_mut(width))
            {
              if *value < *min {
                min.copy_from_slice(value);
              }
              if *value > *max {
                max.copy_from_slice(value);
              }
            }
          }
        }
      }
      values
    }))
  }

  fn get_norm_doc_values(&self, data: &MemoryData) -> Result<MemoryDocValuesIterator<i64>> {
    let similarity = {
      let current = data.norm_similarity.read();
      if let Some(value) = *self.norm.read() {
        return Ok(MemoryIndex::numeric_doc_values(value));
      }
      current.clone()
    };
    let state = FieldInvertState::with_states(
      LATEST.major,
      &self.field_info.name,
      *self.field_info.get_index_options(),
      self.last_position,
      self.num_tokens,
      self.num_overlap_tokens,
      0,
      self.max_term_frequency,
      self.terms.read().hash.size() as i32,
    );
    let value = similarity.compute_norm(&state)?;
    *self.norm.write() = Some(value);
    Ok(MemoryIndex::numeric_doc_values(value))
  }
}

// Supporting types for the single-document index.

// The doc values implementations share the same one-document iterator.
// Each implementation stores the field's value in T.
pub struct MemoryDocValuesIterator<T> {
  doc: i32,
  ord: usize,
  value: T,
}

impl<T> MemoryDocValuesIterator<T> {
  fn new(value: T) -> Self {
    Self {
      doc: -1,
      ord: 0,
      value,
    }
  }
}

impl<T> DocIdSetIteratorExtensions for MemoryDocValuesIterator<T> {}
impl<T> BitSetIteratorAccess for MemoryDocValuesIterator<T> {}
impl<T> DocIdSetIterator for MemoryDocValuesIterator<T> {
  fn advance(&mut self, target: i32) -> Result<i32> {
    self.doc = target;
    Ok(self.doc_id())
  }
  fn next_doc(&mut self) -> Result<i32> {
    self.doc = self.doc.saturating_add(1);
    Ok(self.doc_id())
  }
  fn doc_id(&self) -> i32 {
    if self.doc > 0 { NO_MORE_DOCS } else { self.doc }
  }
  fn cost(&self) -> Result<i64> {
    Ok(1)
  }
}

impl<T> DocValuesIterator for MemoryDocValuesIterator<T> {
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    self.ord = 0;
    Ok(self.advance(target)? == target)
  }
}

impl MemoryIndex {
  fn numeric_doc_values<T>(value: T) -> MemoryDocValuesIterator<T> {
    MemoryDocValuesIterator::new(value)
  }

  fn sorted_doc_values(
    value: Arc<BytesRef<Vec<u8>>>,
  ) -> MemoryDocValuesIterator<Arc<BytesRef<Vec<u8>>>> {
    MemoryDocValuesIterator::new(value)
  }

  fn sorted_set_doc_values(field: MemoryField) -> MemoryDocValuesIterator<MemoryField> {
    MemoryDocValuesIterator::new(field)
  }
}

impl SortedNumericDocValues for MemoryDocValuesIterator<(MemoryField, usize)> {
  type NumericDocValues = MemoryDocValuesIterator<i64>;
  fn next_value(&mut self) -> Result<i64> {
    let ord = self.ord;
    self.ord += 1;
    Ok(self.value.0.info().numeric_producer.dv_long_values.read()[ord])
  }
  fn doc_value_count(&mut self) -> Result<i32> {
    Ok(self.value.1 as i32)
  }
}

impl NumericDocValues for MemoryDocValuesIterator<i64> {
  fn long_value(&mut self) -> Result<i64> {
    Ok(self.value)
  }
}

impl BinaryDocValues for MemoryDocValuesIterator<Arc<BytesRef<Vec<u8>>>> {
  type Value<'a> = &'a BytesRef<Vec<u8>>;
  fn binary_value(&self) -> Result<Self::Value<'_>> {
    Ok(self.value.as_ref())
  }
}

impl SortedDocValues for MemoryDocValuesIterator<Arc<BytesRef<Vec<u8>>>> {
  type OrdValue<'a> = &'a BytesRef<Vec<u8>>;
  fn ord_value(&mut self) -> Result<i32> {
    Ok(0)
  }
  fn lookup_ord(&mut self, _ord: i32) -> Result<Self::OrdValue<'_>> {
    self.binary_value()
  }
  fn get_value_count(&self) -> Result<i32> {
    Ok(1)
  }
  type TermsEnum<'a> = SortedDocValuesTermsEnum<&'a mut Self>;
  fn terms_enum(&mut self) -> Result<Self::TermsEnum<'_>> {
    SortedDocValues::default_terms_enum(self)
  }
}

impl SortedSetDocValues for MemoryDocValuesIterator<MemoryField> {
  type SortedDocValues = MemoryDocValuesIterator<Arc<BytesRef<Vec<u8>>>>;
  type OrdValue<'a> = BytesRef<&'a [u8]>;
  fn next_ord(&mut self) -> Result<i64> {
    let ord = self.ord;
    self.ord += 1;
    Ok(ord as i64)
  }
  fn doc_value_count(&mut self) -> Result<i32> {
    Ok(self.get_value_count()? as i32)
  }
  fn lookup_ord(&mut self, ord: i64) -> Result<Self::OrdValue<'_>> {
    let set = self
      .value
      .info()
      .bytes_ref_hash_producer
      .dv_bytes_ref_hash_values_set
      .as_ref()
      .ok_or_else(|| LuceneError::illegal_state("missing sorted set"))?
      .read();
    let id = set.sorted_id(ord)?;
    set.bytes(id, &self.value.data.byte_block_pool)
  }
  fn get_value_count(&self) -> Result<i64> {
    Ok(
      self
        .value
        .info()
        .bytes_ref_hash_producer
        .dv_bytes_ref_hash_values_set
        .as_ref()
        .map_or(0, |set| set.read().hash.size() as i64),
    )
  }
  type TermsEnum<'a> = SortedSetDocValuesTermsEnum<&'a mut Self>;
  fn terms_enum(&mut self) -> Result<Self::TermsEnum<'_>> {
    SortedSetDocValues::default_terms_enum(self)
  }
}

#[derive(Default)]
struct BinaryDocValuesProducer {
  dv_bytes_values_set: Option<Arc<BytesRef<Vec<u8>>>>,
}

#[derive(Default)]
struct BytesRefHashDocValuesProducer {
  dv_bytes_ref_hash_values_set: Option<RwLock<SortedBytesRefHash<DirectBytesStartArray>>>,
}

impl BytesRefHashDocValuesProducer {
  fn prepare_for_usage(&self, pool: &ByteBlockPool) -> Result<()> {
    if let Some(set) = &self.dv_bytes_ref_hash_values_set {
      SortedBytesRefHash::sort(set, pool)?;
    }
    Ok(())
  }
}

#[derive(Default)]
struct NumericDocValuesProducer {
  dv_long_values: RwLock<Vec<i64>>,
}

impl NumericDocValuesProducer {
  fn prepare_for_usage(&self) {
    self.dv_long_values.write().sort_unstable();
  }
}

/// Search support for Lucene, implementing the leaf and index reader contracts.
pub struct MemoryIndexReader {
  base: IndexReaderBase,
  fields: MemoryFields,
  field_infos: Arc<FieldInfos>,
  metadata: LeafMetaData,
}

impl MemoryIndexReader {
  fn new(data: Arc<MemoryData>) -> Result<Self> {
    let mut infos = Vec::with_capacity(data.infos.len());
    for &id in data.fields.values() {
      let info = &data.infos[id];
      info.prepare_doc_values_and_point_values(&data.byte_block_pool)?;
      infos.push(info.field_info.clone());
    }
    Ok(Self {
      // Keep the shared reader machinery to a minimum.
      base: IndexReaderBase::new(),
      fields: MemoryFields::new(data),
      field_infos: Arc::new(FieldInfos::new(infos)?),
      metadata: LeafMetaData::new(LATEST.major, Some(LATEST.clone()), None, false)?,
    })
  }

  fn norm_info(&self, name: &str) -> Option<&Info> {
    let id = self.fields.field_id(name)?;
    let info = &self.fields.data.infos[id];
    (!info.field_info.omits_norms()).then_some(info)
  }

  fn get_info_for_expected_doc_values_type(
    &self,
    name: &str,
    dv: DocValuesType,
  ) -> Option<MemoryField> {
    if dv == DocValuesType::None {
      return None;
    }
    self
      .fields
      .field(name)
      .filter(|f| *f.info().field_info.get_doc_values_type() == dv)
  }

  fn get_sorted_doc_values_for_type(
    &self,
    field: &str,
    doc_values_type: DocValuesType,
  ) -> Option<<Self as LeafReader>::SortedDocValues> {
    let field = self.get_info_for_expected_doc_values_type(field, doc_values_type)?;
    let value = field.info().binary_producer.dv_bytes_values_set.clone()?;
    Some(MemoryIndex::sorted_doc_values(value))
  }
}

impl Display for MemoryIndexReader {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str("MemoryIndexReader")
  }
}

impl LeafReader for MemoryIndexReader {
  type Bits = DummyBits;
  fn get_live_docs(&self) -> Result<Option<Self::Bits>> {
    Ok(None)
  }

  fn get_field_infos(&self) -> Result<Arc<FieldInfos>> {
    Ok(self.field_infos.clone())
  }

  type NumericDocValues = MemoryDocValuesIterator<i64>;
  fn get_numeric_doc_values(&self, field: &str) -> Result<Option<Self::NumericDocValues>> {
    Ok(
      self
        .get_info_for_expected_doc_values_type(field, DocValuesType::Numeric)
        .and_then(|f| {
          f.info()
            .numeric_producer
            .dv_long_values
            .read()
            .first()
            .copied()
        })
        .map(MemoryIndex::numeric_doc_values),
    )
  }
  type BinaryDocValues = MemoryDocValuesIterator<Arc<BytesRef<Vec<u8>>>>;
  fn get_binary_doc_values(&self, field: &str) -> Result<Option<Self::BinaryDocValues>> {
    // Expose the single sorted value as binary.
    Ok(self.get_sorted_doc_values_for_type(field, DocValuesType::Binary))
  }

  type SortedDocValues = MemoryDocValuesIterator<Arc<BytesRef<Vec<u8>>>>;
  fn get_sorted_doc_values(&self, field: &str) -> Result<Option<Self::SortedDocValues>> {
    Ok(self.get_sorted_doc_values_for_type(field, DocValuesType::Sorted))
  }

  type SortedNumericDocValues = MemoryDocValuesIterator<(MemoryField, usize)>;
  fn get_sorted_numeric_doc_values(
    &self,
    field: &str,
  ) -> Result<Option<Self::SortedNumericDocValues>> {
    let Some(field) =
      self.get_info_for_expected_doc_values_type(field, DocValuesType::SortedNumeric)
    else {
      return Ok(None);
    };
    let count = field.info().numeric_producer.dv_long_values.read().len();
    Ok(Some(MemoryIndex::numeric_doc_values((field, count))))
  }
  type SortedSetDocValues = MemoryDocValuesIterator<MemoryField>;
  fn get_sorted_set_doc_values(&self, field: &str) -> Result<Option<Self::SortedSetDocValues>> {
    Ok(
      self
        .get_info_for_expected_doc_values_type(field, DocValuesType::SortedSet)
        .map(MemoryIndex::sorted_set_doc_values),
    )
  }
  type DocValuesSkipper = DummyDocValuesSkipper;
  fn get_doc_values_skipper(&self, _field: &str) -> Result<Option<Self::DocValuesSkipper>> {
    // Skipping is unnecessary on a one-document index.
    Ok(None)
  }
  type PointValues = MemoryIndexPointValues;
  fn get_point_values(&self, field: &str) -> Result<Option<Self::PointValues>> {
    Ok(
      self
        .fields
        .field(field)
        .filter(|f| !f.info().point_values.is_empty())
        .map(MemoryIndexPointValues),
    )
  }
  type FloatVectorValues = MemoryFloatVectorValues;
  fn get_float_vector_values(&self, field: &str) -> Result<Option<Self::FloatVectorValues>> {
    Ok(
      self
        .fields
        .field(field)
        .filter(|f| f.info().float_vector.is_some())
        .map(MemoryFloatVectorValues),
    )
  }
  type ByteVectorValues = MemoryByteVectorValues;
  fn get_byte_vector_values(&self, field: &str) -> Result<Option<Self::ByteVectorValues>> {
    Ok(
      self
        .fields
        .field(field)
        .filter(|f| f.info().byte_vector.is_some())
        .map(MemoryByteVectorValues),
    )
  }
  fn search_nearest_vectors_f32<B, K, TV>(
    &self,
    _field: &str,
    _target: TV,
    _knn_collector: &mut K,
    _accept_docs: Option<B>,
  ) -> Result<()>
  where
    B: Bits,
    K: KnnCollector,
    TV: Into<Vec<f32>>,
  {
    Ok(())
  }
  fn search_nearest_vectors_u8<B, K, TV>(
    &self,
    _field: &str,
    _target: TV,
    _knn_collector: &mut K,
    _accept_docs: Option<B>,
  ) -> Result<()>
  where
    B: Bits,
    K: KnnCollector,
    TV: Into<Vec<u8>>,
  {
    Ok(())
  }
  fn check_integrity(&self) -> Result<()> {
    // No-op.
    Ok(())
  }
  type Terms = MemoryField;
  fn terms(&self, field: &str) -> Result<Option<Self::Terms>> {
    self.fields.terms(field)
  }
  type NormNumericDocValues = MemoryDocValuesIterator<i64>;
  fn get_norm_values(&self, field: &str) -> Result<Option<Self::NormNumericDocValues>> {
    self
      .norm_info(field)
      .map(|info| info.get_norm_doc_values(&self.fields.data))
      .transpose()
  }
  fn get_metadata(&self) -> Result<&LeafMetaData> {
    Ok(&self.metadata)
  }
  type CacheHelper = DummyCacheHelper;
  fn get_core_cache_helper(&self) -> Result<Option<Self::CacheHelper>> {
    Ok(None)
  }
}

pub struct MemoryFields {
  data: Arc<MemoryData>,
  names: OnceLock<Vec<String>>,
}

impl Clone for MemoryFields {
  fn clone(&self) -> Self {
    Self::new(self.data.clone())
  }
}
#[derive(Clone)]
pub struct MemoryField {
  data: Arc<MemoryData>,
  id: usize,
}

impl MemoryField {
  fn info(&self) -> &Info {
    &self.data.infos[self.id]
  }
  fn prepared_points(&self) -> Result<&PreparedPoints> {
    self
      .info()
      .prepared_points
      .get()
      .ok_or_else(|| LuceneError::illegal_state("point values are not prepared"))
  }
}

impl MemoryFields {
  fn new(data: Arc<MemoryData>) -> Self {
    Self {
      data,
      names: OnceLock::new(),
    }
  }

  fn field(&self, name: &str) -> Option<MemoryField> {
    self.field_id(name).map(|id| MemoryField {
      data: self.data.clone(),
      id,
    })
  }

  fn field_id(&self, name: &str) -> Option<usize> {
    self
      .data
      .fields
      .get(&name.encode_utf16().collect::<Vec<_>>())
      .copied()
  }
}

impl Fields for MemoryFields {
  type FieldIter<'a> = VecIter<'a, String>;
  fn iterator(&self) -> Result<Self::FieldIter<'_>> {
    let names = self.names.get_or_init(|| {
      self
        .data
        .fields
        .values()
        .map(|&id| &self.data.infos[id])
        .filter(|info| info.num_tokens > 0)
        .map(|info| info.field_info.name.clone())
        .collect()
    });
    Ok(names.iter_ext())
  }
  type Terms = MemoryField;
  fn terms(&self, name: &str) -> Result<Option<MemoryField>> {
    Ok(self.field(name).filter(|f| f.info().num_tokens > 0))
  }
  fn size(&self) -> Result<i32> {
    Ok(
      self
        .data
        .infos
        .iter()
        .filter(|info| info.num_tokens > 0)
        .count() as i32,
    )
  }
}

impl Terms for MemoryField {
  type TermsEnum = MemoryTermsEnum;
  fn iterator(&self) -> Result<Self::TermsEnum> {
    MemoryTermsEnum::new(self.clone())
  }
  fn size(&self) -> Result<i64> {
    Ok(self.info().terms.read().hash.size() as i64)
  }
  fn get_sum_total_term_freq(&self) -> Result<i64> {
    Ok(self.info().sum_total_term_freq)
  }
  fn get_sum_doc_freq(&self) -> Result<i64> {
    // Each term has a document frequency of one.
    self.size()
  }
  fn get_doc_count(&self) -> Result<i32> {
    Ok(i32::from(self.size()? > 0))
  }
  fn has_freqs(&self) -> bool {
    true
  }
  fn has_offsets(&self) -> bool {
    self.data.store_offsets
  }
  fn has_positions(&self) -> bool {
    true
  }
  fn has_payloads(&self) -> bool {
    self.data.store_payloads
  }
  type IntersectIter = FilteredTermsEnum<MemoryTermsEnum, AutomatonTermsEnum>;
  fn intersect(
    &self,
    compiled: &CompiledAutomaton,
    start_term: Option<&BytesRef<Vec<u8>>>,
  ) -> Result<Self::IntersectIter> {
    self.default_intersect(compiled, start_term)
  }
}

pub struct MemoryTermsEnum {
  field: MemoryField,
  term_upto: i32,
  br: Option<BytesRefBlockPoolPosition>,
  attributes: Attributes,
}

impl MemoryTermsEnum {
  fn new(field: MemoryField) -> Result<Self> {
    let terms_enum = Self {
      field,
      br: None,
      term_upto: -1,
      attributes: Attributes::default(),
    };
    terms_enum
      .field
      .info()
      .sort_terms(&terms_enum.field.data.byte_block_pool)?;
    Ok(terms_enum)
  }

  fn binary_search<B: ByteSource>(&mut self, term: &BytesRef<B>) -> Result<i32> {
    let terms = self.field.info().terms.read();
    let pool = &self.field.data.byte_block_pool;
    let mut low = 0_i32;
    let mut high = terms.hash.size() as i32 - 1;
    while low <= high {
      let mid = (low.wrapping_add(high) as u32 >> 1) as i32;
      let id = terms.sorted_id(i64::from(mid))?;
      self.br = Some(terms.hash.get(id, pool)?);
      match self.term_ref().compare_to(term) {
        std::cmp::Ordering::Less => low = mid + 1,
        std::cmp::Ordering::Greater => high = mid - 1,
        std::cmp::Ordering::Equal => return Ok(mid),
      }
    }
    debug_assert_ne!(self.term_ref().compare_to(term), std::cmp::Ordering::Equal);
    Ok(low.wrapping_add(1).wrapping_neg())
  }

  fn load_term(&mut self) -> Result<()> {
    let terms = self.field.info().terms.read();
    let id = terms.sorted_id(i64::from(self.term_upto))?;
    self.br = Some(terms.hash.get(id, &self.field.data.byte_block_pool)?);
    Ok(())
  }

  fn term_ref(&self) -> BytesRef<&[u8]> {
    let Some(position) = &self.br else {
      return BytesRef {
        bytes: &[],
        offset: 0,
        length: 0,
      };
    };
    let block = self
      .field
      .data
      .byte_block_pool
      .get_buffer(position.block_index);
    BytesRef {
      bytes: block.as_slice(),
      offset: position.offset,
      length: position.length,
    }
  }
}

impl BytesRefIterator for MemoryTermsEnum {
  type Value<'a> = BytesRef<&'a [u8]>;
  fn next(&mut self) -> Result<Option<Self::Value<'_>>> {
    self.term_upto = self.term_upto.wrapping_add(1);
    if i64::from(self.term_upto) >= self.field.size()? {
      return Ok(None);
    }
    self.load_term()?;
    Ok(Some(self.term_ref()))
  }
}

impl TermsEnum for MemoryTermsEnum {
  type AttributeSource<'a> = &'a Attributes;
  type AttributeSourceMut<'a> = &'a mut Attributes;
  fn attributes(&self) -> Result<&Attributes> {
    Ok(&self.attributes)
  }
  fn attributes_mut(&mut self) -> Result<&mut Attributes> {
    Ok(&mut self.attributes)
  }
  fn seek_exact<B: ByteSource>(&mut self, term: &BytesRef<B>) -> Result<bool> {
    self.term_upto = self.binary_search(term)?;
    Ok(self.term_upto >= 0)
  }

  fn seek_ceil<B: ByteSource>(&mut self, term: &BytesRef<B>) -> Result<SeekStatus> {
    self.term_upto = self.binary_search(term)?;
    if self.term_upto < 0 {
      // No exact match. Choose the successor.
      self.term_upto = self.term_upto.wrapping_neg().wrapping_sub(1);
      if i64::from(self.term_upto) >= self.field.size()? {
        return Ok(SeekStatus::End);
      }
      self.load_term()?;
      Ok(SeekStatus::NotFound)
    } else {
      Ok(SeekStatus::Found)
    }
  }

  fn seek_exact_with_ord(&mut self, ord: i64) -> Result<()> {
    debug_assert!(ord < self.field.size()?);
    self.term_upto = ord as i32;
    self.load_term()
  }
  fn term(&self) -> Result<Self::Value<'_>> {
    Ok(self.term_ref())
  }
  fn ord(&self) -> Result<i64> {
    Ok(i64::from(self.term_upto))
  }
  fn doc_freq(&mut self) -> Result<i32> {
    Ok(1)
  }
  fn total_term_freq(&mut self) -> Result<i64> {
    let terms = self.field.info().terms.read();
    let id = terms.sorted_id(i64::from(self.term_upto))? as usize;
    Ok(terms.hash.bytes_start_array.freq[id] as i64)
  }
  type PostingsEnum = MemoryPostingsEnum;
  fn postings_with_flags(
    &mut self,
    reuse: Option<Self::PostingsEnum>,
    _flags: i32,
  ) -> Result<Self::PostingsEnum> {
    let mut postings = reuse.unwrap_or_else(|| MemoryPostingsEnum::new(self.field.data.clone()));
    let terms = self.field.info().terms.read();
    let ord = terms.sorted_id(i64::from(self.term_upto))? as usize;
    let slice = &terms.hash.bytes_start_array;
    postings.data.clone_from(&self.field.data);
    postings.reset(slice.start[ord], slice.end[ord], slice.freq[ord]);
    Ok(postings)
  }
  type ImpactsEnum = SlowImpactsEnum<MemoryPostingsEnum>;
  fn impacts(&mut self, flags: i32) -> Result<Self::ImpactsEnum> {
    Ok(SlowImpactsEnum::new(self.postings_with_flags(None, flags)?))
  }
  fn seek_exact_with_state<B: ByteSource>(
    &mut self,
    _term: &BytesRef<B>,
    state: &TermStateEnum,
  ) -> Result<()> {
    let TermStateEnum::Ord(state) = state else {
      return Err(LuceneError::illegal_argument("expected OrdTermState"));
    };
    self.seek_exact_with_ord(state.ord)
  }
  fn term_state(&mut self) -> Result<TermStateEnum> {
    Ok(TermStateEnum::Ord(OrdTermState {
      ord: i64::from(self.term_upto),
    }))
  }
  type PreparedSeek<B: ByteSource> = SeekExact;
  fn prepare_seek_exact<B: ByteSource>(
    &mut self,
    _text: &BytesRef<B>,
  ) -> Result<Option<SeekExact>> {
    Ok(Some(SeekExact))
  }
}

pub struct MemoryPostingsEnum {
  data: Arc<MemoryData>,
  slice_reader: SliceReader,
  pos_upto: i32, // Used for assertions.
  has_next: bool,
  doc: i32,
  freq: i32,
  start_offset: i32,
  end_offset: i32,
  payload_index: i32,
}

impl MemoryPostingsEnum {
  fn new(data: Arc<MemoryData>) -> Self {
    Self {
      data,
      slice_reader: SliceReader::new(),
      pos_upto: 0,
      has_next: false,
      doc: -1,
      freq: 0,
      start_offset: 0,
      end_offset: 0,
      payload_index: -1,
    }
  }
  fn reset(&mut self, start: i32, end: i32, freq: i32) {
    self.slice_reader.reset(start, end);
    self.pos_upto = 0; // Used for assertions.
    self.has_next = true;
    self.doc = -1;
    self.freq = freq;
    self.payload_index = -1;
  }
}

impl DocIdSetIteratorExtensions for MemoryPostingsEnum {}
impl BitSetIteratorAccess for MemoryPostingsEnum {}
impl DocIdSetIterator for MemoryPostingsEnum {
  fn doc_id(&self) -> i32 {
    self.doc
  }
  fn next_doc(&mut self) -> Result<i32> {
    if self.has_next {
      self.has_next = false;
      self.doc = 0;
    } else {
      self.doc = NO_MORE_DOCS;
    }
    Ok(self.doc)
  }
  fn advance(&mut self, target: i32) -> Result<i32> {
    self.slow_advance(target)
  }
  fn cost(&self) -> Result<i64> {
    Ok(1)
  }
}

impl PostingsEnum for MemoryPostingsEnum {
  fn freq(&mut self) -> Result<i32> {
    Ok(self.freq)
  }
  fn next_position(&mut self) -> Result<i32> {
    self.pos_upto += 1;
    debug_assert!(self.pos_upto <= self.freq);
    debug_assert!(
      !self.slice_reader.end_of_slice(),
      "stores offsets {}",
      self.start_offset
    );
    let pool = &self.data.sliced_int_block_pool;
    let pos = self.slice_reader.read_int(pool);
    if self.data.store_offsets {
      // The position has already been read. The next two integers are offsets.
      self.start_offset = self.slice_reader.read_int(pool);
      self.end_offset = self.slice_reader.read_int(pool);
    }
    if self.data.store_payloads {
      self.payload_index = self.slice_reader.read_int(pool);
    }
    Ok(pos)
  }
  fn start_offset(&self) -> Result<i32> {
    Ok(self.start_offset)
  }
  fn end_offset(&self) -> Result<i32> {
    Ok(self.end_offset)
  }
  fn get_payload(&self) -> Result<Option<BytesRefValueEnum<'_>>> {
    // Payload storage exists only when enabled. Read directly from it
    // without a separate payload builder for each postings iterator.
    if self.payload_index < 0 {
      return Ok(None);
    }
    self
      .data
      .payloads_bytes_refs
      .as_ref()
      .map(|p| p.get(self.payload_index as usize))
      .transpose()
  }
}

#[derive(Clone)]
pub struct MemoryIndexPointValues(MemoryField);
impl PointValues for MemoryIndexPointValues {
  type PointTree = Self;
  fn get_point_tree(&self) -> Result<Self> {
    Ok(self.clone())
  }
  fn get_min_packed_value(&self) -> Result<Option<Cow<'_, [u8]>>> {
    let min = &self.0.prepared_points()?.min_packed_value;
    Ok((!min.is_empty()).then_some(Cow::Borrowed(min.as_slice())))
  }
  fn get_max_packed_value(&self) -> Result<Option<Cow<'_, [u8]>>> {
    let max = &self.0.prepared_points()?.max_packed_value;
    Ok((!max.is_empty()).then_some(Cow::Borrowed(max.as_slice())))
  }
  fn get_num_dimensions(&self) -> Result<usize> {
    Ok(self.0.info().field_info.get_point_dimension_count())
  }
  fn get_num_index_dimensions(&self) -> Result<usize> {
    self.get_num_dimensions()
  }
  fn get_bytes_per_dimension(&self) -> Result<usize> {
    Ok(self.0.info().field_info.get_point_num_bytes())
  }
  fn size(&self) -> Result<usize> {
    Ok(self.0.info().point_values.len())
  }
  fn get_doc_count(&self) -> Result<i32> {
    Ok(1)
  }
}

impl TryClone for MemoryIndexPointValues {
  fn try_clone(&self) -> Result<Self> {
    Ok(self.clone())
  }
}

impl PointTree for MemoryIndexPointValues {
  type MutablePointTree =
    crate::core::codecs::dummy::dummy_mutable_point_tree::DummyMutablePointTree;
  fn move_to_child(&mut self) -> Result<bool> {
    Ok(false)
  }
  fn move_to_sibling(&mut self) -> Result<bool> {
    Ok(false)
  }
  fn move_to_parent(&mut self) -> Result<bool> {
    Ok(false)
  }
  fn get_min_packed_value(&self) -> Result<Cow<'_, [u8]>> {
    PointValues::get_min_packed_value(self)?
      .ok_or_else(|| LuceneError::illegal_state("missing minimum packed point value"))
  }
  fn get_max_packed_value(&self) -> Result<Cow<'_, [u8]>> {
    PointValues::get_max_packed_value(self)?
      .ok_or_else(|| LuceneError::illegal_state("missing maximum packed point value"))
  }
  fn size(&self) -> Result<usize> {
    PointValues::size(self)
  }
  fn visit_doc_ids<IV: IntersectVisitor>(&mut self, visitor: &mut IV) -> Result<()> {
    visitor.grow(self.0.info().point_values.len())?;
    for _ in &self.0.info().point_values {
      visitor.visit(0)?;
    }
    Ok(())
  }
  fn visit_doc_values<IV: IntersectVisitor>(&mut self, visitor: &mut IV) -> Result<()> {
    let values = &self.0.info().point_values;
    let prepared = &self.0.prepared_points()?.points;
    visitor.grow(values.len())?;
    for i in prepared.iter().copied().chain(prepared.len()..values.len()) {
      visitor.visit_with_packed_value(0, &values[i])?;
    }
    Ok(())
  }
}

impl IndexReader for MemoryIndexReader {
  type ContextKind = LeafReaderContextKind;
  type TermVectors = MemoryFields;
  fn term_vectors(&self) -> Result<Self::TermVectors> {
    Ok(self.fields.clone())
  }
  fn num_docs(&self) -> Result<i32> {
    Ok(1)
  }
  fn max_doc(&self) -> Result<i32> {
    Ok(1)
  }
  type StoredFields = MemoryFields;
  fn stored_fields(&self) -> Result<Self::StoredFields> {
    Ok(self.fields.clone())
  }
  fn do_close(&self) -> Result<()> {
    Ok(())
  }
  type ReaderCacheHelper = DummyCacheHelper;
  fn get_reader_cache_helper(&self) -> Result<Option<Self::ReaderCacheHelper>> {
    Ok(None)
  }
  fn doc_freq(&self, term: &Term) -> Result<i32> {
    LeafReader::doc_freq(self, term)
  }
  fn total_term_freq(&self, term: &Term) -> Result<i64> {
    LeafReader::get_total_term_freq(self, term)
  }
  fn get_sum_doc_freq(&self, field: &str) -> Result<i64> {
    LeafReader::get_sum_doc_freq(self, field)
  }
  fn get_doc_count(&self, field: &str) -> Result<i32> {
    LeafReader::get_doc_count(self, field)
  }
  fn get_sum_total_term_freq(&self, field: &str) -> Result<i64> {
    LeafReader::get_sum_total_term_freq(self, field)
  }
  fn index_base(&self) -> &IndexReaderBase {
    &self.base
  }
}

impl TermVectors for MemoryFields {
  type Fields = Self;
  type Terms = MemoryField;
  fn get(&mut self, doc: i32) -> Result<Option<Self>> {
    Ok((doc == 0).then(|| self.clone()))
  }
  fn get_field_terms(&mut self, doc: i32, field: &str) -> Result<Option<MemoryField>> {
    self.default_get_field_terms(doc, field)
  }
}

impl RawTermVectors for MemoryFields {
  type IndexInput = DummyIndexInput;
  fn raw_term_vectors_mut(&mut self) -> Result<&mut DefaultTermVectorsReader<Self::IndexInput>> {
    Err(LuceneError::illegal_state(
      "raw term vectors reader is not available".to_string(),
    ))
  }
  fn raw_term_vectors(&self) -> Result<&DefaultTermVectorsReader<Self::IndexInput>> {
    Err(LuceneError::illegal_state(
      "raw term vectors reader is not available".to_string(),
    ))
  }
}

impl RawStoredFieldsReader for MemoryFields {
  type IndexInput = DummyIndexInput;
}

impl StoredFields for MemoryFields {
  fn document_with_visitor<S: StoredFieldsWriter, V: StoredFieldVisitor>(
    &mut self,
    _doc_id: i32,
    visitor: &mut V,
    mut writer: Option<&mut S>,
  ) -> Result<()> {
    let data = &self.data;
    for &id in data.fields.values() {
      let info = &data.infos[id];
      let fi = &info.field_info;
      match visitor.needs_field(fi, writer.as_deref_mut())? {
        Status::Stop => return Ok(()),
        Status::No => continue,
        Status::Yes => {},
      }
      for value in &info.stored_values {
        let w = writer.as_deref_mut();
        match value {
          StoredValue::Binary(b) => visitor.binary_field(fi, b.as_byte_slice().into(), w)?,
          StoredValue::Number(Number::F64(n)) => visitor.double_field(fi, *n, w)?,
          StoredValue::Number(Number::F32(n)) => visitor.float_field(fi, *n, w)?,
          StoredValue::Number(Number::I64(n)) => visitor.long_field(fi, *n, w)?,
          StoredValue::Number(Number::I32(n)) => visitor.int_field(fi, *n, w)?,
          StoredValue::String(s) => visitor.string_field(fi, s.as_str().into(), w)?,
          _ => {},
        }
      }
    }
    Ok(())
  }
}

impl MemoryIndex {
  /// Starts a new document with the default similarity and clears the frozen
  /// flag. Offset and payload settings and the recycling budget are preserved.
  ///
  /// With exclusive access, the index clears its fields and recycles its
  /// blocks in place. If a reader or cursor still holds the previous data,
  /// the index allocates fresh storage and leaves the old document available
  /// to that reader or cursor.
  pub fn reset(&mut self) -> Result<()> {
    let old_similarity = if let Some(data) = Arc::get_mut(&mut self.data) {
      data.fields.clear();
      data.infos.clear();
      let old = std::mem::take(data.norm_similarity.get_mut());
      data.byte_block_pool.reset(false, false); // No need to zero-fill byte blocks.
      // The non-zero end markers in the integer slices require zero-filled blocks.
      data.sliced_int_block_pool.reset(true, false);
      if let Some(payloads) = &mut data.payloads_bytes_refs {
        payloads.clear();
      }
      Some(old)
    } else {
      // An outstanding reader or cursor still owns the old buffers.
      self.data = Arc::new(MemoryData::new(
        self.data.store_offsets,
        self.data.store_payloads,
        self.max_reused_bytes,
      )?);
      None
    };
    self.frozen = false;
    drop(old_similarity);
    Ok(())
  }
}

struct SliceByteStartArray {
  direct: DirectBytesStartArray,
  start: Vec<i32>, // Start offset in the integer block pool for each term.
  end: Vec<i32>,   // End pointer of the postings slice for each term.
  freq: Vec<i32>,  // Term frequency.
}

impl SliceByteStartArray {
  fn new(init_size: usize) -> Self {
    Self {
      direct: DirectBytesStartArray::new(init_size),
      start: Vec::new(),
      end: Vec::new(),
      freq: Vec::new(),
    }
  }
}

impl BytesStartArray for SliceByteStartArray {
  fn init(&mut self) -> Result<()> {
    self.direct.init()?;
    let len = self.direct.bytes_start.len();
    let size = ArrayUtil::oversize(len, size_of::<i32>())?;
    self.start = vec![0; size];
    self.end = vec![0; size];
    self.freq = vec![0; size];
    debug_assert!(self.start.len() >= len);
    debug_assert!(self.end.len() >= len);
    debug_assert!(self.freq.len() >= len);
    Ok(())
  }

  fn grow(&mut self) -> Result<()> {
    self.direct.grow()?;
    let len = self.direct.bytes_start.len();
    if self.start.len() < len {
      ArrayUtil::grow_with(&mut self.start, len, || 0)?;
      ArrayUtil::grow_with(&mut self.end, len, || 0)?;
      ArrayUtil::grow_with(&mut self.freq, len, || 0)?;
    }
    debug_assert!(self.start.len() >= len);
    debug_assert!(self.end.len() >= len);
    debug_assert!(self.freq.len() >= len);
    Ok(())
  }

  fn clear(&mut self) {
    self.start = Vec::new();
    self.end = Vec::new();
    self.direct.clear();
  }
  fn bytes_used(&mut self) -> SharedCounter {
    self.direct.bytes_used()
  }
  fn get_value(&self, index: usize) -> Result<i32> {
    self.direct.get_value(index)
  }
  fn set_value(&mut self, index: usize, value: i32) -> Result<()> {
    self.direct.set_value(index, value)
  }
  fn len(&self) -> Result<usize> {
    self.direct.len()
  }
  fn need_init(&self) -> bool {
    self.direct.need_init()
  }
  fn ram_bytes_used(&self) -> Result<i64> {
    // `clear` drops the start and end arrays. Count the frequency
    // allocation until `init` replaces it.
    let ints = self.start.capacity() + self.end.capacity() + self.freq.capacity();
    Ok(self.direct.ram_bytes_used()? + (ints * size_of::<i32>()) as i64)
  }
}

pub struct MemoryVectorScorer<T> {
  field: MemoryField,
  query: Vec<T>,
  iterator: DenseDocIndexIterator,
}

impl<T> DocIdSetIteratorExtensions for MemoryVectorScorer<T> {}
impl<T> BitSetIteratorAccess for MemoryVectorScorer<T> {}
impl<T> DocIdSetIterator for MemoryVectorScorer<T> {
  fn doc_id(&self) -> i32 {
    self.iterator.doc_id()
  }
  fn next_doc(&mut self) -> Result<i32> {
    self.iterator.next_doc()
  }
  fn advance(&mut self, target: i32) -> Result<i32> {
    self.iterator.advance(target)
  }
  fn cost(&self) -> Result<i64> {
    self.iterator.cost()
  }
}

#[derive(Clone)]
pub struct MemoryFloatVectorValues(MemoryField);
impl KnnVectorValues for MemoryFloatVectorValues {
  fn dimension(&self) -> usize {
    self.0.info().field_info.get_vector_dimension() as usize
  }
  fn size(&self) -> usize {
    1
  }
  type DocIndexIterator = DenseDocIndexIterator;
  fn iterator(&self) -> Result<Self::DocIndexIterator> {
    Ok(create_dense_iterator(1))
  }
  type KnnVectorValues = Self;
  fn copy(&self) -> Result<Self> {
    Ok(self.clone())
  }
  fn get_encoding(&self) -> VectorEncoding {
    VectorEncoding::FLOAT32(4)
  }
  type Bits<'a, B: Bits> = B;
  fn get_accept_ords<B: Bits>(&self, accept_docs: Option<B>) -> Option<B> {
    accept_docs
  }
}

impl FloatVectorValues for MemoryFloatVectorValues {
  type VectorValue<'a> = FloatVectorValue<'a>;
  fn vector_value(&self, ord: usize) -> Result<Self::VectorValue<'_>> {
    // A single-document index has at most one vector, with ordinal zero.
    if ord != 0 {
      return Err(LuceneError::illegal_argument(
        "vector ordinal out of bounds",
      ));
    }
    Ok(
      self
        .0
        .info()
        .float_vector
        .as_deref()
        .ok_or_else(|| LuceneError::illegal_state("missing vector"))?
        .into(),
    )
  }
  type VectorScorer = MemoryVectorScorer<f32>;
  fn scorer<'a, TV: Into<Cow<'a, [f32]>>>(&self, query: TV) -> Result<Option<Self::VectorScorer>> {
    let query = query.into();
    if query.len() != self.dimension() {
      return Err(LuceneError::illegal_argument(format!(
        "query vector dimension {} does not match field dimension {}",
        query.len(),
        self.dimension()
      )));
    }
    Ok(Some(MemoryVectorScorer {
      field: self.0.clone(),
      query: query.into_owned(),
      iterator: self.iterator()?,
    }))
  }
  type FloatVectorValues = Self;
  fn float_copy(&self) -> Result<Option<Self>> {
    Ok(Some(self.clone()))
  }
  fn get_encoding(&self) -> VectorEncoding {
    VectorEncoding::FLOAT32(4)
  }
}

impl VectorScorer for MemoryVectorScorer<f32> {
  fn score(&self) -> Result<f32> {
    debug_assert_eq!(self.doc_id(), 0);
    let info = self.field.info();
    info
      .field_info
      .get_vector_similarity_function()
      .compare_f32(
        info
          .float_vector
          .as_deref()
          .ok_or_else(|| LuceneError::illegal_state("missing vector"))?,
        &self.query,
      )
  }
}

#[derive(Clone)]
pub struct MemoryByteVectorValues(MemoryField);
impl KnnVectorValues for MemoryByteVectorValues {
  fn dimension(&self) -> usize {
    self.0.info().field_info.get_vector_dimension() as usize
  }
  fn size(&self) -> usize {
    1
  }
  type DocIndexIterator = DenseDocIndexIterator;
  fn iterator(&self) -> Result<Self::DocIndexIterator> {
    Ok(create_dense_iterator(1))
  }
  type KnnVectorValues = Self;
  fn copy(&self) -> Result<Self> {
    Ok(self.clone())
  }
  fn get_encoding(&self) -> VectorEncoding {
    VectorEncoding::BYTE(1)
  }
  type Bits<'a, B: Bits> = B;
  fn get_accept_ords<B: Bits>(&self, accept_docs: Option<B>) -> Option<B> {
    accept_docs
  }
}

impl ByteVectorValues for MemoryByteVectorValues {
  type VectorValue<'a> = ByteVectorValue<'a>;
  fn vector_value(&self, ord: usize) -> Result<Self::VectorValue<'_>> {
    // A single-document index has at most one vector, with ordinal zero.
    if ord != 0 {
      return Err(LuceneError::illegal_argument(
        "vector ordinal out of bounds",
      ));
    }
    Ok(
      self
        .0
        .info()
        .byte_vector
        .as_deref()
        .ok_or_else(|| LuceneError::illegal_state("missing vector"))?
        .into(),
    )
  }
  type VectorScorer = MemoryVectorScorer<u8>;
  fn scorer<TV: Into<Vec<u8>>>(&self, query: TV) -> Result<Option<Self::VectorScorer>> {
    let query = query.into();
    if query.len() != self.dimension() {
      return Err(LuceneError::illegal_argument(format!(
        "query vector dimension {} does not match field dimension {}",
        query.len(),
        self.dimension()
      )));
    }
    Ok(Some(MemoryVectorScorer {
      field: self.0.clone(),
      query,
      iterator: self.iterator()?,
    }))
  }
  type ByteVectorValues = Self;
  fn byte_copy(&self) -> Result<Option<Self>> {
    Ok(Some(self.clone()))
  }
  fn get_encoding(&self) -> VectorEncoding {
    VectorEncoding::BYTE(1)
  }
}

impl VectorScorer for MemoryVectorScorer<u8> {
  fn score(&self) -> Result<f32> {
    debug_assert_eq!(self.doc_id(), 0);
    let info = self.field.info();
    info.field_info.get_vector_similarity_function().compare_u8(
      info
        .byte_vector
        .as_deref()
        .ok_or_else(|| LuceneError::illegal_state("missing vector"))?,
      &self.query,
    )
  }
}

fn dv_name(t: DocValuesType) -> &'static str {
  match t {
    DocValuesType::None => "NONE",
    DocValuesType::Numeric => "NUMERIC",
    DocValuesType::Binary => "BINARY",
    DocValuesType::Sorted => "SORTED",
    DocValuesType::SortedNumeric => "SORTED_NUMERIC",
    DocValuesType::SortedSet => "SORTED_SET",
  }
}

// IndexableField::token_stream requires an Analyzer even for fields which
// provide their own stream. Reject requests to analyze text in this mode.
#[derive(Default)]
struct NoAnalyzer {
  stored_value: AnalyzerStoredValue,
}

impl Analyzer for NoAnalyzer {
  fn create_components(&self, _field: &str) -> Result<TokenStreamComponents> {
    Err(LuceneError::illegal_argument("analyzer must not be null"))
  }
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}
crate::impl_analyzer_close!(NoAnalyzer);

// Keep the default BM25 scorer concrete while supporting custom scorer types.
pub struct MemorySimilarity {
  inner: SimilarityKind,
}

enum SimilarityKind {
  Default(Arc<BM25Similarity>),
  Custom(Box<dyn ErasedSimilarity>),
}

trait ErasedSimilarity: Similarity<SimScorer = BoxSimScorer> {
  fn identity(&self) -> *const ();
}

struct SimilarityAdapter<S: ?Sized>(Arc<S>);

impl<S: Similarity + ?Sized> ErasedSimilarity for SimilarityAdapter<S> {
  fn identity(&self) -> *const () {
    Arc::as_ptr(&self.0).cast()
  }
}

impl<S: Similarity + ?Sized> Display for SimilarityAdapter<S> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    Display::fmt(&self.0, f)
  }
}

impl<S: Similarity + ?Sized> Similarity for SimilarityAdapter<S> {
  type SimScorer = BoxSimScorer;
  fn compute_norm(&self, state: &FieldInvertState) -> Result<i64> {
    self.0.compute_norm(state)
  }
  fn get_discount_overlaps(&self) -> bool {
    self.0.get_discount_overlaps()
  }
  fn as_tfidf(&self, field: &str) -> Option<TFIDFSimilarity> {
    self.0.as_tfidf(field)
  }
  fn scorer(
    &self,
    boost: f32,
    stats: &CollectionStatistics,
    terms: &[TermStatistics],
  ) -> Result<Self::SimScorer> {
    Ok(Box::new(self.0.scorer(boost, stats, terms)?))
  }
}

impl Default for MemorySimilarity {
  fn default() -> Self {
    Self {
      inner: SimilarityKind::Default(get_default_similarity().clone()),
    }
  }
}

impl MemorySimilarity {
  fn identity(&self) -> *const () {
    match &self.inner {
      SimilarityKind::Default(similarity) => Arc::as_ptr(similarity).cast(),
      SimilarityKind::Custom(similarity) => similarity.identity(),
    }
  }
}

impl Display for MemorySimilarity {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match &self.inner {
      SimilarityKind::Default(similarity) => Display::fmt(similarity, f),
      SimilarityKind::Custom(similarity) => Display::fmt(similarity, f),
    }
  }
}

impl Similarity for MemorySimilarity {
  type SimScorer = SimScorerEnum2<<BM25Similarity as Similarity>::SimScorer, BoxSimScorer>;
  fn compute_norm(&self, state: &FieldInvertState) -> Result<i64> {
    match &self.inner {
      SimilarityKind::Default(similarity) => similarity.compute_norm(state),
      SimilarityKind::Custom(similarity) => similarity.compute_norm(state),
    }
  }
  fn get_discount_overlaps(&self) -> bool {
    match &self.inner {
      SimilarityKind::Default(similarity) => similarity.get_discount_overlaps(),
      SimilarityKind::Custom(similarity) => similarity.get_discount_overlaps(),
    }
  }
  fn as_tfidf(&self, field: &str) -> Option<TFIDFSimilarity> {
    match &self.inner {
      SimilarityKind::Default(similarity) => similarity.as_tfidf(field),
      SimilarityKind::Custom(similarity) => similarity.as_tfidf(field),
    }
  }
  fn scorer(
    &self,
    boost: f32,
    stats: &CollectionStatistics,
    terms: &[TermStatistics],
  ) -> Result<Self::SimScorer> {
    match &self.inner {
      SimilarityKind::Default(similarity) => {
        Ok(SimScorerEnum2::A(similarity.scorer(boost, stats, terms)?))
      },
      SimilarityKind::Custom(similarity) => {
        Ok(SimScorerEnum2::B(similarity.scorer(boost, stats, terms)?))
      },
    }
  }
}

fn copy_field_info(fi: &FieldInfo) -> Result<FieldInfo> {
  FieldInfo::new(
    &fi.name,
    fi.number,
    fi.has_term_vectors(),
    fi.omits_norms(),
    fi.has_payloads(),
    *fi.get_index_options(),
    *fi.get_doc_values_type(),
    *fi.doc_values_skip_index_type(),
    fi.get_doc_values_gen(),
    fi.attributes(),
    fi.get_point_dimension_count(),
    fi.get_point_index_dimension_count(),
    fi.get_point_num_bytes(),
    fi.get_vector_dimension(),
    *fi.get_vector_encoding(),
    *fi.get_vector_similarity_function(),
    fi.is_soft_deletes_field(),
    fi.is_parent_field(),
  )
}
