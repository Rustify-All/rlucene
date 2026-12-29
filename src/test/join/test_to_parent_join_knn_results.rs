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
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions, NO_MORE_DOCS,
};
use crate::core::search::knn_collector::KnnCollector;
use crate::core::util::bit_set;
use crate::core::util::error::lucene_error::Result;
use crate::join::diversifying_nearest_children_knn_collector::DiversifyingNearestChildrenKnnCollector;
use crate::test_framework::core::util::lucene_test_case::random;
use crate::test_framework::{array_equals_f32, f32_equals};
use rand::RngExt;
use rand::prelude::SliceRandom;
#[allow(dead_code)] // for quick search
struct TestToParentJoinKnnResults;

#[test]
fn test_neighbors_product() -> Result<()> {
  // make sure we have the sign correct
  let parent_bit_set = bit_set::of(&mut IntArrayDocIdSetIterator::new(&[1, 3, 5], 3), 6)?;
  let mut nn = DiversifyingNearestChildrenKnnCollector::new(2, i32::MAX as usize, parent_bit_set)?;
  assert!(nn.collect(2, 0.5)?);
  assert!(nn.collect(0, 0.2)?);
  assert!(nn.collect(4, 1.0)?);
  assert!(f32_equals(0.5, nn.min_competitive_similarity()?, 0.0));
  let top_docs = nn.top_docs()?;
  assert!(f32_equals(top_docs.score_docs[0].score, 1.0, 0.0));
  assert!(f32_equals(top_docs.score_docs[1].score, 0.5, 0.0));
  Ok(())
}

#[test]
fn test_insertions() -> Result<()> {
  let nodes = [4, 1, 5, 7, 8, 10, 2];
  let scores = [1.0, 0.5, 0.6, 2.0, 2.0, 1.2, 4.0];
  let parent_bit_set = bit_set::of(&mut IntArrayDocIdSetIterator::new(&[3, 6, 9, 12], 4), 13)?;
  let mut results =
    DiversifyingNearestChildrenKnnCollector::new(7, i32::MAX as usize, parent_bit_set)?;
  for i in 0..nodes.len() {
    results.collect(nodes[i], scores[i])?;
  }
  let top_docs = results.top_docs()?;
  let mut sorted_nodes = vec![0; top_docs.score_docs.len()];
  let mut sorted_scores = vec![0.0; top_docs.score_docs.len()];
  for (i, hit) in top_docs.score_docs.iter().enumerate() {
    sorted_nodes[i] = hit.doc;
    sorted_scores[i] = hit.score;
  }
  assert_eq!(&[2, 7, 10, 4], sorted_nodes.as_slice());
  assert!(array_equals_f32(&[4.0, 2.0, 1.2, 1.0], &sorted_scores, 0.0));
  Ok(())
}

#[test]
fn test_insertion_with_overflow() -> Result<()> {
  let nodes = [4, 1, 5, 7, 8, 10, 2, 12, 14];
  let scores = [1.0, 0.5, 0.6, 2.0, 2.0, 3.0, 4.0, 1.0, 0.2];
  let parent_bit_set = bit_set::of(
    &mut IntArrayDocIdSetIterator::new(&[3, 6, 9, 11, 13, 15], 6),
    16,
  )?;
  let mut results =
    DiversifyingNearestChildrenKnnCollector::new(5, i32::MAX as usize, parent_bit_set)?;
  for i in 0..nodes.len() - 1 {
    results.collect(nodes[i], scores[i])?;
  }
  assert!(!results.collect(nodes[nodes.len() - 1], scores[nodes.len() - 1])?);
  let mut sorted_nodes = [0; 5];
  let mut sorted_scores = [0.0; 5];
  let top_docs = results.top_docs()?;
  for (i, hit) in top_docs.score_docs.iter().enumerate() {
    sorted_nodes[i] = hit.doc;
    sorted_scores[i] = hit.score;
  }
  assert_eq!([2, 10, 7, 4, 12], sorted_nodes);
  assert!(array_equals_f32(
    &[4.0, 3.0, 2.0, 1.0, 1.0],
    &sorted_scores,
    0.0,
  ));
  Ok(())
}

#[test]
fn test_random_insertions_with_overflow() -> Result<()> {
  let mut random = random();
  let mut parents = [0; 100];
  let mut children = Vec::new();
  let mut children_scores = Vec::new();
  let mut previous_parent = -1;
  let mut next_parent = random.random_range(0..50) + 2;
  for parent in &mut parents {
    for j in previous_parent + 1..next_parent {
      children.push(j);
      children_scores.push(random.random::<f32>());
    }
    *parent = next_parent;
    previous_parent = next_parent;
    next_parent = random.random_range(0..50) + 2 + previous_parent;
  }
  children.shuffle(&mut random);
  let parent_bit_set = bit_set::of(
    &mut IntArrayDocIdSetIterator::new(&parents, parents.len()),
    (next_parent + 1) as usize,
  )?;
  let mut results =
    DiversifyingNearestChildrenKnnCollector::new(20, i32::MAX as usize, parent_bit_set)?;
  for i in 0..children.len() {
    results.collect(children[i] as usize, children_scores[i])?;
  }
  Ok(())
}

struct IntArrayDocIdSetIterator<'a> {
  docs: &'a [i32],
  length: usize,
  i: usize,
  doc: i32,
}

impl<'a> IntArrayDocIdSetIterator<'a> {
  fn new(docs: &'a [i32], length: usize) -> Self {
    Self {
      docs,
      length,
      i: 0,
      doc: -1,
    }
  }
}

impl DocIdSetIteratorExtensions for IntArrayDocIdSetIterator<'_> {}
impl BitSetIteratorAccess for IntArrayDocIdSetIterator<'_> {}

impl DocIdSetIterator for IntArrayDocIdSetIterator<'_> {
  fn doc_id(&self) -> i32 {
    self.doc
  }

  fn next_doc(&mut self) -> Result<i32> {
    if self.i >= self.length {
      return Ok(NO_MORE_DOCS);
    }
    self.doc = self.docs[self.i];
    self.i += 1;
    Ok(self.doc)
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    let mut bound = 1;
    // given that we use this for small arrays only, this is very unlikely to overflow
    while self.i + bound < self.length && self.docs[self.i + bound] < target {
      bound *= 2;
    }
    let start = self.i + bound / 2;
    let end = (self.i + bound + 1).min(self.length);
    self.i = start
      + self.docs[start..end]
        .binary_search(&target)
        .unwrap_or_else(|i| i);
    self.doc = self.docs[self.i];
    self.i += 1;
    Ok(self.doc)
  }

  fn cost(&self) -> Result<i64> {
    Ok(self.length as i64)
  }
}
