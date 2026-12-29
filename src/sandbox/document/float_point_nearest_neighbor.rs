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
use crate::core::document::float_point::FloatPoint;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::point_values::{IntersectVisitor, PointTree, PointValues, Relation};
use crate::core::search::field_doc::FieldDoc;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::top_field_docs::TopFieldDocs;
use crate::core::search::total_hits::Relation::EqualTo;
use crate::core::search::total_hits::TotalHits;
use crate::core::util::CoreHelper;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::bits::Bits;
use crate::core::util::clone::TryClone;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::number::format_java_float;
use crate::core::util::priority_queue::{Compare, PriorityQueue};
use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::fmt::{Display, Formatter};

/// K-nearest-neighbor search over indexed N-dimensional floating-point values.
///
/// This API is experimental.
pub struct FloatPointNearestNeighbor;

struct Cell<PT> {
  index: PT,
  reader_index: usize,
  min_packed: Vec<u8>,
  max_packed: Vec<u8>,
  /// The smallest possible squared distance from the origin to a point in this cell.
  distance_squared: f64,
}

impl<PT> Cell<PT> {
  fn new(
    index: PT,
    reader_index: usize,
    min_packed: Vec<u8>,
    max_packed: Vec<u8>,
    distance_squared: f64,
  ) -> Self {
    Self {
      index,
      reader_index,
      min_packed,
      max_packed,
      distance_squared,
    }
  }
}

impl<PT> PartialEq for Cell<PT> {
  fn eq(&self, other: &Self) -> bool {
    self.cmp(other).is_eq()
  }
}

impl<PT> Eq for Cell<PT> {}

impl<PT> PartialOrd for Cell<PT> {
  fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
    Some(self.cmp(other))
  }
}

impl<PT> Ord for Cell<PT> {
  fn cmp(&self, other: &Self) -> Ordering {
    CoreHelper::compare_f64(self.distance_squared, other.distance_squared)
  }
}

struct CellComparator;

impl<PT> Compare<Cell<PT>> for CellComparator {
  fn less_than(&self, a: &Cell<PT>, b: &Cell<PT>) -> Result<bool> {
    Ok(a < b)
  }
}

impl<PT: Display> Display for Cell<PT> {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "Cell(readerIndex={} {} distanceSquared={})",
      self.reader_index,
      self.index,
      format_java_float(self.distance_squared)
    )
  }
}

struct NearestVisitor<'a, B: ?Sized> {
  cur_doc_base: i32,
  cur_live_docs: Option<&'a B>,
  top_n: usize,
  hit_queue: &'a mut BinaryHeap<NearestHit>,
  origin: &'a [f32],
  bottom_nearest_distance_squared: f64,
  bottom_nearest_distance_doc: i32,
}

impl<'a, B: ?Sized> NearestVisitor<'a, B> {
  fn new(hit_queue: &'a mut BinaryHeap<NearestHit>, top_n: usize, origin: &'a [f32]) -> Self {
    Self {
      cur_doc_base: 0,
      cur_live_docs: None,
      top_n,
      hit_queue,
      origin,
      bottom_nearest_distance_squared: f64::INFINITY,
      bottom_nearest_distance_doc: i32::MAX,
    }
  }
}

