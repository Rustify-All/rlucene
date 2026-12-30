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
use crate::core::codecs::hnsw::default_flat_vector_scorer::DefaultFlatVectorScorer;
use crate::core::codecs::hnsw::flat_vector_scorer_util::GET_LUCENE99_FLAT_VECTORS_SCORER;
use crate::core::codecs::knn_vectors_format::KnnVectorsFormat;
use crate::core::codecs::lucene99::lucene99_flat_vectors_format::Lucene99FlatVectorsFormat;
use crate::core::codecs::lucene99::lucene99_flat_vectors_reader::Lucene99FlatVectorsReader;
use crate::core::codecs::lucene99::lucene99_flat_vectors_writer::Lucene99FlatVectorsWriter;
use crate::core::codecs::lucene99::lucene99_hnsw_vectors_reader::Lucene99HnswVectorsReader;
use crate::core::codecs::lucene99::lucene99_hnsw_vectors_writer::Lucene99HnswVectorsWriter;
use crate::core::index::index_reader::Identity;
use crate::core::index::segment_info::SegmentInfo;
use crate::core::index::segment_read_state::SegmentReadState;
use crate::core::index::segment_write_state::SegmentWriteState;
use crate::core::search::task_executor::TaskExecutor;
use crate::core::store::directory::Directory;
use crate::core::store::{IndexInput, IndexOutput};
use crate::core::util::HasIdentity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::hnsw::hnsw_graph_builder::DEFAULT_MAX_CONN as OtherDEFAULT_MAX_CONN;
use rayon::ThreadPool;
use std::fmt::{Display, Formatter};
use std::sync::{Arc, LazyLock, OnceLock};

pub(crate) const META_CODEC_NAME: &str = "Lucene99HnswVectorsFormatMeta";
pub(crate) const VECTOR_INDEX_CODEC_NAME: &str = "Lucene99HnswVectorsFormatIndex";
pub(crate) const META_EXTENSION: &str = "vem";
pub(crate) const VECTOR_INDEX_EXTENSION: &str = "vex";

pub const VERSION_START: i32 = 0;
pub const VERSION_CURRENT: i32 = VERSION_START;

/// Largest allowed value of `max_conn`. Each node allocates storage for
/// neighbor ordinals and scores up front. Level zero reserves
/// `2 * max_conn + 1` slots, so a large limit costs considerable memory.
pub const MAXIMUM_MAX_CONN: usize = 512;

/// Default neighbor limit per node above level zero. Level zero allows twice this many.
pub const DEFAULT_MAX_CONN: usize = OtherDEFAULT_MAX_CONN;

/// The maximum size of the queue to maintain while searching during graph construction. This
/// maximum value preserves the ratio of [`DEFAULT_BEAM_WIDTH`] / [`DEFAULT_MAX_CONN`] (i.e.
/// `6.25 * 512 = 3200`).
pub const MAXIMUM_BEAM_WIDTH: usize = 3200;

/// Default number of candidate neighbors tracked during graph construction.
pub const DEFAULT_BEAM_WIDTH: usize =
  crate::core::util::hnsw::hnsw_graph_builder::DEFAULT_BEAM_WIDTH;

/// Graph merges use one worker by default.
pub const DEFAULT_NUM_MERGE_WORKER: usize = 1;

/// Format for storing, reading and merging the vector data on disk.
pub static FLAT_VECTORS_FORMAT: LazyLock<Lucene99FlatVectorsFormat<DefaultFlatVectorScorer>> =
  LazyLock::new(|| {
    let scorer = GET_LUCENE99_FLAT_VECTORS_SCORER.clone();
    Lucene99FlatVectorsFormat::new(scorer)
  });

