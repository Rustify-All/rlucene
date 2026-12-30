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
#[cfg(test)]
use crate::core::codecs::hnsw::hnsw_graph_provider::HnswGraphProvider;
#[cfg(test)]
use crate::core::index::codec_reader::CodecReader;
#[cfg(test)]
use crate::core::index::index_reader::{
  IndexReader, IndexReaderContextKind, IndexReaderContextType,
};
#[cfg(test)]
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::search::doc_id_set_iterator::NO_MORE_DOCS;
use crate::core::util::bit_set::BitSet;
use crate::core::util::bits::Bits;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::fixed_bit_set::FixedBitSet;
use crate::core::util::hnsw::hnsw_graph::{HnswGraph, NodesIterator};
use smallvec::SmallVec;

/// Reachability checks for HNSW graph construction and tests.
pub struct HnswUtil;
impl HnswUtil {
  // Pruning can leave directed links. Check reachability along outgoing
  // edges from the entry points on each level. Mutual reachability
  // between every pair of nodes is not required.
  /// Returns `true` if each level is reachable from its entry points.
  /// The highest level starts at the graph's entry node. Each lower level
  /// starts from all nodes on the level immediately above it. A graph
  /// with no levels passes without a traversal.
  #[cfg(test)]
  pub(crate) fn is_rooted<G>(hnsw: &mut G) -> Result<bool>
  where
    G: HnswGraph,
  {
    for level in 0..hnsw.num_levels()? {
      let comps = Self::components(hnsw, level, None, 0)?;
      if comps.len() > 1 {
        return Ok(false);
      }
    }
    Ok(true)
  }
  /// Returns the sizes of the groups found by traversing level zero.
  /// See [`Self::component_sizes_on_level`] for how entry points are grouped.
  #[cfg(test)]
  pub(crate) fn component_sizes<G>(hnsw: &mut G) -> Result<Vec<usize>>
  where
    G: HnswGraph,
  {
    Self::component_sizes_on_level(hnsw, 0)
  }
  /// Returns the number of nodes reached from the entry points as one
  /// group. Each subsequent size counts newly reached nodes starting from
  /// a still-unvisited node on this level. A fully reachable level produces
  /// one size. The requested level must exist.
  #[cfg(test)]
  pub(crate) fn component_sizes_on_level<G>(hnsw: &mut G, level: usize) -> Result<Vec<usize>>
  where
    G: HnswGraph,
  {
    let comps = Self::components(hnsw, level, None, 0)?;
    Ok(comps.into_iter().map(|c| c.size).collect())
  }

  fn get_total<N, G>(
    nodes_iter: N,
    hnsw: &mut G,
    level: usize,
    mut not_fully_connected: Option<&mut FixedBitSet>,
    connected_nodes: &mut FixedBitSet,
    max_conn: usize,
    stack: &mut SmallVec<usize, 4>,
  ) -> Result<usize>
  where
    N: Iterator<Item = usize>,
    G: HnswGraph,
  {
    let mut total = 0;
    for entry_point in nodes_iter {
      let component = Self::mark_rooted(
        hnsw,
        level,
        connected_nodes,
        not_fully_connected.as_deref_mut(),
        max_conn,
        entry_point,
        stack,
      )?;
      total += component.size;
    }
    Ok(total)
  }

