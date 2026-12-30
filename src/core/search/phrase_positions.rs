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
use crate::core::index::postings_enum::PostingsEnum;
use crate::core::index::term::Term;
use crate::core::util::error::lucene_error::Result;

/// Position of a term in a document that takes into account the term offset
/// within the phrase.
pub struct PhrasePositions {
  /// Document position minus the term’s offset in the phrase.
  pub(crate) position: i32,
  /// Positions still available before the next read. A failed read at zero
  /// also decrements the counter, leaving it negative.
  pub(crate) count: i32,
  /// Position in the phrase.
  pub(crate) offset: i32,
  /// Ordinal within this matcher, used to break ties in the position queue.
  pub(crate) ord: usize,
  // Index into the matcher's postings streams for document and position advances.
  pub(crate) postings_idx: usize,
  /// Repetition group identifier.
  /// None indicates that this is not a repeating `PhrasePositions`.
  pub(crate) rpt_group: Option<usize>,
  /// Index within the repetition group.
  pub(crate) rpt_ind: usize,
  /// Terms associated with this position, used for repetition initialization.
  pub(crate) terms: Box<[Term]>,
}
impl PhrasePositions {
  pub(crate) fn new(postings: usize, offset: i32, ord: usize, terms: Vec<Term>) -> Result<Self> {
    Ok(Self {
      postings_idx: postings,
      offset,
      ord,
      terms: terms.into_boxed_slice(),
      position: 0,
      count: 0,
      rpt_group: None,
      rpt_ind: 0,
    })
  }

  pub(crate) fn first_position<PE: PostingsEnum>(&mut self, postings: &mut PE) -> Result<()> {
    // Load the term frequency and consume the first position for this document.
    self.count = postings.freq()?;
    self.next_position(postings)?;
    Ok(())
  }

  /// Reads the next occurrence and subtracts the term’s phrase offset from its
  /// document position. All terms of an exact match have the same adjusted
  /// position. Returns `false` once no positions remain.
  pub(crate) fn next_position<PE: PostingsEnum>(&mut self, postings: &mut PE) -> Result<bool> {
    let count = self.count;
    self.count = count.wrapping_sub(1);
    if count > 0 {
      self.position = postings.next_position()? - self.offset;
      Ok(true)
    } else {
      Ok(false)
    }
  }
}
