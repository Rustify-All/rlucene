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
use super::*;

pub(super) struct FilteringIntervalIterator<P> {
  pub(super) base: ConjunctionIntervalIterator<P>,
  pub(super) bpos: bool,
}

impl<P: PostingsEnum> FilteringIntervalIterator<P> {
  pub(super) fn new(subs: Vec<IntervalIteratorEnum<P>>) -> Result<Self> {
    Ok(Self {
      base: ConjunctionIntervalIterator::new(subs)?,
      bpos: false,
    })
  }

  // Borrow Java's a and b from the same cursors used for document intersection.
  pub(super) fn inputs_mut(
    &mut self,
  ) -> (&mut IntervalIteratorEnum<P>, &mut IntervalIteratorEnum<P>) {
    let (left, right) = self.base.approximation.all_disi.split_at_mut(1);
    (&mut left[0], &mut right[0])
  }

  pub(super) fn start(&self) -> Result<i32> {
    if !self.bpos {
      return Ok(NO_MORE_INTERVALS);
    }
    self.base.approximation.all_disi[0].start()
  }

  pub(super) fn end(&self) -> Result<i32> {
    if !self.bpos {
      return Ok(NO_MORE_INTERVALS);
    }
    self.base.approximation.all_disi[0].end()
  }

  pub(super) fn gaps(&self) -> Result<i32> {
    self.base.approximation.all_disi[0].gaps()
  }

  pub(super) fn reset(&mut self) -> Result<()> {
    self.bpos = self.base.approximation.all_disi[1].next_interval()? != NO_MORE_INTERVALS;
    Ok(())
  }
}

// The anonymous subclasses in combine() only override nextInterval.
macro_rules! filtering_interval_methods {
  () => {
    fn start(&self) -> Result<i32> {
      self.filtering.start()
    }

    fn end(&self) -> Result<i32> {
      self.filtering.end()
    }

    fn gaps(&self) -> Result<i32> {
      self.filtering.gaps()
    }

    fn match_cost(&self) -> f32 {
      self.filtering.base.cost
    }
  };
}
pub(super) use filtering_interval_methods;