impl<B: Bits + ?Sized> IntersectVisitor for NearestVisitor<'_, B> {
  fn visit(&mut self, _doc_id: i32) -> Result<()> {
    Err(LuceneError::unsupported_operation("packed value required"))
  }

  fn visit_with_packed_value(&mut self, doc_id: i32, packed_value: &[u8]) -> Result<()> {
    // eprintln!("visit doc_id={doc_id} live_docs={:p}", &self.cur_live_docs);
    if let Some(live_docs) = self.cur_live_docs
      && !live_docs.get(doc_id as usize)?
    {
      return Ok(());
    }

    let mut distance_squared = 0.0;
    for (d, &value) in self.origin.iter().enumerate() {
      let offset = d * BitUtil::FLOAT_BYTES;
      let diff = f64::from(decode_dimension(packed_value, offset)?) - f64::from(value);
      distance_squared += diff * diff;
      if distance_squared > self.bottom_nearest_distance_squared {
        return Ok(());
      }
    }

    // let point = (0..self.origin.len())
    //   .map(|d| decode_dimension(packed_value, d * BitUtil::FLOAT_BYTES))
    //   .collect::<Result<Vec<_>>>()?;
    // eprintln!("visit doc_id={doc_id} distance_squared={distance_squared} value={point:?}");
    let full_doc_id = self.cur_doc_base + doc_id;
    if self.hit_queue.len() == self.top_n {
      // queue already full
      if distance_squared == self.bottom_nearest_distance_squared
        && full_doc_id > self.bottom_nearest_distance_doc
      {
        return Ok(());
      }
      let mut bottom = self
        .hit_queue
        .pop()
        .ok_or_else(|| LuceneError::illegal_state("hitQueue is empty"))?;
      // eprintln!("bottom distance_squared={}", bottom.distance_squared);
      bottom.doc_id = full_doc_id;
      bottom.distance_squared = distance_squared;
      self.hit_queue.push(bottom);
      self.update_bottom_nearest_distance()?;
      // eprintln!("keep1, now bottom={}", self.hit_queue.peek().unwrap());
    } else {
      self.hit_queue.push(NearestHit {
        doc_id: full_doc_id,
        distance_squared,
      });
      if self.hit_queue.len() == self.top_n {
        self.update_bottom_nearest_distance()?;
      }
      // eprintln!("keep2, new addition={}", NearestHit { doc_id: full_doc_id, distance_squared });
    }
    Ok(())
  }

  fn compare(&self, min_packed_value: &[u8], max_packed_value: &[u8]) -> Result<Relation> {
    if self.hit_queue.len() == self.top_n
      && FloatPointNearestNeighbor::point_to_rectangle_distance_squared(
        min_packed_value,
        max_packed_value,
        self.origin,
      )? > self.bottom_nearest_distance_squared
    {
      return Ok(Relation::CellOutsideQuery);
    }
    Ok(Relation::CellCrossesQuery)
  }
}

impl<B: ?Sized> NearestVisitor<'_, B> {
  fn update_bottom_nearest_distance(&mut self) -> Result<()> {
    let new_bottom = self
      .hit_queue
      .peek()
      .ok_or_else(|| LuceneError::illegal_state("hitQueue is empty"))?;
    self.bottom_nearest_distance_squared = new_bottom.distance_squared;
    self.bottom_nearest_distance_doc = new_bottom.doc_id;
    Ok(())
  }
}

/// Holds one hit from [`FloatPointNearestNeighbor::nearest`].
#[derive(Default, Clone)]
pub(crate) struct NearestHit {
  pub(crate) doc_id: i32,
  pub(crate) distance_squared: f64,
}

impl Display for NearestHit {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "NearestHit(docID={} distanceSquared={})",
      self.doc_id,
      format_java_float(self.distance_squared)
    )
  }
}

impl PartialEq for NearestHit {
  fn eq(&self, other: &Self) -> bool {
    self.cmp(other).is_eq()
  }
}

impl Eq for NearestHit {}

impl PartialOrd for NearestHit {
  fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
    Some(self.cmp(other))
  }
}

impl Ord for NearestHit {
  fn cmp(&self, other: &Self) -> Ordering {
    // The max-heap pops the most distant hit first. Break ties by higher doc ID.
    CoreHelper::compare_f64(self.distance_squared, other.distance_squared)
      .then_with(|| self.doc_id.cmp(&other.doc_id))
  }
}

