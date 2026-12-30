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
use crate::core::index::impact::Impact;
use crate::core::index::impacts::Impacts;
use crate::core::index::impacts_enum::ImpactsEnum;
use crate::core::index::impacts_source::ImpactsSource;
use crate::core::index::term::Term;
use crate::core::search::approximation_disi::{ApproximationBitSetAccess, ApproximationDISI};
use crate::core::search::conjunction_disi::{ConjunctionDISI, ConjunctionDISIEnum};
use crate::core::search::doc_id_set_iterator::NO_MORE_DOCS;
use crate::core::search::doc_id_set_iterator::{BitSetIteratorAccess, DocIdSetIterator};
use crate::core::search::impacts_disi::SeparateImpactsDISI;
use crate::core::search::max_score_cache::MaxScoreCache;
use crate::core::search::phrase_matcher::PhraseMatcher;
use crate::core::search::phrase_positions::PhrasePositions;
use crate::core::search::phrase_query::PostingsAndFreq;
use crate::core::search::phrase_queue::PhraseQueueCmp;
use crate::core::search::similarities_impl::similarities::SimScorer;
use crate::core::util::TryIntoInt;
use crate::core::util::bit_set::BitSet;
use crate::core::util::bits::Bits;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::fixed_bit_set::FixedBitSet;
use crate::core::util::priority_queue::PriorityQueue;
use linked_hash_map::LinkedHashMap;
use std::collections::HashMap;
use std::vec;

pub type SloopyImpactsDISI<IE, SS> =
  SeparateImpactsDISI<ConjunctionDISIEnum<IE>, ImpactsSourceImpl, SS>;
/// Finds position combinations within the slop while traversing the phrase positions.
///
/// The frequency contribution is highest at distance zero and decreases as the distance
/// increases. For query `"a b"~2`, the document `x a b a y` can match twice, once for `a b`
/// (distance 0) and once for `b a` (distance 2).
///
/// Advancing the least phrase position from the priority queue improves performance and can
/// skip some valid combinations. For example, `a b c b a` can score differently for the
/// equivalent queries `"a b c"~4` and `"c b a"~4`. For `a b c b a f g`, `"c b"~2` can
/// receive the same score as `"g f"~2` even though `"c b"~2` could match twice.
pub struct SloppyPhraseMatcher<IE, SS> {
  slop: usize,
  num_postings: usize,
  /// Indices of phrase positions, ordered by document position minus query
  /// offset so that the least adjusted position can be advanced first.
  pub(crate) pq: PriorityQueue<usize, PhraseQueueCmp>,
  capture_lead_match: bool,

  pub(crate) impacts_approximation: SloopyImpactsDISI<IE, SS>,
  /// Largest adjusted position reached in this document.
  end: i32,

  lead_position: i32,
  lead_offset: i32,
  lead_end_offset: i32,
  lead_ord: usize,
  /// Whether any query term occurs more than once, checked on the first candidate.
  has_rpts: bool,
  // Discover the repetition groups only on the first candidate document.
  checked_rpts: bool,
  has_multi_term_rpts: bool,
  /// Indices of phrase positions in each repetition group, sorted by query offset.
  /// Multi-term positions can link two positions with no term in common.
  rpt_groups: Vec<Vec<usize>>,
  /// Holds indices popped while restoring heap order after a collision.
  rpt_stack: smallvec::SmallVec<usize, 4>,
  rpt_bits: FixedBitSet,

  positioned: bool,
  match_length: i32,
  match_cost: f32,
}
impl<IE: ImpactsEnum, SS: SimScorer> ApproximationDISI for SloppyPhraseMatcher<IE, SS> {
  fn approx_doc_id(&self) -> i32 {
    DocIdSetIterator::doc_id(self.impacts_approximation.iterator())
  }
  fn approx_next_doc(&mut self) -> Result<i32> {
    DocIdSetIterator::next_doc(self.impacts_approximation.iterator_mut())
  }
  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::advance(self.impacts_approximation.iterator_mut(), target)
  }
  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::slow_advance(self.impacts_approximation.iterator_mut(), target)
  }
  fn approx_cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(self.impacts_approximation.iterator())
  }
}