pub(crate) const DIRECT_MONOTONIC_BLOCK_SHIFT: i32 = 16;
/// Lucene 9.9 HNSW index for searching documents with vector values.
/// The graph uses two files. A [`FlatVectorsFormat`](crate::core::codecs::hnsw::flat_vectors_format::FlatVectorsFormat)
/// stores the vectors themselves.
///
/// ## Graph data (`.vex`)
///
/// For each field, visit levels from zero upwards and nodes in ordinal
/// order within each level. Each neighbor list starts with its length
/// as a `vint`. Sorted neighbor ordinals follow as `vint` deltas, with
/// the first measured from zero.
///
/// After the lists for this field, [`DirectMonotonicWriter`](crate::core::util::packed::direct_monotonic_writer::DirectMonotonicWriter)
/// encodes the start of each list relative to the field's graph data.
/// A node on several levels has one offset per level.
///
/// ## Graph metadata (`.vem`)
///
/// Each field entry stores, in order,
///
/// - Three `i32` values for the field number, vector encoding ordinal
///   and similarity function ordinal.
/// - Two `vlong` values for the start and byte length of the neighbor
///   lists in `.vex`, excluding their offset table.
/// - The vector dimension (`vint`) and number of documents with vectors
///   (`i32`).
/// - The upper-level neighbor limit (`vint`) and level count (`vint`).
///   A zero level count ends the entry.
/// - For each level above zero, its node count followed by that many
///   delta-encoded level-zero ordinals, all as `vint` values. Level zero
///   implicitly contains every vector ordinal in order.
/// - The offset table's file position (`i64`), block shift (`vint`),
///   direct monotonic block metadata and table length in bytes (`i64`).
///
/// A field number of `-1` ends the field entries.
///
/// This experimental format may change in future versions.
pub struct Lucene99HnswVectorsFormat {
  /// Neighbor limit per node above level zero. Level zero allows twice this
  /// many neighbors. Defaults to [`DEFAULT_MAX_CONN`]. See [`HnswGraph`](crate::core::util::hnsw::hnsw_graph::HnswGraph).
  max_conn: usize,
  /// Number of candidates tracked during the graph search for each new node.
  /// Defaults to [`DEFAULT_BEAM_WIDTH`]. See [`HnswGraph`](crate::core::util::hnsw::hnsw_graph::HnswGraph).
  beam_width: usize,
  num_merge_workers: usize,
  merge_exec: Option<Arc<TaskExecutor>>,
  identity: Identity,
}
impl Lucene99HnswVectorsFormat {
  /// Constructs a format using default graph construction parameters
  pub fn new() -> Result<Self> {
    Self::with_graph_para_with_threads(
      DEFAULT_MAX_CONN,
      DEFAULT_BEAM_WIDTH,
      DEFAULT_NUM_MERGE_WORKER,
      None,
    )
  }
  /// Creates an HNSW format with the requested connection limit and candidate
  /// queue size, using the default number of merge workers.
  pub fn with_graph_para(max_conn: usize, beam_width: usize) -> Result<Self> {
    Self::with_graph_para_with_threads(max_conn, beam_width, DEFAULT_NUM_MERGE_WORKER, None)
  }
  /// Creates a flat-vector HNSW format with the specified graph and merge parameters.
  ///
  /// # Arguments
  ///
  /// - `max_conn` limits the neighbors per node on upper levels. Level zero
  ///   allows up to `2 * max_conn` neighbors.
  /// - `beam_width` sets the candidate queue size during graph construction.
  /// - `num_merge_workers` sets the worker count for concurrent graph merges.
  /// - `merge_exec` supplies the thread pool shared by this format's vector
  ///   writers. A supplied pool takes precedence over the merge state's
  ///   executor. With `None`, graph construction uses that executor.
  ///   A supplied pool with `num_merge_workers == 1` is rejected.
  ///
  /// # Errors
  ///
  /// Returns an error if the parameters are invalid.
  pub fn with_graph_para_with_threads(
    max_conn: usize,
    beam_width: usize,
    num_merge_workers: usize,
    merge_exec: Option<Arc<ThreadPool>>,
  ) -> Result<Self> {
    if max_conn == 0 || max_conn > MAXIMUM_MAX_CONN {
      return Err(LuceneError::illegal_argument(format!(
        "maxConn must be positive and less than or equal to {}; maxConn={}",
        MAXIMUM_MAX_CONN, max_conn
      )));
    }

    if beam_width == 0 || beam_width > MAXIMUM_BEAM_WIDTH {
      return Err(LuceneError::illegal_argument(format!(
        "beamWidth must be positive and less than or equal to {}; beamWidth={}",
        MAXIMUM_BEAM_WIDTH, beam_width
      )));
    }
    if num_merge_workers == 1 && merge_exec.is_some() {
      return Err(LuceneError::illegal_argument(
        "No executor service is needed as we'll use single thread to merge",
      ));
    }
    Ok(Self {
      max_conn,
      beam_width,
      num_merge_workers,
      merge_exec: merge_exec.map(|executor| Arc::new(TaskExecutor::new(executor))),
      identity: Identity::new(),
    })
  }
}
impl Display for Lucene99HnswVectorsFormat {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "Lucene99HnswVectorsFormat(name=Lucene99HnswVectorsFormat, maxConn={}, beamWidth={}, flatVectorFormat={})",
      self.max_conn, self.beam_width, *FLAT_VECTORS_FORMAT,
    )
  }
}