impl FloatPointNearestNeighbor {
  fn nearest_in_readers<PV: PointValues, B: Bits>(
    readers: &[PV],
    live_docs: &[Option<B>],
    doc_bases: &[i32],
    top_n: usize,
    origin: &[f32],
  ) -> Result<Vec<NearestHit>> {
    // eprintln!("NEAREST readers={readers:p} live_docs={live_docs:p} origin={origin:?}");

    // Hold the closest points collected so far.
    // TODO: Use PriorityQueue::update_top to replace the worst hit without a pop and push.
    let mut hit_queue = BinaryHeap::with_capacity(top_n);

    // Holds all cells, sorted by closest to the point:
    // Equal-distance cells must retain the priority queue's tie behavior when polling.
    let mut cell_queue = PriorityQueue::new(readers.len(), CellComparator)?;
    let mut visitor = NearestVisitor::new(&mut hit_queue, top_n, origin);

    // Add root cell for each reader into the queue:
    for (i, reader) in readers.iter().enumerate() {
      let min_packed_value = reader
        .get_min_packed_value()?
        .ok_or_else(|| LuceneError::illegal_state("no points?"))?;
      let max_packed_value = reader
        .get_max_packed_value()?
        .ok_or_else(|| LuceneError::illegal_state("no points?"))?;
      let index_tree = reader.get_point_tree()?;
      let min_packed = reader
        .get_min_packed_value()?
        .ok_or_else(|| LuceneError::illegal_state("no points?"))?
        .into_owned();
      let max_packed = reader
        .get_max_packed_value()?
        .ok_or_else(|| LuceneError::illegal_state("no points?"))?
        .into_owned();
      cell_queue.add_with_growth(
        Cell::new(
          index_tree,
          i,
          min_packed,
          max_packed,
          Self::point_to_rectangle_distance_squared(&min_packed_value, &max_packed_value, origin)?,
        ),
        usize::MAX,
      )?;
    }

    while let Some(mut cell) = cell_queue.pop()? {
      // eprintln!("visit reader={} distance_squared={}", cell.reader_index, cell.distance_squared);
      if cell.distance_squared > visitor.bottom_nearest_distance_squared {
        break;
      }

      if !cell.index.move_to_child()? {
        // eprintln!("leaf");
        // Leaf block: visit all points and possibly collect them:
        visitor.cur_doc_base = doc_bases[cell.reader_index];
        visitor.cur_live_docs = live_docs[cell.reader_index].as_ref();
        cell.index.visit_doc_values(&mut visitor)?;
        // The visitor now has the base and live documents for this block's reader.
        // let bottom = visitor.hit_queue.peek().unwrap();
        // debug_assert!(bottom.distance_squared >= cell.distance_squared);
        // eprintln!("now {} hits", visitor.hit_queue.len());
      } else {
        // We must clone the index so that we can recurse left and right "concurrently":
        let new_index = cell.index.try_clone()?;

        let distance_left = Self::point_to_rectangle_distance_squared(
          &new_index.get_min_packed_value()?,
          &new_index.get_max_packed_value()?,
          origin,
        )?;
        if distance_left <= visitor.bottom_nearest_distance_squared {
          let min_packed = new_index.get_min_packed_value()?.into_owned();
          let max_packed = new_index.get_max_packed_value()?.into_owned();
          cell_queue.add_with_growth(
            Cell::new(
              new_index,
              cell.reader_index,
              min_packed,
              max_packed,
              distance_left,
            ),
            usize::MAX,
          )?;
        }

        if cell.index.move_to_sibling()? {
          let distance_right = Self::point_to_rectangle_distance_squared(
            &cell.index.get_min_packed_value()?,
            &cell.index.get_max_packed_value()?,
            origin,
          )?;
          if distance_right <= visitor.bottom_nearest_distance_squared {
            match cell.index.get_min_packed_value()? {
              Cow::Borrowed(value) => value.clone_into(&mut cell.min_packed),
              Cow::Owned(value) => cell.min_packed = value,
            }
            match cell.index.get_max_packed_value()? {
              Cow::Borrowed(value) => value.clone_into(&mut cell.max_packed),
              Cow::Owned(value) => cell.max_packed = value,
            }
            cell_queue.add_with_growth(
              Cell::new(
                cell.index,
                cell.reader_index,
                cell.min_packed,
                cell.max_packed,
                distance_right,
              ),
              usize::MAX,
            )?;
          }
        }
      }
    }

    let mut hits = vec![NearestHit::default(); hit_queue.len()];
    for hit in hits.iter_mut().rev() {
      *hit = hit_queue
        .pop()
        .ok_or_else(|| LuceneError::illegal_state("hitQueue is empty"))?;
    }
    Ok(hits)
  }