  /// Treat the union of the entry points' traversals as one component.
  /// A shared visited set prevents double counting where paths meet.
  /// Then traverse from each remaining unvisited node on the level.
  ///
  /// When supplied, `not_fully_connected` records visited nodes with fewer
  /// than `max_conn` outgoing links. The builder uses it to restrict its
  /// search for new connections to nodes with capacity left.
  pub(crate) fn components<G>(
    hnsw: &mut G,
    level: usize,
    mut not_fully_connected: Option<&mut FixedBitSet>,
    max_conn: usize,
  ) -> Result<Vec<Component>>
  where
    G: HnswGraph,
  {
    let mut components = Vec::new();
    debug_assert!(hnsw.size() <= i32::MAX as usize);
    let mut connected_nodes = FixedBitSet::new(hnsw.size());
    let mut stack = SmallVec::<usize, 4>::new();

    debug_assert_eq!(hnsw.size(), hnsw.get_nodes_on_level(0)?.size());

    if level >= hnsw.num_levels()? {
      return Err(LuceneError::illegal_argument(format!(
        "Level {} too large for graph with {} levels",
        level,
        hnsw.num_levels()?
      )));
    }

    let mut total = if level == hnsw.num_levels()? - 1 {
      let entry_point = hnsw.entry_node()?;
      debug_assert!(entry_point.is_some());
      let iter = std::iter::once(entry_point.unwrap_or(0));
      Self::get_total(
        iter,
        hnsw,
        level,
        not_fully_connected.as_deref_mut(),
        &mut connected_nodes,
        max_conn,
        &mut stack,
      )?
    } else {
      let iter = hnsw.get_nodes_on_level(level + 1)?;
      Self::get_total(
        iter,
        hnsw,
        level,
        not_fully_connected.as_deref_mut(),
        &mut connected_nodes,
        max_conn,
        &mut stack,
      )?
    };

    // For the first component, prefer the first node with room for a
    // new link when tracking capacity. An empty selection yields the
    // `NO_MORE_DOCS` sentinel. Later components keep their traversal roots.
    let entry_point = if let Some(nfc) = not_fully_connected.as_ref() {
      nfc.next_set_bit(0)
    } else {
      connected_nodes.next_set_bit(0)
    };

    components.push(Component {
      start: entry_point,
      size: total,
    });

    // Any unmarked node belongs to a component unreachable from the entry points. Level
    // zero is dense, while higher levels must be enumerated.
    if level == 0 {
      let mut next_clear = Self::next_clear_bit(&connected_nodes, 0);
      while next_clear != NO_MORE_DOCS as usize {
        let component = Self::mark_rooted(
          hnsw,
          level,
          &mut connected_nodes,
          not_fully_connected.as_deref_mut(),
          max_conn,
          next_clear,
          &mut stack,
        )?;
        debug_assert!(component.size > 0);
        components.push(component);
        total += component.size;
        next_clear = Self::next_clear_bit(&connected_nodes, component.start);
      }
    } else {
      let mut nodes = hnsw.get_nodes_on_level(level)?;
      for node in &mut nodes {
        if connected_nodes.get(node)? {
          continue;
        }
        let component = Self::mark_rooted(
          hnsw,
          level,
          &mut connected_nodes,
          not_fully_connected.as_deref_mut(),
          max_conn,
          node,
          &mut stack,
        )?;
        debug_assert!(component.size > 0);
        components.push(component);
        total += component.size;
      }
    }

    debug_assert_eq!(
      total,
      hnsw.get_nodes_on_level(level)?.size(),
      "Mismatch total={total} vs node size on level {level}"
    );

    Ok(components)
  }
  /// Traverses outgoing edges from `entry_point` using a reusable stack.
  /// Count and mark only nodes not already in `connected_nodes`. If the
  /// optional capacity mask is present, mark each newly visited node
  /// whose neighbor count falls below the limit for this level.
  fn mark_rooted<G>(
    hnsw_graph: &mut G,
    level: usize,
    connected_nodes: &mut FixedBitSet,
    mut not_fully_connected: Option<&mut FixedBitSet>,
    max_conn: usize,
    entry_point: usize,
    stack: &mut SmallVec<usize, 4>,
  ) -> Result<Component>
  where
    G: HnswGraph,
  {
    // Start at entry point and search all nodes on this level
    stack.clear();
    stack.push(entry_point);
    let mut count = 0;

    while let Some(node) = stack.pop() {
      if connected_nodes.get(node)? {
        continue;
      }
      count += 1;
      connected_nodes.set(node)?;
      hnsw_graph.seek(level, node)?;

      let mut friend_count = 0;
      let mut friend_ord;
      while {
        friend_ord = hnsw_graph.next_neighbor()?;
        friend_ord != NO_MORE_DOCS as usize
      } {
        friend_count += 1;
        stack.push(friend_ord);
      }

      if friend_count < max_conn
        && let Some(nfc) = not_fully_connected.as_deref_mut()
      {
        nfc.set(node)?;
      }
    }

    // Bound retained traversal storage while later components accumulate.
    if stack.capacity() > (64 * 1024) / size_of::<usize>() {
      *stack = SmallVec::new();
    }

    Ok(Component {
      start: entry_point,
      size: count,
    })
  }
  fn next_clear_bit(bits: &FixedBitSet, index: usize) -> usize {
    let barray = bits.get_bits();
    debug_assert!(
      index < bits.length(),
      "index={}, num_bits={}",
      index,
      bits.length()
    );

    let mut i = index >> 6;
    // Invert the word and skip positions below the requested index so trailing zeros count
    // consecutive occupied positions.
    let mut word = !barray[i].wrapping_shr(index as u32);
    let mut next: usize = NO_MORE_DOCS as usize;
    if word != 0 {
      next = index + word.trailing_zeros() as usize;
    } else {
      i += 1;
      while i < barray.len() {
        word = !barray[i];
        if word != 0 {
          next = (i << 6) + word.trailing_zeros() as usize;
          break;
        }
        i += 1;
      }
    }

    // Clamping to the logical length makes the result independent of unused bits in the
    // final word.
    if next >= bits.length() {
      NO_MORE_DOCS as usize
    } else {
      next
    }
  }
  /// Checks every leaf's graph for `vector_field` using [`Self::is_rooted`].
  /// Returns `false` on the first unreachable group. A missing vector reader
  /// or one that cannot supply an HNSW graph for this field is an error.
  #[cfg(test)]
  pub fn graph_is_rooted<IR>(reader: IR, vector_field: &str) -> Result<bool>
  where
    IR: IndexReader,
    IR::ContextKind: IndexReaderContextKind<IR>,
    IRCLeafReader<IndexReaderContextType<IR>>: CodecReader,
    <IRCLeafReader<IndexReaderContextType<IR>> as CodecReader>::KnnVectorsReader: HnswGraphProvider,
  {
    let context = reader.get_context()?;
    for leaf in context.leaves()? {
      let vector_reader = leaf
        .reader()
        .get_vector_reader()?
        .ok_or_else(|| LuceneError::illegal_state("vector reader is missing"))?;
      if !vector_reader.is_hnsw_graph_provider(vector_field) {
        return Err(LuceneError::illegal_state(format!(
          "vector reader for field {vector_field} does not provide an HNSW graph"
        )));
      }
      let mut graph = vector_reader.get_graph(vector_field)?;
      if !Self::is_rooted(&mut graph)? {
        return Ok(false);
      }
    }
    Ok(true)
  }
}
/// A group found by traversing outgoing links on one level. Pruning may
/// make a link one-way, so these groups describe reachability from
/// chosen roots. See [connected components](https://en.wikipedia.org/wiki/Component_(graph_theory))
/// for the undirected case.
///
/// `size` counts newly visited nodes. For the combined entry-point group,
/// `start` is the first set bit in the capacity mask when provided, or
/// in the visited mask otherwise. It can be `NO_MORE_DOCS` if no node
/// qualifies. Other groups record their traversal root.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Component {
  pub start: usize,
  pub size: usize,
}
