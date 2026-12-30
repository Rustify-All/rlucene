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
use crate::core::codecs::block_term_state::TermStateEnum;
use crate::core::index::filtered_terms_enum::FilteredTermsEnum;
use crate::core::index::impacts_enum::ImpactsEnumEnum2;
use crate::core::index::single_terms_enum::SingleTermsEnum;
use crate::core::index::term::Term;
use crate::core::index::terms::{Terms, TermsIntersect, TermsPosting, TermsTE};
use crate::core::index::terms_enum::{EmptyTermsEnumTermsWrapper, SeekStatus, TermsEnum};
use crate::core::index::{BytesRef, BytesRefBuilder, BytesRefValue, BytesRefValueEnum};
use crate::core::search::query::QueryRef;
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::util::StringHelper;
use crate::core::util::access::ByteSource;
use crate::core::util::accountable::Accountable;
use crate::core::util::attribute_source::AttributeSourceEnum2;
use crate::core::util::automation::automata::Automata;
use crate::core::util::automation::automaton::Automaton;
use crate::core::util::automation::byte_run_automaton::ByteRunAutomaton;
use crate::core::util::automation::byte_runnable::ByteRunnable;
use crate::core::util::automation::nfa_run_automaton::NFARunAutomaton;
use crate::core::util::automation::operations::Operations;
use crate::core::util::automation::transition::Transition;
use crate::core::util::automation::transition_accessor::TransitionAccessor;
use crate::core::util::automation::utf32_to_utf8::UTF32ToUTF8;
use crate::core::util::bytes_ref_iterator::BytesRefIterator;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::ram_usage_estimator::size_of_vec;
use crate::core::util::unicode_util::UnicodeUtil;
use smallvec::SmallVec;
use std::borrow::Cow;
use std::hash::{Hash, Hasher};
use std::mem;
use std::sync::Arc;

/// Automata are compiled into different internal forms for the most efficient
/// execution depending upon the language they accept.
#[derive(Clone)]
pub struct CompiledAutomaton {
  /// Simplification can recognize a deterministic input as empty, universal or
  /// single-term. All other inputs use [`AutomatonType::Normal`].
  pub type_: AutomatonType,

  /// For [`AutomatonType::Single`] this is the singleton term.
  pub term: Option<BytesRef<Vec<u8>>>,

  /// Byte runner for a [`Normal`](AutomatonType::Normal) automaton compiled
  /// into a DFA. The lazy NFA path leaves this field empty.
  pub run_automaton: Option<ByteRunAutomaton>,

  /// Lazy runner for a nondeterministic input that remains nondeterministic
  /// in byte form. It computes and caches DFA states as needed. At most one
  /// of this field and [`Self::run_automaton`] is populated.
  pub(crate) nfa_run_automaton: Option<Box<NFARunAutomaton>>,

  /// Nonempty byte suffix shared by all accepted terms, when computed.
  /// Only [`AutomatonType::Normal`] attempts this optimization. It is skipped
  /// for known finite languages and when the byte automaton has more than
  /// 1,000 states and transitions combined.
  pub common_suffix_ref: Option<Arc<BytesRef<Vec<u8>>>>,

  /// For [`AutomatonType::Normal`], this is the caller’s finiteness hint.
  /// A false value also covers unknown finiteness.
  pub finite: bool,

  /// One accepting DFA state with a self-loop for every byte, or `-1` if
  /// none was identified.
  pub sink_state: i32,

  transition: Transition,
}
impl CompiledAutomaton {
  /// Creates a [`CompiledAutomaton`] with `finite = false` and `simplify =
  /// true`.
  pub fn from_automaton(automaton: Automaton) -> Result<Self> {
    Self::with_binary(automaton, false, true, false)
  }