  fn point_to_rectangle_distance_squared(
    min_packed_value: &[u8],
    max_packed_value: &[u8],
    value: &[f32],
  ) -> Result<f64> {
    let mut sum_of_squared_diffs = 0.0;
    for (i, &v) in value.iter().enumerate() {
      let offset = i * BitUtil::FLOAT_BYTES;
      let min = f64::from(decode_dimension(min_packed_value, offset)?);
      if f64::from(v) < min {
        let diff = min - f64::from(v);
        sum_of_squared_diffs += diff * diff;
        continue;
      }
      let max = f64::from(decode_dimension(max_packed_value, offset)?);
      if f64::from(v) > max {
        let diff = max - f64::from(v);
        sum_of_squared_diffs += diff * diff;
      }
    }
    Ok(sum_of_squared_diffs)
  }

  /// Finds the nearest indexed points in order of increasing Euclidean distance.
  /// Each [`FieldDoc`] contains the distance as an `f32` sort value. Multiple points
  /// in the same document can each contribute a hit.
  pub fn nearest<IRC, SIM, O: AsRef<[f32]>>(
    searcher: &IndexSearcher<IRC, SIM>,
    field: &str,
    top_n: i32,
    origin: O,
  ) -> Result<TopFieldDocs>
  where
    SIM: Similarity,
    IRC: IndexReaderContext,
    IndexSearcher<IRC, SIM>: Sync,
  {
    if top_n < 1 {
      return Err(LuceneError::illegal_argument(format!(
        "topN must be at least 1; got {top_n}"
      )));
    }

    let mut readers = Vec::new();
    let mut doc_bases = Vec::new();
    let mut live_docs = Vec::new();
    let mut total_hits = 0;
    for leaf in searcher.get_leaf_contexts()? {
      let reader = leaf.reader();
      if let Some(points) = reader.get_point_values(field)? {
        total_hits += points.get_doc_count()?;
        readers.push(points);
        doc_bases.push(leaf.doc_base as i32);
        live_docs.push(reader.get_live_docs()?);
      }
    }

    let hits = Self::nearest_in_readers(
      &readers,
      &live_docs,
      &doc_bases,
      top_n as usize,
      origin.as_ref(),
    )?;

    // Convert to TopFieldDocs:
    let mut score_docs = Vec::with_capacity(hits.len());
    for hit in hits {
      let distance = hit.distance_squared.sqrt() as f32;
      score_docs.push(FieldDoc::with_fields(hit.doc_id, 0.0, [distance.into()]).into());
    }
    Ok(TopFieldDocs::new(
      TotalHits::new(total_hits as usize, EqualTo),
      score_docs,
      vec![],
    ))
  }
}

// Check that four bytes are available before decoding the FloatPoint dimension.
fn decode_dimension(value: &[u8], offset: usize) -> Result<f32> {
  if offset + BitUtil::FLOAT_BYTES > value.len() {
    let length = value.len() as isize - (BitUtil::FLOAT_BYTES - 1) as isize;
    return Err(LuceneError::array_index_out_of_bounds(format!(
      "Index {offset} out of bounds for length {length}"
    )));
  }
  Ok(FloatPoint::decode_dimension(value, offset))
}