impl<IE: ImpactsEnum, SS: SimScorer> ApproximationBitSetAccess for SloppyPhraseMatcher<IE, SS> {
  fn approx_is_bit_iter(&self) -> bool {
    BitSetIteratorAccess::is_bit_iter(self.impacts_approximation.iterator())
  }
  fn approx_get(&self, index: usize) -> Result<bool> {
    BitSetIteratorAccess::get(self.impacts_approximation.iterator(), index)
  }
  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    BitSetIteratorAccess::set_doc_id(self.impacts_approximation.iterator_mut(), doc)
  }
  fn approx_bit_set_length(&self) -> Result<usize> {
    BitSetIteratorAccess::bit_set_length(self.impacts_approximation.iterator())
  }
}

impl<IE, SS> SloppyPhraseMatcher<IE, SS>
where
  IE: ImpactsEnum,
  SS: SimScorer,
{
  pub(crate) fn new(
    postings: Vec<PostingsAndFreq<'_, IE>>,
    slop: usize,
    scorer: SS,
    match_cost: f32,
    capture_lead_match: bool,
  ) -> Result<Self> {
    let num_postings = postings.len();

    let mut phrase_positions = Vec::with_capacity(num_postings);
    let mut posting_vec = Vec::with_capacity(num_postings);
    for (i, mut p) in postings.into_iter().enumerate() {
      posting_vec.push(p.postings);
      let terms = p
        .terms
        .take()
        .ok_or_else(|| LuceneError::illegal_state("term is None"))?;
      phrase_positions.push(PhrasePositions::new(i, p.position, i, terms.into_owned())?);
    }
    let cmp = PhraseQueueCmp::new(phrase_positions);
    let pq = PriorityQueue::new(num_postings, cmp)?;

    let approximation = ConjunctionDISI::create_conjunction(posting_vec)?;

    // What would be a good upper bound of the sloppy frequency? A sum of the
    // sub frequencies would be correct, but it is usually so much higher than
    // the actual sloppy frequency that it doesn't help skip irrelevant
    // documents. As a consequence for now, sloppy phrase queries use dummy
    // impacts:
    let impacts_source = ImpactsSourceImpl;
    let max_score_cache = MaxScoreCache::new(impacts_source, scorer);

    let impacts_approximation = SeparateImpactsDISI::new(approximation, max_score_cache);

    Ok(Self {
      slop,
      num_postings,
      pq,
      capture_lead_match,
      impacts_approximation,
      end: 0,
      lead_position: 0,
      lead_offset: 0,
      lead_end_offset: 0,
      lead_ord: 0,
      has_rpts: false,
      checked_rpts: false,
      has_multi_term_rpts: false,
      rpt_groups: Vec::new(),
      rpt_stack: smallvec::SmallVec::new(),
      rpt_bits: FixedBitSet::new(0),
      positioned: false,
      match_length: 0,
      match_cost,
    })
  }
  fn capture_lead(&mut self, pp_idx: usize) -> Result<()> {
    if !self.capture_lead_match {
      return Ok(());
    }

    let pp = &self.pq.compare.phrase_positions[pp_idx];

    self.lead_ord = pp.ord;
    self.lead_position = pp.position + pp.offset;

    let postings_idx = pp.postings_idx;
    let postings = self.posting_mut(postings_idx);
    let start_offset = postings.start_offset()?;
    let end_offset = postings.end_offset()?;
    self.lead_offset = start_offset;
    self.lead_end_offset = end_offset;
    Ok(())
  }

  /// Advances one posting and updates the largest adjusted position. Returns
  /// `false` when that posting runs out of positions.
  fn advance_pp(&mut self, pp_idx: usize) -> Result<bool> {
    let pp = &mut self.pq.compare.phrase_positions[pp_idx];
    let postings = self
      .impacts_approximation
      .iterator_mut()
      .iterator_at_mut(pp.postings_idx);
    if !pp.next_position(postings)? {
      return Ok(false);
    }
    if pp.position > self.end {
      self.end = pp.position;
    }

    Ok(true)
  }

  /// Resolve a collision introduced by advancing one member of a repetition
  /// group. Advance the lesser of the pair, then check that member again since
  /// it may now collide with a different member. Before each advance the other
  /// members occupy distinct document positions.
  fn advance_rpts(&mut self, mut pp_idx: usize) -> Result<bool> {
    let Some(g) = self.pq.compare.phrase_positions[pp_idx].rpt_group else {
      return Ok(true); // not a repeater
    };
    // for re-queuing after collisions are resolved
    self.rpt_bits.clear()?;
    FixedBitSet::ensure_capacity(&mut self.rpt_bits, self.rpt_groups[g].len())?;

    let k0 = self.pq.compare.phrase_positions[pp_idx].rpt_ind;
    while let Some(k) = self.collide(pp_idx)? {
      pp_idx = self.lesser(pp_idx, self.rpt_groups[g][k]); // Advance the lesser of the two colliding positions.

      if !self.advance_pp(pp_idx)? {
        return Ok(false); // exhausted
      }
      // careful: mark only those currently in the queue
      if k != k0 {
        FixedBitSet::ensure_capacity(&mut self.rpt_bits, k)?;
        // Mark this group member for reinsertion into the heap.
        self.rpt_bits.set(k)?;
      }
    }

    // Pop entries until all marked indices have been seen. Save every popped
    // entry, including those that did not participate in a collision.
    let mut n: usize = 0;
    let num_bits = self.rpt_bits.length(); // Exclusive bound for testing a group index.

    // TODO: Track the number of marked positions as they change to avoid counting all set bits
    // here.
    let mut remaining = self.rpt_bits.cardinality();
    while remaining > 0 {
      let pp2_idx = self
        .pq
        .pop()?
        .ok_or_else(|| LuceneError::illegal_state("no phrase positions available"))?;
      self.rpt_stack[n] = pp2_idx;
      n += 1;

      if self.pq.compare.phrase_positions[pp2_idx]
        .rpt_group
        .is_some()
      {
        let ind = self.pq.compare.phrase_positions[pp2_idx].rpt_ind;
        // A displaced position may never have been marked for reinsertion.
        if (ind) < num_bits && self.rpt_bits.get(ind)? {
          self.rpt_bits.clear_with_index(ind)?;
          remaining -= 1;
        }
      }
    }

    // Reinsert in reverse order so the heap uses the new adjusted positions.
    for i in (0..n).rev() {
      self.pq.add(self.rpt_stack[i])?;
    }

    Ok(true)
  }

  /// Compare adjusted positions, breaking ties by query offset.
  fn lesser(&self, pp1_idx: usize, pp2_idx: usize) -> usize {
    let pp1 = &self.pq.compare.phrase_positions[pp1_idx];
    let pp2 = &self.pq.compare.phrase_positions[pp2_idx];

    if pp1.position < pp2.position || (pp1.position == pp2.position && pp1.offset < pp2.offset) {
      pp1_idx
    } else {
      pp2_idx
    }
  }

  /// Returns the index within the repetition group of another member at the
  /// same document position, or `None` when there is no collision.
  #[inline(always)]
  fn collide(&self, pp_idx: usize) -> Result<Option<usize>> {
    let tp_pos = self.tp_pos(pp_idx);
    let rpt_group = self.pq.compare.phrase_positions[pp_idx]
      .rpt_group
      .ok_or_else(|| LuceneError::illegal_state("phrase position has no repetition group"))?;
    let rg = &self.rpt_groups[rpt_group];

    for &pp2_idx in rg {
      if pp2_idx != pp_idx && self.tp_pos(pp2_idx) == tp_pos {
        return Ok(Some(self.pq.compare.phrase_positions[pp2_idx].rpt_ind));
      }
    }
    Ok(None)
  }
  /// Initialize PhrasePositions in place. A one time initialization for this scorer (on first doc
  /// matching all terms):
  ///
  /// - Check if there are repetitions
  /// - If there are, find groups of repetitions.
  ///
  /// Examples:
  ///
  /// 1. no repetitions: **"ho my"~2**
  /// 2. repetitions: **"ho my my"~2**
  /// 3. repetitions: **"my ho my"~2**
  ///
  /// Returns `false` if PPs are exhausted (and so current doc will not be a match).
  fn init_phrase_positions(&mut self) -> Result<bool> {
    self.end = i32::MIN;

    if !self.checked_rpts {
      return self.init_first_time();
    }

    if !self.has_rpts {
      self.init_simple()?;
      return Ok(true); // PPs available
    }

    self.init_complex()
  }

  /// Initializes a document with no repeated terms. Keep this common path simple.
  fn init_simple(&mut self) -> Result<()> {
    self.pq.clear();

    // position pps and build queue from list
    let impacts = self.impacts_approximation.iterator_mut();
    let len = self.pq.compare.phrase_positions.len();
    for pp_idx in 0..len {
      let pp = &mut self.pq.compare.phrase_positions[pp_idx];
      pp.first_position(impacts.iterator_at_mut(pp.postings_idx))?;

      let pos = pp.position;
      if pos > self.end {
        self.end = pos;
      }

      self.pq.add(pp_idx)?;
    }

    Ok(())
  }

  /// Reposition every stream and resolve repetitions before rebuilding the heap.
  fn init_complex(&mut self) -> Result<bool> {
    self.place_first_positions()?;
    if !self.advance_repeat_groups()? {
      return Ok(false); // PPs exhausted
    }
    self.fill_queue()?;
    Ok(true) // PPs available
  }

  /// Read the first occurrence of each posting in the current document.
  fn place_first_positions(&mut self) -> Result<()> {
    let impacts = self.impacts_approximation.iterator_mut();
    for pp in &mut self.pq.compare.phrase_positions {
      pp.first_position(impacts.iterator_at_mut(pp.postings_idx))?;
    }
    Ok(())
  }
  /// Build the heap after all posting iterators have been positioned.
  fn fill_queue(&mut self) -> Result<()> {
    self.pq.clear();
    let len = self.pq.compare.phrase_positions.len();
    // Enqueue each position once and track the greatest adjusted position.
    for idx in 0..len {
      let pos = self.pq.compare.phrase_positions[idx].position;
      if pos > self.end {
        self.end = pos;
      }
      self.pq.add(idx)?;
    }

    Ok(())
  }
  /// Initializes each repetition group in query-offset order to avoid
  /// position collisions. For single-term repeats, advance the first entry
  /// zero times, the second once, the third twice, and so on. Multi-term
  /// repeats require explicit collision checks. Returns `false` if a required
  /// position iterator is exhausted.
  fn advance_repeat_groups(&mut self) -> Result<bool> {
    for g in 0..self.rpt_groups.len() {
      if self.has_multi_term_rpts {
        // more involved, some may not collide
        let mut i = 0;
        while i < self.rpt_groups[g].len() {
          let mut incr: usize = 1;
          let pp_idx = self.rpt_groups[g][i];

          while let Some(k) = self.collide(pp_idx)? {
            let pp2_idx = self.lesser(pp_idx, self.rpt_groups[g][k]);

            // At a shared term position, the larger query offset gives the smaller
            // adjusted position, so advance that posting.
            if !self.advance_pp(pp2_idx)? {
              return Ok(false); // exhausted
            }

            if (self.pq.compare.phrase_positions[pp2_idx].rpt_ind) < i {
              // An earlier group member moved. Recheck this position before advancing i.
              incr = 0;
              break;
            }
          }

          i += incr;
        }
      } else {
        // simpler, we know exactly how much to advance
        let rg = &self.rpt_groups[g];
        let impacts = self.impacts_approximation.iterator_mut();
        for (j, &pp_idx) in rg.iter().enumerate().skip(1) {
          let pp = &mut self.pq.compare.phrase_positions[pp_idx];
          let postings = impacts.iterator_at_mut(pp.postings_idx);
          for _ in 0..j {
            if !pp.next_position(postings)? {
              return Ok(false); // PPs exhausted
            }
          }
        }
      }
    }
    Ok(true) // PPs available
  }
  /// initialize with checking for repeats. Heavy work, but done only for the first candidate doc.
  ///
  /// If there are repetitions, check if multi-term postings (MTP) are involved.
  ///
  /// Without MTP, once PPs are placed in the first candidate doc, repeats (and groups) are visible.
  /// With MTP, a more complex check is needed, up-front, as there may be "hidden collisions".
  ///
  /// The more complex initialization has two parts:
  /// (1) identification of repetition groups.
  /// (2) advancing repeat groups at the start of the doc.
  ///
  /// For (1), a possible solution is to just create a single repetition group, made of all repeating
  /// pps. But this would slow down the check for collisions, as all pps would need to be checked.
  /// Instead, we compute "connected regions" on the bipartite graph of postings and terms.
  fn init_first_time(&mut self) -> Result<bool> {
    self.checked_rpts = true;
    self.place_first_positions()?;

    let rpt_terms = self.repeating_terms();
    self.has_rpts = !rpt_terms.is_empty();

    if self.has_rpts {
      // needed with repetitions
      self.rpt_stack.resize(self.num_postings, 0);

      let rgs = self.gather_rpt_groups(&rpt_terms)?;
      self.sort_rpt_groups(rgs);

      if !self.advance_repeat_groups()? {
        return Ok(false); // PPs exhausted
      }
    }

    self.fill_queue()?;
    Ok(true) // PPs available
  }

  /// Sort each group once by query offset and record each member’s index for
  /// collision handling on subsequent documents.
  fn sort_rpt_groups(&mut self, mut rgs: Vec<Vec<usize>>) {
    for rg in &mut rgs {
      // sort by offset
      rg.sort_by_key(|&pp_idx| self.pq.compare.phrase_positions[pp_idx].offset);
      for (j, &pp_idx) in rg.iter().enumerate() {
        // we use this index for efficient re-queuing
        self.pq.compare.phrase_positions[pp_idx].rpt_ind = j;
      }
    }
    self.rpt_groups = rgs;
  }

  /// Detect repetition groups. Done once - for first doc
  fn gather_rpt_groups(
    &mut self,
    rpt_terms: &LinkedHashMap<Term, usize>,
  ) -> Result<Vec<Vec<usize>>> {
    let rpp = self.repeating_pps(rpt_terms);
    let mut res: Vec<Vec<usize>> = Vec::new();

    if !self.has_multi_term_rpts {
      // simpler - no multi-terms - can base on positions in first doc
      #[allow(clippy::needless_range_loop)]
      for i in 0..rpp.len() {
        let pp_idx = rpp[i];
        if self.pq.compare.phrase_positions[pp_idx].rpt_group.is_some() {
          continue; // already marked as a repetition
        }

        let tp_pos = self.tp_pos(pp_idx);

        for j in (i + 1)..rpp.len() {
          let pp2_idx = rpp[j];

          // Terms originally at the same phrase offset are alternatives. Only distinct offsets
          // can form a repetition.
          if self.pq.compare.phrase_positions[pp2_idx]
            .rpt_group
            .is_some()
            || self.pq.compare.phrase_positions[pp2_idx].offset
              == self.pq.compare.phrase_positions[pp_idx].offset
            || self.tp_pos(pp2_idx) != tp_pos
          {
            // Skip assigned positions and pairs that cannot repeat at distinct query offsets.
            continue;
          }

          // a repetition
          let g = match self.pq.compare.phrase_positions[pp_idx].rpt_group {
            Some(g) => g,
            None => {
              let g = res.len();
              self.pq.compare.phrase_positions[pp_idx].rpt_group = Some(g);
              let mut rl = Vec::with_capacity(2);
              rl.push(pp_idx);
              res.push(rl);
              g
            },
          };

          self.pq.compare.phrase_positions[pp2_idx].rpt_group = Some(g);
          res[g].push(pp2_idx);
        }
      }
    } else {
      // Group multi-term positions by their overlapping sets of repeated terms.
      let mut bb = self.pp_terms_bit_sets(&rpp, rpt_terms)?;
      self.union_term_groups(&mut bb);

      let tg = self.term_groups(rpt_terms, bb)?;

      use std::collections::HashSet;

      let mut ids: HashSet<usize> = HashSet::new();
      for &v in tg.values() {
        ids.insert(v);
      }
      let num_distinct_group_ids = ids.len();

      let mut tmp: Vec<HashSet<usize>> = Vec::with_capacity(num_distinct_group_ids);
      for _ in 0..num_distinct_group_ids {
        tmp.push(HashSet::new());
      }

      for &pp_idx in &rpp {
        let mut gset = self.pq.compare.phrase_positions[pp_idx].rpt_group;
        {
          let pp = &self.pq.compare.phrase_positions[pp_idx];
          for t in &pp.terms {
            if rpt_terms.contains_key(t) {
              let g = *tg
                .get(t)
                .ok_or_else(|| LuceneError::illegal_state("missing term group id"))?;
              tmp[g].insert(pp_idx);
              debug_assert!(gset.is_none() || gset == Some(g));
              gset = Some(g);
            }
          }
        }

        self.pq.compare.phrase_positions[pp_idx].rpt_group = gset;
      }

      for hs in tmp {
        res.push(hs.into_iter().collect());
      }
    }

    Ok(res)
  }

  /// Returns the actual document position by adding the query offset back
  /// to the adjusted phrase position.
  fn tp_pos(&self, pp_idx: usize) -> i32 {
    let pp = &self.pq.compare.phrase_positions[pp_idx];
    pp.position + pp.offset
  }

  /// Assign a term its ordinal when it is seen for the second time.
  fn repeating_terms(&self) -> LinkedHashMap<Term, usize> {
    let mut tord = LinkedHashMap::new();
    let mut tcnt = HashMap::new();

    for pp in &self.pq.compare.phrase_positions {
      for t in &pp.terms {
        let cnt = tcnt.entry(t).and_modify(|c| *c += 1).or_insert(1);

        if *cnt == 2 {
          let ord = tord.len();
          tord.insert(t.clone(), ord);
        }
      }
    }

    tord
  }

  /// Finds repeated phrase positions and sets `has_multi_term_rpts` for multi-term repetitions.
  fn repeating_pps(&mut self, rpt_terms: &LinkedHashMap<Term, usize>) -> Vec<usize> {
    let mut rp = Vec::with_capacity(self.pq.compare.phrase_positions.len());
    for (pp_idx, pp) in self.pq.compare.phrase_positions.iter().enumerate() {
      for t in &pp.terms {
        if rpt_terms.contains_key(t) {
          rp.push(pp_idx);
          if pp.terms.len() > 1 {
            self.has_multi_term_rpts = true;
          }
          break;
        }
      }
    }
    rp
  }
  /// Build one bit set per repeating position. Each set bit identifies a repeated
  /// term that can occur at that position.
  fn pp_terms_bit_sets(
    &self,
    rpp: &[usize],
    tord: &LinkedHashMap<Term, usize>,
  ) -> Result<Vec<FixedBitSet>> {
    let mut bb = Vec::with_capacity(rpp.len());

    for &pp_idx in rpp {
      let mut b = FixedBitSet::new(tord.len());

      let pp = &self.pq.compare.phrase_positions[pp_idx];
      for t in &pp.terms {
        if let Some(&ord) = tord.get(t) {
          b.set(ord)?;
        }
      }

      bb.push(b);
    }

    Ok(bb)
  }
  /// Merge intersecting sets until disjoint. Recheck each enlarged set because
  /// it can now intersect a set skipped on the previous pass. This takes at most
  /// quadratically many pairwise intersection checks.
  fn union_term_groups(&self, bb: &mut Vec<FixedBitSet>) {
    let mut i = 0;
    while i + 1 < bb.len() {
      let mut incr = 1;
      let mut j = i + 1;

      while j < bb.len() {
        if bb[i].intersects(&bb[j]) {
          let rhs = bb.remove(j);
          bb[i].or(&rhs);
          incr = 0;
        } else {
          j += 1;
        }
      }

      i += incr;
    }
  }

  /// Map each repeated term to the unique merged group containing its ordinal.
  fn term_groups<'a>(
    &self,
    tord: &'a LinkedHashMap<Term, usize>,
    bb: Vec<FixedBitSet>,
  ) -> Result<HashMap<&'a Term, usize>> {
    let mut tg: HashMap<&Term, usize> = HashMap::new();
    let mut terms = smallvec::SmallVec::<&Term, 4>::with_capacity(tord.len());
    terms.extend(tord.keys());

    // Each bit set describes one repetition group, identified by its index.
    for (i, bits) in bb.iter().enumerate() {
      let mut ord = bits.next_set_bit(0);

      while ord != NO_MORE_DOCS as usize {
        tg.insert(terms[ord], i);

        let next = ord + 1;
        if next >= bits.length() {
          ord = NO_MORE_DOCS as usize;
        } else {
          ord = bits.next_set_bit(next);
        }
      }
    }

    Ok(tg)
  }

  #[inline]
  pub(crate) fn posting_mut(&mut self, posting_idx: usize) -> &mut IE {
    let impacts = self.impacts_approximation.iterator_mut();
    impacts.iterator_at_mut(posting_idx)
  }
  #[inline]
  pub(crate) fn posting(&self, posting_idx: usize) -> &IE {
    let impacts = self.impacts_approximation.iterator();
    impacts.iterator_at(posting_idx)
  }

  pub(crate) fn approximation_mut(&mut self) -> &mut ConjunctionDISIEnum<IE> {
    self.impacts_approximation.iterator_mut()
  }
}