  /// Reports matches in `field` if the visitor accepts it. For a normal
  /// automaton the visitor can request a clone of the byte DFA runner.
  /// That request returns `None` on the lazy NFA path.
  pub fn visit<QV>(&self, visitor: &mut QV, parent: QueryRef<'_>, field: &str) -> Result<()>
  where
    QV: QueryVisitor,
  {
    if visitor.accept_field(field) {
      match self.type_ {
        AutomatonType::Normal => {
          visitor.consume_terms_matching(parent, field, || Ok(self.run_automaton.clone()))?;
        },
        AutomatonType::None => {},
        AutomatonType::All => {
          visitor.consume_terms_matching(parent, field, || {
            Ok(Some(ByteRunAutomaton::new(Automata::make_any_string()?)?))
          })?;
        },
        AutomatonType::Single => {
          visitor.consume_terms(
            parent,
            &[Term::new(
              field,
              self
                .term
                .clone()
                .ok_or_else(|| LuceneError::illegal_state("missing singleton term"))?,
            )],
          )?;
        },
      }
    }
    Ok(())
  }
  /// Compiles a Unicode code point automaton. Set `finite` for a known finite
  /// language and leave it false for infinite or unknown languages. Enabling
  /// `simplify` allows potentially expensive checks on deterministic input
  /// for the special cases in [`AutomatonType`].
  pub fn new(automaton: Automaton, finite: bool, simplify: bool) -> Result<Self> {
    Self::with_binary(automaton, finite, simplify, false)
  }
  /// Compiles byte labels when `is_binary` is true and Unicode code points
  /// otherwise. Set `finite` for a known finite language. Infinite and unknown
  /// languages both use false. With `simplify` enabled, deterministic inputs
  /// are checked for special cases before a runner is built. These checks
  /// can be expensive for large automata.
  pub fn with_binary(
    mut automaton: Automaton,
    finite: bool,
    simplify: bool,
    is_binary: bool,
  ) -> Result<Self> {
    if automaton.get_num_states() == 0 {
      automaton = Automaton::new();
      automaton.create_state()?;
    }
    // simplify requires a DFA
    if simplify && automaton.is_deterministic() {
      // Test whether the automaton is a "simple" form and
      // if so, don't create a run automaton. Note that on a
      // large automaton these tests could be costly:
      if Operations::is_empty(&automaton)? {
        // An empty language cannot match a term, even the empty one.
        return Ok(Self {
          type_: AutomatonType::None,
          term: None,
          run_automaton: None,

          nfa_run_automaton: None,
          common_suffix_ref: None,
          finite: true,
          sink_state: -1,
          transition: Transition::default(),
        });
      }
      // This test may miss a universal language expressed by a nonminimal DFA.
      let is_total = if is_binary {
        Operations::is_total_with_range(&automaton, 0, 0xff)?
      } else {
        Operations::is_total(&automaton)?
      };

      if is_total {
        // matches all possible strings
        return Ok(Self {
          type_: AutomatonType::All,
          term: None,
          run_automaton: None,

          nfa_run_automaton: None,
          common_suffix_ref: None,
          finite: false,
          sink_state: -1,
          transition: Transition::default(),
        });
      }

      // A singleton language can be matched by seeking directly to one term.
      if let Some(singleton) = Operations::get_singleton(&automaton)? {
        let term = if is_binary {
          Some(StringHelper::ints_ref_to_bytes_ref(&singleton)?)
        } else {
          Some(BytesRef::from_bytes(
            UnicodeUtil::new_string(
              singleton.ints.as_slice(),
              singleton.offset,
              singleton.length,
            )?
            .into_bytes(),
          ))
        };

        return Ok(Self {
          type_: AutomatonType::Single,
          term,
          run_automaton: None,

          nfa_run_automaton: None,
          common_suffix_ref: None,
          finite: true,
          sink_state: -1,
          transition: Transition::default(),
        });
      }
    }

    let automaton_type = AutomatonType::Normal;
    let term = None;

    let automaton_is_deterministic = automaton.is_deterministic();
    let binary = if is_binary {
      // A binary prefix query can supply arbitrary term bytes, including
      // sequences that are invalid UTF-8.
      automaton
    } else {
      // Expand Unicode code point ranges into UTF-8 bytes for the term dictionary.
      match UTF32ToUTF8::new().convert(&automaton)? {
        Cow::Borrowed(_) => automaton,
        Cow::Owned(o) => o,
      }
    };
    // A common suffix speeds up leading wildcard queries. Skip this work for finite automata and
    // those with more than 1,000 states and transitions combined.
    let common_suffix_ref =
      if finite || binary.get_num_states() + binary.get_num_transitions() > 1000 {
        None
      } else {
        let suffix = Operations::get_common_suffix_bytes_ref(&binary)?;
        if suffix.length == 0 {
          None
        } else {
          Some(Arc::new(suffix))
        }
      };

    if !automaton_is_deterministic && !binary.is_deterministic() {
      Ok(Self {
        type_: automaton_type,
        term,
        run_automaton: None,

        nfa_run_automaton: Some(Box::new(NFARunAutomaton::with_alphabet_size(binary, 0xff)?)),
        common_suffix_ref,
        finite,
        sink_state: -1,
        transition: Transition::default(),
      })
    } else {
      // Either the byte automaton is already deterministic or the input was a
      // DFA before UTF-8 expansion. Restoring determinism in the latter case
      // should avoid the exponential cost of general subset construction.
      let dfa = match Operations::determinize(&binary, i32::MAX as usize)? {
        Cow::Borrowed(_) => binary,
        Cow::Owned(o) => o,
      };
      let run_automaton = ByteRunAutomaton::with_bool(dfa, true)?;
      // An unminimized DFA may have several sink states. Optimizations checking this
      // single state will miss the other sinks.
      let sink_state = run_automaton.base.tables.sink_state;

      Ok(Self {
        type_: automaton_type,
        term,
        run_automaton: Some(run_automaton),
        nfa_run_automaton: None,
        common_suffix_ref,
        finite,
        sink_state,
        transition: Transition::default(),
      })
    }
  }
  fn add_tail(
    &mut self,
    mut state: i32,
    term: &mut BytesRefBuilder<Vec<u8>>,
    mut idx: usize,
    lead_label: i32,
  ) -> Result<BytesRef<Vec<u8>>> {
    let mut max_index = None;
    let run_automaton = self
      .run_automaton
      .as_ref()
      .ok_or_else(|| LuceneError::illegal_state("normal compiled automaton is missing its DFA"))?;
    let automaton = &run_automaton.base.tables.automaton;
    let num_transitions = automaton.init_transition(state, &mut self.transition);
    // Find the last transition that admits a label strictly below lead_label.
    for i in 0..num_transitions {
      automaton.get_next_transition(&mut self.transition)?;
      if self.transition.min < lead_label {
        max_index = Some(i);
      } else {
        // Transitions are always sorted
        break;
      }
    }

    let max_index = max_index.ok_or_else(|| {
      LuceneError::illegal_state("no transition below the lead label exists in add_tail")
    })?;
    automaton.get_transition(state, max_index, &mut self.transition);
    // Append `floor_label`.
    let floor_label = if self.transition.max > lead_label - 1 {
      lead_label - 1
    } else {
      self.transition.max
    };

    term.grow(idx + 1)?;
    term.set_byte_at(idx, floor_label as u8);
    state = self.transition.dest;
    idx += 1;

    // Complete the largest accepted suffix by choosing the maximum label
    // of the last transition at each remaining state.
    loop {
      let num_transitions = automaton.get_num_transitions_with_state(state);

      if num_transitions == 0 {
        debug_assert!(run_automaton.is_accept(state)?);
        term.set_length(idx);
        return Ok(term.get_bytes_owner());
      }

      automaton.get_transition(state, num_transitions - 1, &mut self.transition);
      term.grow(idx + 1)?;
      term.set_byte_at(idx, self.transition.max as u8);
      state = self.transition.dest;
      idx += 1;
    }
  }
  /// Returns an iterator over the intersection of `terms` and the language
  /// accepted by this automaton.
  pub fn get_terms_enum<T>(&self, terms: T) -> Result<CompiledAutomatonTE<T>>
  where
    T: Terms,
  {
    // TODO: Consider accepting a start term so intersection can delegate here for the
    // specialized automaton types as well.
    let v = match self.type_ {
      AutomatonType::None => CompiledAutomatonTE::Empty(EmptyTermsEnumTermsWrapper::new(terms)),
      AutomatonType::All => CompiledAutomatonTE::TE(terms.iterator()?),
      AutomatonType::Single => {
        let term = self
          .term
          .as_ref()
          .ok_or_else(|| LuceneError::illegal_state("term must exist for AutomatonType::Single"))?;
        let terms_enum = terms.iterator()?;
        CompiledAutomatonTE::Single(SingleTermsEnum::new(terms_enum, term.clone()))
      },
      AutomatonType::Normal => CompiledAutomatonTE::Intersect(terms.intersect(self, None)?),
    };
    Ok(v)
  }

  /// Finds the greatest accepted term at or below `input`. Builds it in `output`
  /// and returns owned bytes, or `None` if the input precedes all accepted
  /// terms. Requires a normal DFA without dead states. The greedy suffix
  /// walk must terminate, as it does for a finite language.
  pub fn floor(
    &mut self,
    input: &BytesRef<Vec<u8>>,
    output: &mut BytesRefBuilder<Vec<u8>>,
  ) -> Result<Option<BytesRef<Vec<u8>>>> {
    let run_automaton = self
      .run_automaton
      .as_mut()
      .ok_or_else(|| LuceneError::illegal_state("normal compiled automaton is missing its DFA"))?;
    let mut state = 0;

    // Special case: empty string
    if input.length == 0 {
      return if run_automaton.is_accept(state)? {
        output.clear();
        Ok(Some(output.get_bytes_owner()))
      } else {
        Ok(None)
      };
    }

    let mut idx = 0;
    let mut stack = SmallVec::<i32, 8>::new();

    loop {
      let mut label = input.bytes[input.offset + idx] as i32;
      let mut next_state = run_automaton.step(state, label)?;

      if idx == input.length - 1 {
        if next_state != -1 && run_automaton.is_accept(next_state)? {
          // The complete input is accepted, so it is its own floor.
          output.grow(idx + 1)?;
          output.set_byte_at(idx, label as u8);
          output.set_length(input.length);
          return Ok(Some(output.get_bytes_owner()));
        } else {
          next_state = -1;
        }
      }

      if next_state == -1 {
        // Backtrack until the prefix itself is accepted or a smaller label can start the remaining
        // suffix.
        loop {
          let num_transitions = run_automaton
            .base
            .tables
            .automaton
            .get_num_transitions_with_state(state);
          if num_transitions == 0 {
            debug_assert!(run_automaton.is_accept(state)?);
            output.set_length(idx);
            return Ok(Some(output.get_bytes_owner()));
          } else {
            run_automaton
              .base
              .tables
              .automaton
              .get_transition(state, 0, &mut self.transition);
            if label - 1 < self.transition.min {
              if run_automaton.is_accept(state)? {
                output.set_length(idx);
                return Ok(Some(output.get_bytes_owner()));
              }
              let Some(previous_state) = stack.pop() else {
                return Ok(None);
              };
              state = previous_state;
              idx -= 1;
              label = input.bytes[input.offset + idx] as i32;
            } else {
              break;
            }
          }
        }
        return Ok(Some(self.add_tail(state, output, idx, label)?));
      } else {
        output.grow(idx + 1)?;
        output.set_byte_at(idx, label as u8);
        if !stack.spilled() && stack.len() == stack.capacity() {
          stack.reserve_exact(input.length - stack.len());
        }
        stack.push(state);
        state = next_state;
        idx += 1;
      }
    }
  }
  /// This method does nothing. Use [`Self::get_automaton`] to run the DFA or NFA on bytes.
  #[allow(dead_code)]
  pub fn get_byte_runnable(&self) {
    // use get_automaton instead of this
  }
  /// This method does nothing. Use [`Self::get_automaton`] to access DFA or NFA transitions.
  #[allow(dead_code)]
  pub fn get_transition_accessor(&self) {
    // use get_automaton instead of this
  }
  /// Clones the runner for matching and transition access. Returns an error
  /// when the compiled form does not have exactly one runner, including
  /// when the language was simplified.
  pub fn get_automaton(&self) -> Result<AutomatonEnum> {
    // Simplified languages can have neither runner, but a DFA and an NFA runner are
    // mutually exclusive.
    match (self.run_automaton.as_ref(), self.nfa_run_automaton.as_ref()) {
      (Some(_), Some(_)) => Err(LuceneError::illegal_state(
        "Both run_automaton and nfa_run_automaton are non-null",
      )),
      (Some(run), None) => Ok(AutomatonEnum::Byte(run.clone())),
      (None, Some(nfa)) => Ok(AutomatonEnum::NFA(nfa.clone())),
      (None, None) => Err(LuceneError::illegal_state(
        "Both run_automaton and nfa_run_automaton are None,, should not be called",
      )),
    }
  }
}

impl Accountable for CompiledAutomaton {
  fn ram_bytes_used(&self) -> Result<i64> {
    let mut size = 0i64;

    if let Some(term) = &self.term {
      size = size.saturating_add(size_of_vec(&term.bytes));
    }
    if let Some(run_automaton) = &self.run_automaton {
      size = size.saturating_add(run_automaton.ram_bytes_used()?);
    }
    if let Some(nfa_run_automaton) = &self.nfa_run_automaton {
      size = size.saturating_add(nfa_run_automaton.as_ref().ram_bytes_used()?);
    }
    if let Some(common_suffix_ref) = &self.common_suffix_ref {
      size = size
        .saturating_add(mem::size_of_val(common_suffix_ref.as_ref()) as i64)
        .saturating_add(size_of_vec(&common_suffix_ref.bytes));
    }
    size = size.saturating_add(self.transition.ram_bytes_used()?);

    Ok(size)
  }
}
impl Hash for CompiledAutomaton {
  fn hash<H>(&self, state: &mut H)
  where
    H: Hasher,
  {
    self.type_.hash(state);
    match self.type_ {
      AutomatonType::Single => {
        self.term.hash(state);
      },
      AutomatonType::Normal => {
        self.run_automaton.hash(state);
        hash_opt_ref_identity(&self.nfa_run_automaton, state);
      },
      AutomatonType::All | AutomatonType::None => {},
    }
  }
}
fn hash_opt_ref_identity<T, H>(v: &Option<T>, state: &mut H)
where
  H: Hasher,
{
  match v.as_ref() {
    None => 0usize.hash(state),
    Some(value) => {
      (value as *const T as usize).hash(state);
    },
  }
}
impl PartialEq for CompiledAutomaton {
  fn eq(&self, other: &Self) -> bool {
    if self.type_ != other.type_ {
      return false;
    }

    match self.type_ {
      AutomatonType::Single => self.term == other.term,
      AutomatonType::Normal => {
        self.run_automaton == other.run_automaton
          && match (
            self.nfa_run_automaton.as_ref(),
            other.nfa_run_automaton.as_ref(),
          ) {
            (None, None) => true,
            (Some(a), Some(b)) => std::ptr::eq(a, b),
            _ => false,
          }
      },
      AutomatonType::All | AutomatonType::None => true,
    }
  }
}

impl Eq for CompiledAutomaton {}
/// Automata are compiled into different internal forms for the most efficient
/// execution depending upon the language they accept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AutomatonType {
  /// Automaton that accepts no strings.
  None,
  /// Automaton that accepts all possible strings.
  All,
  /// Automaton that accepts only a single fixed string.
  Single,
  /// Catch-all for any other automata.
  Normal,
}

