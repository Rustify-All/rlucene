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
use crate::core::search::doc_id_stream::{DocIdStream, DocIdStreamConsumer};
use crate::core::search::leaf_collector::LeafCollector;
use crate::core::search::scorable::Scorable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::search::asserting_scorable::AssertingScorable;
use crate::test_framework::core::search::test_collector::TestDocIdStream;
use std::fmt::{Display, Formatter};

/// Wraps another Collector and checks that order is respected.
pub(crate) struct AssertingLeafCollector<L> {
  in_: L,
  min: i32,
  max: i32,
  last_collected: i32,
  finish_called: bool,
}

impl<L> AssertingLeafCollector<L> {
  pub(crate) fn new(in_: L, min: i32, max: i32) -> Self {
    Self {
      in_,
      min,
      max,
      last_collected: -1,
      finish_called: false,
    }
  }
}

impl<L> Display for AssertingLeafCollector<L>
where
  L: LeafCollector,
{
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "AssertingLeafCollector({})", self.in_)
  }
}

impl<L> LeafCollector for AssertingLeafCollector<L>
where
  L: LeafCollector,
{
  type CompetitiveIterator<'a>
    = L::CompetitiveIterator<'a>
  where
    Self: 'a;

  fn set_scorer<SC: Scorable + ?Sized>(&mut self, mut scorer: &mut SC) -> Result<()> {
    self
      .in_
      .set_scorer(&mut AssertingScorable::wrap(&mut scorer))
  }

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, mut scorer: &mut SC) -> Result<()> {
    assert!(
      doc > self.last_collected,
      "Out of order : {} {}",
      self.last_collected,
      doc
    );
    assert!(doc >= self.min, "Out of range: {} < {}", doc, self.min);
    assert!(doc < self.max, "Out of range: {} >= {}", doc, self.max);
    self
      .in_
      .collect(doc, &mut AssertingScorable::wrap(&mut scorer))?;
    self.last_collected = doc;
    Ok(())
  }

  fn collect_stream<DS: DocIdStream + ?Sized, SC: Scorable + ?Sized>(
    &mut self,
    mut stream: &mut DS,
    mut scorer: &mut SC,
  ) -> Result<()> {
    let mut asserting_stream =
      AssertingDocIdStream::new(&mut stream, &mut self.last_collected, self.min, self.max);
    let mut asserting_scorable = AssertingScorable::wrap(&mut scorer);
    self
      .in_
      .collect_stream(&mut asserting_stream, &mut asserting_scorable)
  }

  fn competitive_iterator(&mut self) -> Result<Option<Self::CompetitiveIterator<'_>>> {
    // Forward once; re-fetching the iterator on next_doc/advance would change
    // accessor calls and error ordering.
    self.in_.competitive_iterator()
  }

  fn finish(&mut self) -> Result<()> {
    assert!(!self.finish_called);
    self.finish_called = true;
    self.in_.finish()
  }
}

struct AssertingDocIdStream<'a> {
  stream: &'a mut dyn TestDocIdStream,
  last_collected: &'a mut i32,
  min: i32,
  max: i32,
  consumed: bool,
}

impl<'a> AssertingDocIdStream<'a> {
  fn new(
    stream: &'a mut dyn TestDocIdStream,
    last_collected: &'a mut i32,
    min: i32,
    max: i32,
  ) -> Self {
    Self {
      stream,
      last_collected,
      min,
      max,
      consumed: false,
    }
  }
}

impl DocIdStream for AssertingDocIdStream<'_> {
  fn for_each<DC: DocIdStreamConsumer + ?Sized>(&mut self, mut consumer: &mut DC) -> Result<()> {
    assert!(
      !self.consumed,
      "A terminal operation has already been called"
    );
    let mut asserting_consumer = AssertingDocIdStreamConsumer {
      consumer: &mut consumer,
      last_collected: self.last_collected,
      min: self.min,
      max: self.max,
    };
    self.stream.erased_for_each(&mut asserting_consumer)?;
    self.consumed = true;
    Ok(())
  }

  fn count<SC: Scorable + ?Sized>(&mut self, mut scorer: &mut SC) -> Result<i32> {
    assert!(
      !self.consumed,
      "A terminal operation has already been called"
    );
    let count = self
      .stream
      .erased_count(&mut AssertingScorable::wrap(&mut scorer))?;
    self.consumed = true;
    Ok(count)
  }
}

struct AssertingDocIdStreamConsumer<'a> {
  consumer: &'a mut dyn DocIdStreamConsumer,
  last_collected: &'a mut i32,
  min: i32,
  max: i32,
}

impl AssertingDocIdStreamConsumer<'_> {
  fn check_doc(&self, doc: i32) {
    assert!(
      doc > *self.last_collected,
      "Out of order : {} {}",
      self.last_collected,
      doc
    );
    assert!(doc >= self.min, "Out of range: {} < {}", doc, self.min);
    assert!(doc < self.max, "Out of range: {} >= {}", doc, self.max);
  }
}

impl DocIdStreamConsumer for AssertingDocIdStreamConsumer<'_> {
  fn accept(&mut self, doc: i32) -> Result<()> {
    self.check_doc(doc);
    self.consumer.accept(doc)?;
    *self.last_collected = doc;
    Ok(())
  }

  fn accept_with_score(&mut self, doc: i32, score: f32) -> Result<()> {
    self.check_doc(doc);
    self.consumer.accept_with_score(doc, score)?;
    *self.last_collected = doc;
    Ok(())
  }
}
