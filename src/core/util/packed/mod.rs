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
//! Packed integer arrays and streams.
//!
//! Packed representations provide sequential and random access to nonnegative
//! 64-bit integers and efficient serialization and deserialization of packed
//! streams. They trade access speed against memory use, often replacing large
//! arrays of 32-bit or 64-bit integers to reduce the memory footprint.
//! The main entry point is [`PackedInts`].
//!
//! # In memory
//!
//! * [`Mutable`] supports random reads and writes of nonnegative integers at a
//!   bit width chosen in advance.
//! * [`growable_writer::GrowableWriter`] has the same access pattern and increases
//!   the bit width as needed. Use it to build a mutable array from a stream that
//!   can only be read once.
//! * [`paged_growable_writer::PagedGrowableWriter`] divides the data into fixed-size
//!   blocks backed by growable writers and can hold more than two billion values.
//!   Prefer [`packed_long_values::PackedLongValues`] when writes are sequential.
//!
//! The builders for [`packed_long_values::PackedLongValues`] support sequential
//! writes and random reads of up to 2⁴² values.
//!
//! * [`delta_packed_long_values_builder`](packed_long_values::PackedLongValues::delta_packed_long_values_builder)
//!   accepts any sequence of signed 64-bit integers. It compresses well when
//!   values in a block are close together.
//! * [`packed_long_values_builder`](packed_long_values::PackedLongValues::packed_long_values_builder)
//!   assumes values start at zero.
//! * [`monotonic_long_values_builder`](packed_long_values::PackedLongValues::monotonic_long_values_builder)
//!   compresses well when successive blocks follow affine functions.
//!
//! # On disk
//!
//! * [`Writer`], [`Reader`] and [`ReaderIterator`] use a known bit width for
//!   nonnegative values. The iterator provides fast sequential access with a
//!   small memory footprint. A reader provides random access by loading the
//!   values into memory or reading them from disk.
//! * [`block_packed_writer::BlockPackedWriter`] and
//!   [`block_packed_reader_iterator::BlockPackedReaderIterator`] split a stream into
//!   fixed-size blocks. They compress nearby values well and address up to about
//!   two billion times the block size in values.
//! * [`monotonic_block_packed_writer::MonotonicBlockPackedWriter`] and
//!   [`monotonic_block_packed_reader::MonotonicBlockPackedReader`] use the same
//!   idea for streams that follow a succession of affine functions. For sequential
//!   access, delta-encode the values and use `BlockPackedWriter` instead. This is
//!   why the monotonic format has no separate sequential reader.
//! * Lucene's `PackedDataOutput` and `PackedDataInput` support sequences in which
//!   each value can use a different number of bits.

pub(crate) mod abstract_block_packed_writer;
pub mod abstract_paged_mutable;
pub mod block_packed_reader_iterator;
pub mod block_packed_writer;
pub mod bulk_operation;
pub mod bulk_operation_packed;
pub(crate) mod bulk_operation_packed1;
pub(crate) mod bulk_operation_packed10;
pub(crate) mod bulk_operation_packed11;
pub(crate) mod bulk_operation_packed12;
pub(crate) mod bulk_operation_packed13;
pub(crate) mod bulk_operation_packed14;
pub(crate) mod bulk_operation_packed15;
pub(crate) mod bulk_operation_packed16;
pub(crate) mod bulk_operation_packed17;
pub(crate) mod bulk_operation_packed18;
pub(crate) mod bulk_operation_packed19;
pub(crate) mod bulk_operation_packed2;
pub(crate) mod bulk_operation_packed20;
pub(crate) mod bulk_operation_packed21;
pub(crate) mod bulk_operation_packed22;
pub(crate) mod bulk_operation_packed23;
pub(crate) mod bulk_operation_packed24;
pub(crate) mod bulk_operation_packed3;
pub(crate) mod bulk_operation_packed4;
pub(crate) mod bulk_operation_packed5;
pub(crate) mod bulk_operation_packed6;
pub(crate) mod bulk_operation_packed7;
pub(crate) mod bulk_operation_packed8;
pub(crate) mod bulk_operation_packed9;
pub(crate) mod bulk_operation_packed_enum;
pub(crate) mod bulk_operation_packed_single_block;
pub(crate) mod delta_packed_long_values;
pub mod direct_monotonic_reader;
pub mod direct_monotonic_writer;
pub mod direct_reader;
pub mod direct_writer;
pub mod format_behavior;
pub mod growable_writer;
pub mod monotonic_block_packed_reader;
pub mod monotonic_block_packed_writer;
pub mod monotonic_long_values;
pub mod mutable_enum;
pub(crate) mod mutable_packed64_enum;
pub mod packed64;
pub(crate) mod packed64_single_block;
pub mod packed_ints;
pub mod packed_long_values;
pub(crate) mod packed_reader_iterator;
pub(crate) mod packed_writer;
pub mod paged_growable_writer;
pub mod paged_mutable;
mod read_enum;

pub use format_behavior::*;
pub use packed_ints::*;
pub use packed64_single_block::*;