pub enum AutomatonEnum {
  Byte(ByteRunAutomaton),
  NFA(Box<NFARunAutomaton>),
}
impl AutomatonEnum {
  // Dispatch byte matching to the table-driven DFA or the lazy NFA runner.
  pub fn step(&mut self, state: i32, c: i32) -> Result<i32> {
    match self {
      AutomatonEnum::Byte(bra) => bra.step(state, c),
      AutomatonEnum::NFA(nfa) => nfa.step(state, c),
    }
  }

  pub fn is_accept(&self, state: i32) -> Result<bool> {
    match self {
      AutomatonEnum::Byte(bra) => bra.is_accept(state),
      AutomatonEnum::NFA(nfa) => nfa.is_accept(state),
    }
  }

  pub fn get_size(&self) -> Result<usize> {
    match self {
      AutomatonEnum::Byte(bra) => Ok(bra.get_size()),
      AutomatonEnum::NFA(nfa) => Ok(nfa.get_size()),
    }
  }

  pub fn run(&mut self, s: &[u8], offset: usize, length: usize) -> Result<bool> {
    match self {
      AutomatonEnum::Byte(bra) => {
        let sink_state = bra.base.tables.sink_state;
        if sink_state < 0 {
          return bra.run(s, offset, length);
        }
        let mut state = 0;
        for &b in &s[offset..offset + length] {
          // Every byte loops back to the same accepting state.
          if state == sink_state {
            break;
          }
          state = bra.step(state, i32::from(b))?;
          if state == -1 {
            return Ok(false);
          }
        }
        bra.is_accept(state)
      },
      AutomatonEnum::NFA(nfa) => ByteRunnable::run(nfa.as_mut(), s, offset, length),
    }
  }
  // Expose the same transition operations for both runners.

