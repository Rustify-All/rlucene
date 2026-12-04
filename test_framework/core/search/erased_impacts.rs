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

use crate::core::index::bytes_ref::BytesRefValueEnum;
use crate::core::index::impact::Impact;
use crate::core::index::impacts::Impacts;
use crate::core::index::impacts_enum::ImpactsEnum;
use crate::core::index::impacts_source::ImpactsSource;
use crate::core::index::postings_enum::PostingsEnum;
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions,
};
use crate::core::util::error::lucene_error::Result;
use crate::core::util::fixed_bit_set::FixedBitSet;
use crate::core::util::sparse_fixed_bit_set::SparseFixedBitSet;

trait ImpactsCursor: PostingsEnum {
  fn shallow_advance(&mut self, target: i32) -> Result<()>;
  fn impacts_snapshot(&self) -> Result<Box<dyn Impacts + '_>>;
}

impl<IE: ImpactsEnum> ImpactsCursor for IE {
  fn shallow_advance(&mut self, target: i32) -> Result<()> {
    self.advance_shallow(target)
  }

  fn impacts_snapshot(&self) -> Result<Box<dyn Impacts + '_>> {
    Ok(Box::new(self.get_impacts()?))
  }
}

impl Impacts for Box<dyn Impacts + '_> {
  fn num_levels(&self) -> usize {
    (**self).num_levels()
  }

  fn get_doc_id_upto(&self, level: usize) -> i32 {
    (**self).get_doc_id_upto(level)
  }

  fn get_impacts(&self, level: usize) -> Result<Vec<Impact>> {
    (**self).get_impacts(level)
  }
}

pub trait ScoringImpactsType {
  type Erased: ImpactsEnum + 'static;
}

impl<IE: ImpactsEnum> ScoringImpactsType for IE {
  type Erased = ErasedScoringImpacts;
}

/// The common impacts cursor used by test scorers after they take ownership.
pub struct ErasedScoringImpacts(Box<dyn ImpactsCursor>);

impl ErasedScoringImpacts {
  pub(crate) fn new(impacts: impl ImpactsEnum + 'static) -> Self {
    Self(Box::new(impacts))
  }
}

impl DocIdSetIteratorExtensions for ErasedScoringImpacts {
  fn get_fixed_bit_set(&self) -> Option<&FixedBitSet> {
    self.0.get_fixed_bit_set()
  }

  fn get_sparse_fixed_bit_set(&self) -> Option<&SparseFixedBitSet> {
    self.0.get_sparse_fixed_bit_set()
  }

  fn get_doc_base_fixed_bit_set(&self) -> Option<(usize, &FixedBitSet)> {
    self.0.get_doc_base_fixed_bit_set()
  }
}

impl BitSetIteratorAccess for ErasedScoringImpacts {
  fn is_bit_iter(&self) -> bool {
    self.0.is_bit_iter()
  }

  fn get(&self, index: usize) -> Result<bool> {
    self.0.get(index)
  }

  fn set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.0.set_doc_id(doc)
  }

  fn bit_set_length(&self) -> Result<usize> {
    self.0.bit_set_length()
  }
}

impl DocIdSetIterator for ErasedScoringImpacts {
  fn doc_id(&self) -> i32 {
    self.0.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.0.next_doc()
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.0.advance(target)
  }

  fn slow_advance(&mut self, target: i32) -> Result<i32> {
    self.0.slow_advance(target)
  }

  fn cost(&self) -> Result<i64> {
    self.0.cost()
  }
}

impl PostingsEnum for ErasedScoringImpacts {
  fn freq(&mut self) -> Result<i32> {
    self.0.freq()
  }

  fn next_position(&mut self) -> Result<i32> {
    self.0.next_position()
  }

  fn start_offset(&self) -> Result<i32> {
    self.0.start_offset()
  }

  fn end_offset(&self) -> Result<i32> {
    self.0.end_offset()
  }

  fn get_payload(&self) -> Result<Option<BytesRefValueEnum<'_>>> {
    self.0.get_payload()
  }
}

impl ImpactsSource for ErasedScoringImpacts {
  type Impacts<'a> = Box<dyn Impacts + 'a>;

  fn advance_shallow(&mut self, target: i32) -> Result<()> {
    self.0.shallow_advance(target)
  }

  fn get_impacts(&self) -> Result<Self::Impacts<'_>> {
    self.0.impacts_snapshot()
  }
}

impl ImpactsEnum for ErasedScoringImpacts {}