impl HasIdentity for Lucene99HnswVectorsFormat {
  fn identity(&self) -> &Identity {
    &self.identity
  }
}

impl KnnVectorsFormat for Lucene99HnswVectorsFormat {
  fn get_name(&self) -> &str {
    "Lucene99HnswVectorsFormat"
  }

  type KnnVectorsWriter<T: IndexOutput> =
    Lucene99HnswVectorsWriter<Lucene99FlatVectorsWriter<T, DefaultFlatVectorScorer>>;

  fn fields_writer<D1, D2>(
    &self,
    state: &SegmentWriteState<D1>,
    segment_info: &SegmentInfo<D2>,
  ) -> Result<Self::KnnVectorsWriter<D1::IndexOutput>>
  where
    D1: Directory,
  {
    let flat_writer = FLAT_VECTORS_FORMAT.fields_writer(state, segment_info)?;
    Lucene99HnswVectorsWriter::new(
      state,
      self.max_conn,
      self.beam_width,
      flat_writer,
      self.num_merge_workers,
      self.merge_exec.clone(),
      segment_info,
    )
  }

  type KnnVectorsReader<T: IndexInput> =
    Lucene99HnswVectorsReader<Lucene99FlatVectorsReader<T, DefaultFlatVectorScorer>, T>;

  fn fields_reader<D1, D2>(
    &self,
    state: &SegmentReadState<D1>,
    segment_info: &SegmentInfo<D2>,
  ) -> Result<Self::KnnVectorsReader<D1::IndexInput>>
  where
    D1: Directory,
  {
    let flat_reader = FLAT_VECTORS_FORMAT.fields_reader(state, segment_info)?;
    Lucene99HnswVectorsReader::new(state, flat_reader, segment_info)
  }

  fn get_max_dimensions(&self, _field_name: &str) -> Result<usize> {
    Ok(1024)
  }

  fn for_name(name: &str) -> Result<Arc<Self>> {
    static FORMAT: OnceLock<Arc<Lucene99HnswVectorsFormat>> = OnceLock::new();

    match name {
      "Lucene99HnswVectorsFormat" => {
        if let Some(format) = FORMAT.get() {
          return Ok(Arc::clone(format));
        }
        let format = Arc::new(Self::new()?);
        let unpublished = FORMAT.set(format).err();
        let selected = FORMAT.get().map(Arc::clone).ok_or_else(|| {
          LuceneError::illegal_state(
            "failed to initialize vectors format named \"Lucene99HnswVectorsFormat\"",
          )
        });
        drop(unpublished);
        selected
      },
      _ => Err(LuceneError::illegal_argument(format!(
        "Could not load vectors format named \"{name}\""
      ))),
    }
  }
}
