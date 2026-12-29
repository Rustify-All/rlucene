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
//! [Finite state transducers](https://en.wikipedia.org/wiki/Finite_state_transducer) (FSTs).
//!
//! * Sorted inputs allow fast construction of a minimal FST with little working memory.
//! * Encoding states as bytes reduces per-state storage and speeds up deserialization.
//! * [`outputs::Outputs`] lets callers choose the output representation.
//! * [`util::Util::shortest_paths`] finds the N shortest paths by weight.
//! * [`ints_ref_fst_enum::IntsRefFSTEnum`] and [`bytes_ref_fst_enum::BytesRefFSTEnum`]
//!   enumerate entries in key order like a sorted map.
//!
//! # Building and querying an FST
//!
//! Supply text keys in Unicode code point order. Comparing UTF-8 byte slices
//! or UTF-32 code points gives this order. Comparing UTF-16 code units can
//! place supplementary characters before some characters in the basic
//! multilingual plane and cause construction to fail.
//!
//! ```rust
//! use rlucene::core::index::BytesRef;
//! use rlucene::core::store::dummy::dummy_index_output::DummyIndexOutput;
//! use rlucene::core::util::{Comparator, error::lucene_error::Result, ints_ref_builder::IntsRefBuilder};
//! use rlucene::core::util::fst_impl::{
//!     bytes_ref_fst_enum::BytesRefFSTEnum, fst::{FST, InputType}, fst_compiler::Builder,
//!     positive_int_outputs::PositiveIntOutputs, util::Util,
//! };
//!
//! # fn main() -> Result<()> {
//! let outputs = PositiveIntOutputs::get_singleton().clone();
//! let mut compiler = Builder::<_, DummyIndexOutput>::new(InputType::Byte1, outputs).build()?;
//! let mut scratch = IntsRefBuilder::new();
//! for (key, value) in [("cat", 5), ("dog", 7), ("dogs", 12)] {
//!     Util::to_ints_ref(&BytesRef::<Vec<u8>>::from_string(key), &mut scratch)?;
//!     compiler.add(scratch.get(), Some(value))?;
//! }
//! let metadata = compiler.compile()?.expect("three keys");
//! let fst = FST::from_fst_reader(metadata, compiler.get_fst_reader()?).expect("valid FST");
//!
//! // Look up a key.
//! let dog = BytesRef::<Vec<u8>>::from_string("dog");
//! assert_eq!(Util::get_from_bytes(&fst, &dog)?, Some(Some(7)));
//!
//! // Take the three shortest paths in increasing order of output weight.
//! #[derive(Clone)]
//! struct ByWeight;
//! impl Comparator<Option<i64>> for ByWeight {
//!     const TYPE: &'static str = "ByWeight";
//!     fn compare(&self, a: &Option<i64>, b: &Option<i64>) -> Result<i32> {
//!         Ok(a.unwrap_or(0).cmp(&b.unwrap_or(0)) as i32)
//!     }
//! }
//! let paths = Util::shortest_paths(&fst, &fst.get_first_arc_owned(), None, ByWeight, 3, true)?;
//! for (path, (key, weight)) in paths.top_n.iter().zip([("cat", 5), ("dog", 7), ("dogs", 12)]) {
//!     Util::to_ints_ref(&BytesRef::<Vec<u8>>::from_string(key), &mut scratch)?;
//!     assert_eq!(&path.input, scratch.get());
//!     assert_eq!(path.output, Some(weight));
//! }
//!
//! // Enumerate key-value pairs in order. Like a terms enumerator, this also supports seeking.
//! let mut entries = BytesRefFSTEnum::new(fst)?;
//! while let Some(entry) = entries.next_value()? {
//!     println!("{} {:?}", entry.input.utf8_to_string()?, entry.output);
//! }
//! # Ok(())
//! # }
//! ```
//!
//! The outputs in this example are also sorted. This is a prerequisite for
//! Lucene's reverse lookup by output, `Util.getByOutput`, which returns the key
//! `dogs` for 12. The Rust enumerator can also find that pair by scanning the
//! entries and checking for `entry.output == Some(12)`.

pub mod bit_table_util;
pub mod byte_block_pool_reverse_bytes_reader;
pub mod byte_sequence_outputs;
pub mod bytes_ref_fst_enum;
pub(crate) mod dummy;
pub mod fst;
pub mod fst_compiler;
pub mod fst_enum;
pub mod fst_reader;
pub(crate) mod growable_byte_array_data_output;
pub mod int_sequence_outputs;
pub mod ints_ref_fst_enum;
pub mod no_outputs;
pub(crate) mod node_hash;
pub mod off_heap_fst_store;
pub mod on_heap_fst_store;
pub mod outputs;
pub mod positive_int_outputs;
mod read_write_data_output;
pub mod reverse_bytes_reader;
pub mod reverse_random_access_reader;
pub mod util;
