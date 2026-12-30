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
//! Lucene 10.1 index file formats.
//!
//! This is a high-level guide to the formats used by this version of Lucene.
//! For a different version, consult the documentation distributed with it.
//!
//! # Definitions
//!
//! An index is a sequence of documents. A document is a sequence of fields.
//! For indexing purposes, a field is a named sequence of terms. Each term
//! combines a field name with a sequence of bytes, so identical bytes in
//! different fields identify different terms.
//!
//! ## Inverted indexing and field types
//!
//! A document naturally lists its terms. An *inverted index* lists the documents
//! that contain each term. It stores terms and their statistics to speed up
//! term-based searches.
//!
//! A *stored* field keeps its literal value for retrieval. An *indexed* field is
//! inverted for searching. A field may be both. Text can be tokenized into
//! separate terms or indexed literally as a single term. Most text is tokenized,
//! but identifiers often need literal indexing.
//! See [`Field`](crate::core::document::field::Field).
//!
//! ## Segments and document numbers
//!
//! A segment is an independently searchable index. Adding documents creates
//! segments and merging combines existing segments. A search can span many
//! segments and even several indexes, each with its own set of segments.
//!
//! Document numbers are consecutive integers starting at zero in each segment.
//! They can change, so use care when referring to them outside Lucene.
//!
//! * Each segment occupies a range of global document IDs. Add the segment's
//!   base to a local ID to obtain its global ID. Conversely, locate the range
//!   containing the global ID and subtract the base. For two five-document
//!   segments with bases zero and five, local document three in the second
//!   segment is global document eight.
//! * Deletions leave gaps. A merge drops deleted documents and renumbers the
//!   survivors, leaving a freshly merged segment with no gaps.
//!
//! # Index structure
//!
//! A segment can use the following formats. The version in each format name
//! identifies the version that introduced that component.
//!
//! * `Lucene99SegmentInfoFormat` records document counts, files and index sort.
//! * `Lucene94FieldInfosFormat` describes the named fields.
//! * `Lucene90StoredFieldsFormat` maps each document number to field names and
//!   values returned for a search hit, such as a title, URL or database key.
//! * [`Lucene101PostingsFormat`](lucene101_postings_format::Lucene101PostingsFormat)
//!   uses the block tree term dictionary. Each term has a document frequency
//!   and postings metadata. A single matching document can be identified
//!   directly in the dictionary, without a document block.
//!   The frequency data lists document numbers containing the term and, unless
//!   only documents are indexed, the frequency in each document. Proximity
//!   data records positions and is absent when all fields omit positions.
//! * `Lucene90NormsFormat` stores per-field, per-document normalization factors
//!   used when scoring hits on a field.
//! * `Lucene90TermVectorsFormat` optionally stores a term vector (document vector)
//!   of term text and frequencies per field and document. Enable term vectors
//!   when defining the field type.
//! * `Lucene90DocValuesFormat` also keys values by document number. Its layout
//!   favors fast access, including memory-resident lookups of scoring factors.
//!   Stored fields are typically used for result summaries.
//! * `Lucene90LiveDocsFormat` optionally records which documents are live.
//! * `Lucene90PointsFormat` optionally indexes dimensions for numeric range
//!   filters, large integers and decimals in one dimension, and geographic
//!   shape intersections in two or three dimensions.
//! * `Lucene99HnswVectorsFormat` provides random access to numeric vectors and
//!   efficient computation for high-dimensional nearest-neighbor search.
//!
//! # File names and extensions
//!
//! Segment files share a segment name. Their extensions identify the format.
//! Small segments normally use the compound format to combine files in a
//! virtual file and reduce the number of open handles. Segment information,
//! the write lock and deletion information remain separate. Segments typically
//! share a directory, although the format does not require that.
//!
//! Index file names are never reused. Generations are sequential integers
//! written in base 36. For example, the first two commit files are
//! `segments_1` and `segments_2`.
//!
//! | File or extension | Contents |
//! | --- | --- |
//! | `segments_N` | Commit point recorded by `SegmentInfos` |
//! | `write.lock` | Exclusive writer lock |
//! | `.si` | Segment metadata |
//! | `.cfs`, `.cfe` | Optional compound file and its entries |
//! | `.fnm` | Field information |
//! | `.fdx`, `.fdt`, `.fdm` | Pointers to stored fields, field data and metadata |
//! | `.tim`, `.tip`, `.tmd` | Term dictionary, its index and metadata |
//! | `.psm` | Impact limits and lengths of the postings files |
//! | `.doc` | Document gaps, optional frequencies and inline skip data |
//! | `.pos` | Term positions |
//! | `.pay` | Per-position character offsets and user payloads |
//! | `.nvd`, `.nvm` | Norm data and metadata for field lengths and scoring factors |
//! | `.dvd`, `.dvm` | Doc values and metadata, including additional scoring factors |
//! | `.tvx`, `.tvd`, `.tvm` | Term vector offsets, data and metadata |
//! | `.liv` | Live documents |
//! | `.kdd`, `.kdi`, `.kdm` | Point data, index and metadata |
//! | `.vec`, `.vemf` | Raw vectors and flat vector metadata |
//! | `.veq`, `.vemq` | Quantized vectors and quantization metadata |
//! | `.vex`, `.vem` | HNSW graph and graph metadata |
//!
//! ## Write lock
//!
//! `IndexWriter` obtains `write.lock` from the directory when it opens and
//! holds it across document changes and commits. The directory's locking
//! implementation determines how writers exclude one another. With native
//! locks, the file can outlive the lock.
//!
//! # Format history
//!
//! These compatibility notes describe the transitions at the indicated Lucene
//! releases. Each entry refers to the readers and writers of that time.
//!
//! * **2.1** removed the commit lock. The new reader and writer could search
//!   and modify an older index without a separate upgrade. A commit wrote a new
//!   segments file that pre-2.1 readers could no longer read.
//! * **2.3** allowed segments to share one set of stored field and term vector
//!   files, speeding up some indexing workloads with the same compatibility
//!   behavior as 2.1.
//! * **2.4** switched from Java's modified UTF-8 to standard UTF-8
//!   ([LUCENE-510](https://issues.apache.org/jira/browse/LUCENE-510)).
//! * **2.9** recorded optional, retrievable string-to-string commit user data
//!   in `segments_N` ([LUCENE-1382](https://issues.apache.org/jira/browse/LUCENE-1382)).
//!   Segment diagnostics recorded why a segment was written (flush or merge),
//!   the OS, Java runtime and other details
//!   ([LUCENE-1654](https://issues.apache.org/jira/browse/LUCENE-1654)).
//! * **3.0** stopped writing individually compressed fields. Existing compressed
//!   fields remained readable and were written uncompressed on merge
//!   ([LUCENE-1960](https://issues.apache.org/jira/browse/LUCENE-1960)).
//! * **3.1** recorded the creating version
//!   ([LUCENE-2720](https://issues.apache.org/jira/browse/LUCENE-2720)) and
//!   whether each segment had term vectors
//!   ([LUCENE-2811](https://issues.apache.org/jira/browse/LUCENE-2811)).
//! * **3.2** stored numbers in native numeric form instead of text.
//! * **3.4** allowed term frequencies to be indexed without positions.
//! * **4.0** made the inverted index extensible through codecs and introduced
//!   fast per-document doc values. Norms could use any numeric doc values
//!   representation, lifting the one-byte limit. Terms could be arbitrary
//!   bytes. Postings gained optional offsets and term vectors gained payloads.
//! * **4.1** selected frame-of-reference or variable-byte postings compression
//!   by term frequency and inlined singleton terms in the dictionary. Stored
//!   fields became compressed by default.
//! * **4.2** compressed term vectors by default and introduced sorted-set doc
//!   values for faceting, grouping and joins on multivalued fields.
//! * **4.5** represented missing doc values explicitly.
//! * **4.6** recorded a doc values generation per field in field information
//!   to support numeric doc values updates.
//! * **4.8** added checksum footers for integrity. The last eight bytes of each
//!   index file store its zlib CRC-32 checksum.
//! * **4.9** added sorted numeric doc values for multivalued numeric faceting,
//!   sorting and analytics.
//! * **5.4** moved more doc values information to disk, including binary field
//!   addresses and ordinal indexes for multivalued fields.
//! * **6.0** added points for multidimensional range and distance searches.
//! * **6.2** added the index sort to the segment information format.
//! * **7.0** introduced iterators to improve support for sparse doc values.
//! * **8.0** stored pairs of term frequencies and norms capable of producing
//!   a block's maximum score alongside skip data. This lets searches skip
//!   uncompetitive document blocks. Jump tables for doc values and norms
//!   changed the cost of skipping `n` entries from O(n) to O(1).
//! * **8.4** vectorized encoding of postings, positions, offsets and payload lengths.
//! * **8.6** delegated serialization to the sorts themselves for user-defined
//!   sorts and split the point index tree and leaf data into separate files
//!   to accommodate their different access patterns.
//! * **8.7** made stored field compression adaptive for smaller fields.
//! * **9.0** added vector fields.
//! * **9.1** added a graph hierarchy for vector fields.
//! * **9.2** moved vector document IDs from `.vem` to `.vec`, encoded them with
//!   `IndexedDISI` and added ordinal-to-document mappings to `.vem`.
//! * **9.5** delta-encoded HNSW connections with variable-length integers.
//!   Delta-encoding nodes by layer and omitting node IDs for layer zero
//!   reduced metadata size.
//! * **9.9** introduced scalar quantization so HNSW could search 32-bit
//!   floating-point vectors using 8-bit quantized vectors.
//! * **9.12** inlined two levels of skip data in postings, every 128 and 4096
//!   documents, speeding up queries that skip, especially conjunctions.
//! * **10.1** optimized block encoding for arrays of 32-bit integers
//!   in place of 64-bit integers.
//!
//! # Limits
//!
//! Document numbers use signed 32-bit integers in memory and on disk. Both the
//! implementation and the file format impose this limit. The original format
//! notes propose 64-bit unsigned values or a wider variable-length encoding
//! as future alternatives. The current `VInt` still has a 32-bit limit.

pub(crate) mod for_delta_util;
pub(crate) mod for_util;
pub mod lucene101_postings_format;
pub mod lucene101_postings_reader;
pub mod lucene101_postings_writer;
pub(crate) mod pfor_util;
pub(crate) mod postings_util;
