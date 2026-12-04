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
use crate::core::index::point_values::{IntersectVisitor, Relation};
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::ints_ref::IntsRef;

trait ErasedIntersectVisitor {
  fn visit(&mut self, doc_id: i32) -> Result<()>;
  fn visit_docs(&mut self, docs: &mut dyn DocIdSetIterator) -> Result<()>;
  fn visit_ints(&mut self, docs: &IntsRef<Vec<i32>>) -> Result<()>;
  fn visit_value(&mut self, doc_id: i32, value: &[u8]) -> Result<()>;
  fn visit_docs_with_value(&mut self, docs: &mut dyn DocIdSetIterator, value: &[u8]) -> Result<()>;
  fn compare(&self, min: &[u8], max: &[u8]) -> Result<Relation>;
  fn grow(&mut self, count: usize) -> Result<()>;
}

impl<V: IntersectVisitor> ErasedIntersectVisitor for V {
  fn visit(&mut self, doc_id: i32) -> Result<()> {
    IntersectVisitor::visit(self, doc_id)
  }

  fn visit_docs(&mut self, mut docs: &mut dyn DocIdSetIterator) -> Result<()> {
    self.visit_with_iterator(&mut docs)
  }

  fn visit_ints(&mut self, docs: &IntsRef<Vec<i32>>) -> Result<()> {
    self.visit_with_ints_ref(docs)
  }

  fn visit_value(&mut self, doc_id: i32, value: &[u8]) -> Result<()> {
    self.visit_with_packed_value(doc_id, value)
  }

  fn visit_docs_with_value(
    &mut self,
    mut docs: &mut dyn DocIdSetIterator,
    value: &[u8],
  ) -> Result<()> {
    self.visit_iterator_with_packed_value(&mut docs, value)
  }

  fn compare(&self, min: &[u8], max: &[u8]) -> Result<Relation> {
    IntersectVisitor::compare(self, min, max)
  }

  fn grow(&mut self, count: usize) -> Result<()> {
    IntersectVisitor::grow(self, count)
  }
}

/// Reuses point-tree traversal code across the unit tests' visitor types.
pub(crate) struct TestIntersectVisitor<'a>(&'a mut dyn ErasedIntersectVisitor);

impl<'a> TestIntersectVisitor<'a> {
  pub(crate) fn new(visitor: &'a mut impl IntersectVisitor) -> Self {
    Self(visitor)
  }
}

impl IntersectVisitor for TestIntersectVisitor<'_> {
  fn visit(&mut self, doc_id: i32) -> Result<()> {
    self.0.visit(doc_id)
  }

  fn visit_with_iterator<I: DocIdSetIterator>(&mut self, iterator: &mut I) -> Result<()> {
    self.0.visit_docs(iterator)
  }

  fn visit_with_ints_ref(&mut self, ints_ref: &IntsRef<Vec<i32>>) -> Result<()> {
    self.0.visit_ints(ints_ref)
  }

  fn visit_with_packed_value(&mut self, doc_id: i32, packed_value: &[u8]) -> Result<()> {
    self.0.visit_value(doc_id, packed_value)
  }

  fn visit_iterator_with_packed_value<I: DocIdSetIterator>(
    &mut self,
    iterator: &mut I,
    packed_value: &[u8],
  ) -> Result<()> {
    self.0.visit_docs_with_value(iterator, packed_value)
  }

  fn compare(&self, min_packed_value: &[u8], max_packed_value: &[u8]) -> Result<Relation> {
    self.0.compare(min_packed_value, max_packed_value)
  }

  fn grow(&mut self, count: usize) -> Result<()> {
    self.0.grow(count)
  }
}
