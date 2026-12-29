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

pub(super) struct RelativeIterator<P> {
  // Keep a and b in one allocation to break the recursive enum layout.
  pub(super) inputs: Box<[IntervalIteratorEnum<P>; 2]>,
  pub(super) bpos: bool,
}

impl<P> RelativeIterator<P> {
  pub(super) fn new(a: IntervalIteratorEnum<P>, b: IntervalIteratorEnum<P>) -> Self {
    Self {
      inputs: Box::new([a, b]),
      bpos: false,
    }
  }
}

impl<P: PostingsEnum> RelativeIterator<P> {
  pub(super) fn reset(&mut self) -> Result<()> {
    let [a, b] = self.inputs.as_mut();
    let doc = a.doc_id();
    self.bpos = b.doc_id() == doc || (b.doc_id() < doc && b.advance(doc)? == doc);
    Ok(())
  }
}

// Generate the shared document traversal methods for each concrete iterator.
// RelativeIterator resets after every document advance, even at NO_MORE_DOCS.
macro_rules! impl_relative_iterator {
  ($iterator:ident) => {
    impl<P> DocIdSetIteratorExtensions for $iterator<P> {}
    impl<P> BitSetIteratorAccess for $iterator<P> {}

    impl<P: PostingsEnum> DocIdSetIterator for $iterator<P> {
      fn doc_id(&self) -> i32 {
        self.base.inputs[0].doc_id()
      }

      fn next_doc(&mut self) -> Result<i32> {
        let doc = self.base.inputs[0].next_doc()?;
        self.base.reset()?;
        Ok(doc)
      }

      fn advance(&mut self, target: i32) -> Result<i32> {
        let doc = self.base.inputs[0].advance(target)?;
        self.base.reset()?;
        Ok(doc)
      }

      fn cost(&self) -> Result<i64> {
        self.base.inputs[0].cost()
      }
    }

    impl<P: PostingsEnum> std::fmt::Display for $iterator<P> {
      fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
          f,
          "{}:[{}->{}]",
          self.doc_id(),
          self.start().map_err(|_| std::fmt::Error)?,
          self.end().map_err(|_| std::fmt::Error)?
        )
      }
    }
  };
}
pub(super) use impl_relative_iterator;

macro_rules! relative_interval_methods {
  () => {
    fn start(&self) -> Result<i32> {
      self.base.inputs[0].start()
    }

    fn end(&self) -> Result<i32> {
      self.base.inputs[0].end()
    }

    fn gaps(&self) -> Result<i32> {
      self.base.inputs[0].gaps()
    }

    fn match_cost(&self) -> f32 {
      self.base.inputs[0].match_cost() + self.base.inputs[1].match_cost()
    }
  };
}
pub(super) use relative_interval_methods;
