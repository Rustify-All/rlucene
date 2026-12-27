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
use crate::core::search::conjunction_disi::{ConjunctionDISI, ConjunctionDISIEnum};

pub(super) struct ConjunctionIntervalIterator<P> {
  pub(super) approximation: ConjunctionDISI<IntervalIteratorEnum<P>>,
  pub(super) cost: f32,
}

impl<P: PostingsEnum> ConjunctionIntervalIterator<P> {
  pub(super) fn new(sub_iterators: Vec<IntervalIteratorEnum<P>>) -> Result<Self> {
    if sub_iterators.len() < 2 {
      return Err(LuceneError::illegal_argument(
        "Cannot make a ConjunctionDISI of less than 2 iterators",
      ));
    }
    // ConjunctionUtils.intersectIterators. The approximation owns the same
    // sub-iterators used for positions and keeps them in source order.
    let ConjunctionDISIEnum::A(approximation) = ConjunctionDISI::create_conjunction(sub_iterators)?
    else {
      return Err(LuceneError::illegal_state(
        "Interval iterators do not support bit-set access",
      ));
    };
    let mut cost = 0.0;
    for it in &approximation.all_disi {
      cost += it.match_cost();
    }
    Ok(Self {
      approximation,
      cost,
    })
  }
}

// The Java base invokes the concrete iterator's reset only after a successful
// document advance. Implement the inherited methods on each concrete Rust type.
// The optional parent supplies the reset inherited from FilteringIntervalIterator.
macro_rules! impl_conjunction_doc_iterator {
  ($iterator:ident $(, $parent:ident)?) => {
    impl<P> DocIdSetIteratorExtensions for $iterator<P> {}
    impl<P> BitSetIteratorAccess for $iterator<P> {}

    impl<P: PostingsEnum> DocIdSetIterator for $iterator<P> {
      fn doc_id(&self) -> i32 {
        self$(.$parent)?.base.approximation.doc_id()
      }

      fn next_doc(&mut self) -> Result<i32> {
        let doc = self$(.$parent)?.base.approximation.next_doc()?;
        if doc != NO_MORE_DOCS {
          self$(.$parent)?.reset()?;
        }
        Ok(doc)
      }

      fn advance(&mut self, target: i32) -> Result<i32> {
        let doc = self$(.$parent)?.base.approximation.advance(target)?;
        if doc != NO_MORE_DOCS {
          self$(.$parent)?.reset()?;
        }
        Ok(doc)
      }

      fn cost(&self) -> Result<i64> {
        self$(.$parent)?.base.approximation.cost()
      }
    }

    impl<P: PostingsEnum> std::fmt::Display for $iterator<P> {
      fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:[{}->{}]", self.doc_id(), self.start().map_err(|_| std::fmt::Error)?, self.end().map_err(|_| std::fmt::Error)?)
      }
    }
  };
}

pub(super) use impl_conjunction_doc_iterator;