impl<IE, SS> PhraseMatcher for SloppyPhraseMatcher<IE, SS>
where
  IE: ImpactsEnum,
  SS: SimScorer,
{
  fn max_freq(&mut self) -> Result<f32> {
    // Each occurrence can lead at most one match in this traversal. Summing the
    // posting frequencies therefore bounds the phrase frequency.
    let impacts = self.impacts_approximation.iterator_mut();
    let mut max_freq = 0f32;
    for phrase_position in &self.pq.compare.phrase_positions {
      let idx = phrase_position.postings_idx;
      let freq = impacts.iterator_at_mut(idx).freq()?;
      max_freq += freq as f32;
    }
    Ok(max_freq)
  }

  fn reset(&mut self) -> Result<()> {
    self.positioned = self.init_phrase_positions()?;
    self.match_length = i32::MAX;
    self.lead_position = i32::MAX;
    Ok(())
  }

  fn next_match(&mut self) -> Result<bool> {
    // An incomplete position queue cannot produce another phrase match.
    if !self.positioned {
      return Ok(false);
    }

    let mut pp_idx = match self.pq.pop()? {
      Some(v) => v,
      None => return Err(LuceneError::illegal_state("no phrase positions available")),
    };

    self.capture_lead(pp_idx)?;

    let pp_pos = self.pq.compare.phrase_positions[pp_idx].position;
    self.match_length = self.end - pp_pos;

    let mut next_idx = *self
      .pq
      .top()
      .ok_or_else(|| LuceneError::illegal_state("no phrase positions available"))?;
    let mut next = self.pq.compare.phrase_positions[next_idx].position;

    while self.advance_pp(pp_idx)? {
      if self.has_rpts && !self.advance_rpts(pp_idx)? {
        break; // pps exhausted
      }

      let pp_pos = self.pq.compare.phrase_positions[pp_idx].position;

      // done minimizing current match-length
      if pp_pos > next {
        self.pq.add(pp_idx)?;

        if self.match_length <= self.slop.try_convert()? {
          return Ok(true);
        }

        pp_idx = self
          .pq
          .pop()?
          .ok_or_else(|| LuceneError::illegal_state("no phrase positions available"))?;

        next_idx = *self
          .pq
          .top()
          .ok_or_else(|| LuceneError::illegal_state("no phrase positions available"))?;
        next = self.pq.compare.phrase_positions[next_idx].position;

        let pp_pos = self.pq.compare.phrase_positions[pp_idx].position;
        self.match_length = self.end - pp_pos;
      } else {
        let match_length2 = self.end - pp_pos;
        if match_length2 < self.match_length {
          self.match_length = match_length2;
        }
      }

      self.capture_lead(pp_idx)?;
    }

    // One position stream ran out. The best window already seen can still match.
    self.positioned = false;
    Ok(self.match_length <= self.slop.try_convert()?)
  }

  fn sloppy_weight(&self) -> f32 {
    1.0f32 / (1.0f32 + self.match_length as f32)
  }

  fn start_position(&self) -> i32 {
    // To minimize the window we can advance the lead beyond the match.
    // Include its saved position and scan all postings. The heap compares
    // adjusted positions, so its minimum need not occur first in the document.
    let mut lead_position = self.lead_position;

    for pp in &self.pq.compare.phrase_positions {
      lead_position = lead_position.min(pp.position + pp.offset);
    }

    lead_position
  }

  fn end_position(&self) -> i32 {
    let mut end_position = self.lead_position;

    for pp in &self.pq.compare.phrase_positions {
      if pp.ord != self.lead_ord {
        end_position = end_position.max(pp.position + pp.offset);
      }
    }

    end_position
  }

  fn start_offset(&self) -> Result<i32> {
    // Include the start offset captured before advancing the lead. Finding
    // the earliest offset takes a scan because heap order uses adjusted
    // positions and says nothing about character offsets.
    let mut lead_offset = self.lead_offset;

    let len = self.pq.compare.phrase_positions.len();
    for idx in 0..len {
      let postings_idx = self.pq.compare.phrase_positions[idx].postings_idx;
      let offset = self.posting(postings_idx).start_offset()?;
      lead_offset = lead_offset.min(offset);
    }

    Ok(lead_offset)
  }

  fn end_offset(&self) -> Result<i32> {
    let mut end_offset = self.lead_end_offset;

    let len = self.pq.compare.phrase_positions.len();
    for idx in 0..len {
      let pp = &self.pq.compare.phrase_positions[idx];
      if pp.ord != self.lead_ord {
        let postings_idx = pp.postings_idx;
        let offset = self.posting(postings_idx).end_offset()?;
        end_offset = end_offset.max(offset);
      }
    }

    Ok(end_offset)
  }

  fn get_match_cost(&self) -> f32 {
    self.match_cost
  }
}
#[derive(Default)]
pub struct ImpactsSourceImpl;
impl ImpactsSource for ImpactsSourceImpl {
  fn advance_shallow(&mut self, _target: i32) -> Result<()> {
    Ok(())
  }

  type Impacts<'a>
    = ImpactsImpl
  where
    Self: 'a;

  fn get_impacts(&self) -> Result<Self::Impacts<'_>> {
    Ok(ImpactsImpl)
  }
}

#[derive(Default)]
pub struct ImpactsImpl;
impl Impacts for ImpactsImpl {
  fn num_levels(&self) -> usize {
    1
  }

  fn get_doc_id_upto(&self, _level: usize) -> i32 {
    NO_MORE_DOCS
  }

  fn get_impacts(&self, _level: usize) -> Result<Vec<Impact>> {
    Ok(vec![Impact::new(i32::MAX, 1)])
  }
}
