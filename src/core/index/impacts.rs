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
use crate::core::index::impact::Impact;
use crate::core::util::error::lucene_error::Result;

/// Frequency and norm pairs that bound scores in upcoming ranges of documents.
pub trait Impacts {
  /// Returns the positive number of levels available at the current position.
  /// The number can change while traversing a single postings list.
  fn num_levels(&self) -> usize;

  /// Returns the inclusive upper document ID covered by [`Self::get_impacts`]
  /// at this level. Higher levels cover at least as far.
  fn get_doc_id_upto(&self, level: usize) -> i32;

  /// Returns a nonempty vector of bounds for this level, sorted by increasing
  /// frequency and increasing unsigned norm. Entries support direct indexing.
  /// The bounds apply through [`Self::get_doc_id_upto`], inclusive.
  ///
  /// For each actual posting in range, at least one returned pair must score
  /// as high as that posting. The pairs themselves need not occur in the index.
  fn get_impacts(&self, level: usize) -> Result<Vec<Impact>>;
}
macro_rules! define_impacts_enum {
    (
        $enum_name:ident,
        [$($V:ident),+ $(,)?]
    ) => {
        pub enum $enum_name<$($V),+> {
            $($V($V)),+
        }

        impl<$($V),+> Impacts for $enum_name<$($V),+>
        where
            $($V: Impacts,)+
        {
            fn num_levels(&self) -> usize {
                match self {
                    $(Self::$V(t) => t.num_levels(),)+
                }
            }

            fn get_doc_id_upto(&self, level: usize) -> i32 {
                match self {
                    $(Self::$V(t) => t.get_doc_id_upto(level),)+
                }
            }

            fn get_impacts(&self, level: usize) -> Result<Vec<Impact>> {
                match self {
                    $(Self::$V(t) => t.get_impacts(level),)+
                }
            }
        }
    };
}
define_impacts_enum!(ImpactsEnum2, [A, B]);