  pub fn init_transition(&mut self, state: i32, t: &mut Transition) -> Result<i32> {
    match self {
      AutomatonEnum::Byte(byte) => Ok(byte.base.tables.automaton.init_transition(state, t)),
      AutomatonEnum::NFA(nfa) => nfa.init_transition(state, t),
    }
  }

  pub fn get_next_transition(&mut self, t: &mut Transition) -> Result<()> {
    match self {
      AutomatonEnum::Byte(byte) => byte.base.tables.automaton.get_next_transition(t),
      AutomatonEnum::NFA(nfa) => nfa.get_next_transition(t),
    }
  }

  pub fn get_num_transitions_with_state(&mut self, state: i32) -> Result<i32> {
    match self {
      AutomatonEnum::Byte(byte) => Ok(
        byte
          .base
          .tables
          .automaton
          .get_num_transitions_with_state(state),
      ),
      AutomatonEnum::NFA(nfa) => nfa.get_num_transitions_with_state(state),
    }
  }

  pub fn get_transition(&mut self, state: i32, index: i32, t: &mut Transition) -> Result<()> {
    match self {
      AutomatonEnum::Byte(byte) => {
        byte.base.tables.automaton.get_transition(state, index, t);
        Ok(())
      },
      AutomatonEnum::NFA(nfa) => nfa.get_transition(state, index, t),
    }
  }
}

pub enum CompiledAutomatonTE<T>
where
  T: Terms,
{
  Empty(EmptyTermsEnumTermsWrapper<T>),
  TE(TermsTE<T>),
  Single(FilteredTermsEnum<TermsTE<T>, SingleTermsEnum>),
  Intersect(TermsIntersect<T>),
}

impl<T> BytesRefIterator for CompiledAutomatonTE<T>
where
  T: Terms,
  TermsIntersect<T>: TermsEnum<PostingsEnum = TermsPosting<T>>,
{
  type Value<'a>
    = BytesRefValueEnum<'a>
  where
    Self: 'a;

  fn next(&mut self) -> Result<Option<Self::Value<'_>>> {
    match self {
      Self::Empty(t) => t.next().map(|value| value.map(BytesRefValue::into_value)),
      Self::TE(t) => t.next().map(|value| value.map(BytesRefValue::into_value)),
      Self::Single(t) => t.next().map(|value| value.map(BytesRefValue::into_value)),
      Self::Intersect(t) => t.next().map(|value| value.map(BytesRefValue::into_value)),
    }
  }

  fn set_next(&mut self) -> Result<bool> {
    match self {
      Self::Empty(t) => t.set_next(),
      Self::TE(t) => t.set_next(),
      Self::Single(t) => t.set_next(),
      Self::Intersect(t) => t.set_next(),
    }
  }
}

impl<T> TermsEnum for CompiledAutomatonTE<T>
where
  T: Terms,
  TermsIntersect<T>: TermsEnum<PostingsEnum = TermsPosting<T>>,
{
  type AttributeSource<'a>
    = AttributeSourceEnum2<
    <TermsTE<T> as TermsEnum>::AttributeSource<'a>,
    <TermsIntersect<T> as TermsEnum>::AttributeSource<'a>,
  >
  where
    Self: 'a;
  type AttributeSourceMut<'a>
    = AttributeSourceEnum2<
    <TermsTE<T> as TermsEnum>::AttributeSourceMut<'a>,
    <TermsIntersect<T> as TermsEnum>::AttributeSourceMut<'a>,
  >
  where
    Self: 'a;

  fn attributes(&self) -> Result<Self::AttributeSource<'_>> {
    match self {
      Self::Empty(_) => Err(LuceneError::unsupported_operation("")),
      Self::TE(t) => Ok(AttributeSourceEnum2::A(t.attributes()?)),
      Self::Single(t) => Ok(AttributeSourceEnum2::A(t.attributes()?)),
      Self::Intersect(t) => Ok(AttributeSourceEnum2::B(t.attributes()?)),
    }
  }

  fn attributes_mut(&mut self) -> Result<Self::AttributeSourceMut<'_>> {
    match self {
      Self::Empty(_) => Err(LuceneError::unsupported_operation("")),
      Self::TE(t) => Ok(AttributeSourceEnum2::A(t.attributes_mut()?)),
      Self::Single(t) => Ok(AttributeSourceEnum2::A(t.attributes_mut()?)),
      Self::Intersect(t) => Ok(AttributeSourceEnum2::B(t.attributes_mut()?)),
    }
  }

  fn seek_exact<BS: ByteSource>(&mut self, term: &BytesRef<BS>) -> Result<bool> {
    match self {
      Self::Empty(t) => t.seek_exact(term),
      Self::TE(t) => t.seek_exact(term),
      Self::Single(t) => t.seek_exact(term),
      Self::Intersect(t) => t.seek_exact(term),
    }
  }

  crate::core::index::terms_enum::prepare_seek_exact_enum!(
    Empty(EmptyTermsEnumTermsWrapper<T>) => A,
    TE(TermsTE<T>) => B,
    Single(FilteredTermsEnum<TermsTE<T>, SingleTermsEnum>) => C,
    Intersect(TermsIntersect<T>) => D,
  );

  fn seek_ceil<BS: ByteSource>(&mut self, term: &BytesRef<BS>) -> Result<SeekStatus> {
    match self {
      Self::Empty(t) => t.seek_ceil(term),
      Self::TE(t) => t.seek_ceil(term),
      Self::Single(t) => t.seek_ceil(term),
      Self::Intersect(t) => t.seek_ceil(term),
    }
  }

  fn seek_exact_with_ord(&mut self, ord: i64) -> Result<()> {
    match self {
      Self::Empty(t) => t.seek_exact_with_ord(ord),
      Self::TE(t) => t.seek_exact_with_ord(ord),
      Self::Single(t) => t.seek_exact_with_ord(ord),
      Self::Intersect(t) => t.seek_exact_with_ord(ord),
    }
  }

  fn seek_exact_with_state<BS: ByteSource>(
    &mut self,
    term: &BytesRef<BS>,
    state: &TermStateEnum,
  ) -> Result<()> {
    match self {
      Self::Empty(t) => t.seek_exact_with_state(term, state),
      Self::TE(t) => t.seek_exact_with_state(term, state),
      Self::Single(t) => t.seek_exact_with_state(term, state),
      Self::Intersect(t) => t.seek_exact_with_state(term, state),
    }
  }

  fn term(&self) -> Result<Self::Value<'_>> {
    match self {
      Self::Empty(t) => t.term().map(BytesRefValue::into_value),
      Self::TE(t) => t.term().map(BytesRefValue::into_value),
      Self::Single(t) => t.term().map(BytesRefValue::into_value),
      Self::Intersect(t) => t.term().map(BytesRefValue::into_value),
    }
  }

  fn ord(&self) -> Result<i64> {
    match self {
      Self::Empty(t) => t.ord(),
      Self::TE(t) => t.ord(),
      Self::Single(t) => t.ord(),
      Self::Intersect(t) => t.ord(),
    }
  }

  fn doc_freq(&mut self) -> Result<i32> {
    match self {
      Self::Empty(t) => t.doc_freq(),
      Self::TE(t) => t.doc_freq(),
      Self::Single(t) => t.doc_freq(),
      Self::Intersect(t) => t.doc_freq(),
    }
  }

  fn total_term_freq(&mut self) -> Result<i64> {
    match self {
      Self::Empty(t) => t.total_term_freq(),
      Self::TE(t) => t.total_term_freq(),
      Self::Single(t) => t.total_term_freq(),
      Self::Intersect(t) => t.total_term_freq(),
    }
  }

  type PostingsEnum = TermsPosting<T>;

  fn postings(&mut self, reuse: Option<Self::PostingsEnum>) -> Result<Self::PostingsEnum> {
    match self {
      Self::Empty(t) => t.postings(reuse),
      Self::TE(t) => t.postings(reuse),
      Self::Single(t) => t.postings(reuse),
      Self::Intersect(t) => t.postings(reuse),
    }
  }

  fn postings_with_flags(
    &mut self,
    reuse: Option<Self::PostingsEnum>,
    flags: i32,
  ) -> Result<Self::PostingsEnum> {
    match self {
      Self::Empty(t) => t.postings_with_flags(reuse, flags),
      Self::TE(t) => t.postings_with_flags(reuse, flags),
      Self::Single(t) => t.postings_with_flags(reuse, flags),
      Self::Intersect(t) => t.postings_with_flags(reuse, flags),
    }
  }

  fn try_reuse_postings(&mut self, reuse: &mut Self::PostingsEnum, flags: i32) -> Result<bool> {
    match self {
      Self::Empty(t) => t.try_reuse_postings(reuse, flags),
      Self::TE(t) => t.try_reuse_postings(reuse, flags),
      Self::Single(t) => t.try_reuse_postings(reuse, flags),
      Self::Intersect(t) => t.try_reuse_postings(reuse, flags),
    }
  }

  type ImpactsEnum = ImpactsEnumEnum2<
    <TermsTE<T> as TermsEnum>::ImpactsEnum,
    <TermsIntersect<T> as TermsEnum>::ImpactsEnum,
  >;

  fn impacts(&mut self, flags: i32) -> Result<Self::ImpactsEnum> {
    match self {
      Self::Empty(_) => Err(LuceneError::illegal_state(
        "this method should never be called",
      )),
      Self::TE(t) => t.impacts(flags).map(ImpactsEnumEnum2::A),
      Self::Single(t) => t.impacts(flags).map(ImpactsEnumEnum2::A),
      Self::Intersect(t) => t.impacts(flags).map(ImpactsEnumEnum2::B),
    }
  }

  fn term_state(&mut self) -> Result<TermStateEnum> {
    match self {
      Self::Empty(t) => t.term_state(),
      Self::TE(t) => t.term_state(),
      Self::Single(t) => t.term_state(),
      Self::Intersect(t) => t.term_state(),
    }
  }
}
