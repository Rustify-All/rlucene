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
use super::SynonymTestAnalyzer;
use super::base_synonym_parser_test_case::assert_analyzes_to_positions;
use crate::analysis::common::analysis_impl::core::flatten_graph_filter::FlattenGraphFilter;
use crate::analysis::common::analysis_impl::synonym::{
  solr_synonym_parser::SolrSynonymParser,
  synonym_graph_filter::SynonymGraphFilter,
  synonym_map::{Builder, Parser, SynonymMap, WORD_SEPARATOR},
};
use crate::core::analysis::analyzer::{
  Analyzer, AnalyzerEnum, AnalyzerStoredValue, TokenStreamComponents,
};
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_stream::{AnalyzerTokenStreams, TokenStream};
use crate::core::document::{document::Document, field::Store, text_field::TextField};
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_writer::MAX_TERM_LENGTH;
use crate::core::search::phrase_query::PhraseQuery;
use crate::core::store::{byte_array_data_input::ByteArrayDataInput, data_input::DataInput};
use crate::core::util::attribute_source::AttributeSource;
use crate::core::util::automation::{
  automaton::{Automaton, Builder as AutomatonBuilder},
  operations::Operations,
  transition::Transition,
  transition_accessor::TransitionAccessor,
};
use crate::core::util::close::{Closeable, CloseableRef};
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::core::util::fst_impl::util::Util;
use crate::core::util::ints_ref::IntsRef;
use crate::core::util::ints_ref_builder::IntsRefBuilder;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_analyzes_to2, assert_analyzes_to4, assert_analyzes_to6, assert_analyzes_to8,
  assert_analyzes_to10, assert_graph_strings, assert_token_stream_contents12,
  check_analysis_consistency1, check_one_term, check_random_data,
};
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::analysis::mock_graph_token_filter::MockGraphTokenFilter;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, SIMPLE, WHITESPACE};
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::automaton::automaton_test_util::{
  AutomatonTestUtil, RandomAcceptedStrings,
};
use crate::test_framework::core::util::lucene_test_case::{
  at_least_usize, new_directory_shared, new_index_writer_config_with_analyzer, new_searcher, random,
};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::{Rng, RngExt};
use std::collections::HashSet;
use std::sync::{
  Arc,
  atomic::{AtomicUsize, Ordering},
};

#[allow(dead_code)] // for quick search
struct TestSynonymGraphFilter;

// The analyzer owns its filters. Read the counters on end() instead of keeping
// references to filters inside the reusable components.
#[derive(Default)]
struct FilterStats {
  capture_count: AtomicUsize,
  max_lookahead_used: AtomicUsize,
  max_flatten_lookahead: AtomicUsize,
}
struct ObserveEnd<T> {
  input: T,
  stats: Arc<FilterStats>,
  record: fn(&T, &FilterStats),
}
impl<T: TokenStream> TokenStream for ObserveEnd<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    self.input.increment_token()
  }
  fn end(&mut self) -> Result<()> {
    self.input.end()?;
    (self.record)(&self.input, &self.stats);
    Ok(())
  }
  fn reset(&mut self) -> Result<()> {
    self.input.reset()
  }
  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.input.set_reader(input)
  }
  fn get_attribute_source(&self) -> &Self::Attrs {
    self.input.get_attribute_source()
  }
  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.input.get_attribute_source_mut()
  }
}
impl<T: TokenStream> Closeable for ObserveEnd<T> {
  fn close(&mut self) -> Result<()> {
    self.input.close()
  }
}
struct GraphAnalyzer {
  stored: AnalyzerStoredValue,
  map: Arc<SynonymMap>,
  ignore_case: bool,
  flatten: bool,
  stats: Arc<FilterStats>,
}
impl Analyzer for GraphAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    // Each component chain owns its tokenizer and filter state. The flattening variant also
    // lowercases at tokenization.
    let tokenizer = MockTokenizer::with_automaton(
      random(),
      WHITESPACE.clone(),
      self.flatten,
      MAX_TERM_LENGTH / 2,
    );
    let syn_filter = SynonymGraphFilter::new(tokenizer, self.map.clone(), self.ignore_case)?;
    let syn_filter = ObserveEnd {
      input: syn_filter,
      stats: self.stats.clone(),
      record: |syn, stats| {
        stats
          .capture_count
          .store(syn.get_capture_count(), Ordering::Relaxed);
        stats
          .max_lookahead_used
          .store(syn.get_max_lookahead_used(), Ordering::Relaxed);
      },
    };
    // Record lookahead for the outer filter separately from synonym matching. Both observations
    // happen during end().
    if self.flatten {
      let flatten_filter = FlattenGraphFilter::new(syn_filter);
      let flatten_filter = ObserveEnd {
        input: flatten_filter,
        stats: self.stats.clone(),
        record: |flat, stats| {
          stats
            .max_flatten_lookahead
            .store(flat.get_max_lookahead_used(), Ordering::Relaxed);
        },
      };
      return Ok(TokenStreamComponents::new(
        AnalyzerTokenStreams::Custom(Box::new(flatten_filter)),
        None,
      ));
    }
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(syn_filter)),
      None,
    ))
  }
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored
  }
}
impl Closeable for GraphAnalyzer {
  fn close(&mut self) -> Result<()> {
    self.stored.close()
  }
}
// The synonym "x" spans both input positions. The original "a b" path keeps its individual
// offsets.
#[test]
fn test_basic_keep_orig_one_output() -> Result<()> {
  let mut b = Builder::new()?;
  add(&mut b, "a b", "x", true)?;
  let mut analyzer = get_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "c a b",
    &["c", "x", "a", "b"],
    Some(&[0, 2, 2, 4]),
    Some(&[1, 5, 3, 5]),
    Some(&["word", "SYNONYM", "word", "word"]),
    Some(&[1, 1, 0, 1]),
    Some(&[1, 2, 1, 1]),
  )?;
  analyzer.close()
}

// Keeping the original is specific to each match. The second rule replaces "e f" outright.
#[test]
fn test_mixed_keep_orig() -> Result<()> {
  let mut b = Builder::new()?;
  add(&mut b, "a b", "x", true)?;
  add(&mut b, "e f", "y", false)?;
  let mut analyzer = get_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "c a b c e f g",
    &["c", "x", "a", "b", "c", "y", "g"],
    Some(&[0, 2, 2, 4, 6, 8, 12]),
    Some(&[1, 5, 3, 5, 7, 11, 13]),
    Some(&["word", "SYNONYM", "word", "word", "word", "SYNONYM", "word"]),
    Some(&[1, 1, 0, 1, 1, 1, 1]),
    Some(&[1, 2, 1, 1, 1, 1, 1]),
  )?;
  analyzer.close()
}

// Each "b" could start a rule, but none is followed by "a". Replay every buffered token exactly
// once.
#[test]
fn test_no_parse_after_buffer() -> Result<()> {
  let mut b = Builder::new()?;
  add(&mut b, "b a", "x", true)?;
  let mut analyzer = get_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "b b b",
    &["b", "b", "b"],
    Some(&[0, 2, 4]),
    Some(&[1, 3, 5]),
    Some(&["word", "word", "word"]),
    Some(&[1, 1, 1]),
    Some(&[1, 1, 1]),
  )?;
  analyzer.close()
}

#[test]
fn test_one_input_multiple_output_keep_orig() -> Result<()> {
  let mut b = Builder::new()?;
  add(&mut b, "a b", "x", true)?;
  add(&mut b, "a b", "y", true)?;
  let mut analyzer = get_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "c a b c",
    &["c", "x", "y", "a", "b", "c"],
    Some(&[0, 2, 2, 2, 4, 6]),
    Some(&[1, 5, 5, 3, 5, 7]),
    Some(&["word", "SYNONYM", "SYNONYM", "word", "word", "word"]),
    Some(&[1, 1, 0, 0, 1, 1, 1, 1]),
    Some(&[1, 2, 2, 1, 1, 1, 1, 1]),
  )?;
  analyzer.close()
}

// The generated "spiderman" must span the two original words and carry the synonym type.
#[test]
fn test_position_length_and_type_simple() -> Result<()> {
  let test_file = "spider man, spiderman";
  let analyzer = solr_syns_to_analyzer(test_file)?;
  assert_analyzes_to_positions(
    &analyzer,
    "spider man",
    &["spiderman", "spider", "man"],
    &["SYNONYM", "word", "word"],
    &[1, 0, 1],
    &[2, 1, 1],
  )?;
  Ok(())
}

// Escaped commas and arrows belong to the terms on either side of the rule.
#[test]
fn test_escaped_stuff() -> Result<()> {
  let test_file = concat!("a\\=>a => b\\=>b\n", "a\\,a => b\\,b",);
  let mut analyzer = solr_syns_to_analyzer(test_file)?;
  assert_analyzes_to8(&mut random(), &analyzer, "ball", &["ball"], Some(&[1]))?;
  assert_analyzes_to8(&mut random(), &analyzer, "a=>a", &["b=>b"], Some(&[1]))?;
  assert_analyzes_to8(&mut random(), &analyzer, "a,a", &["b,b"], Some(&[1]))?;
  analyzer.close()
}

// The letter tokenizer drops the numeric output entirely. A rule cannot produce an empty analyzed
// phrase.
#[test]
fn test_invalid_analyzes_to_nothing_output() -> Result<()> {
  let test_file = "a => 1";
  let mut analyzer = MockAnalyzer::with_automaton(&mut random(), SIMPLE.clone(), false);
  let mut parser = SolrSynonymParser::new(true, true, &analyzer)?;
  let err = parser
    .parse(test_file.as_bytes())
    .expect_err("invalid synonym");
  assert!(matches!(err.kind(), LuceneErrorKind::Parse { .. }));
  analyzer.close()
}

// An explicit mapping permits only one unescaped arrow.
#[test]
fn test_invalid_double_map() -> Result<()> {
  let test_file = "a => b => c";
  let mut analyzer = MockAnalyzer::new(&mut random());
  let mut parser = SolrSynonymParser::new(true, true, &analyzer)?;
  let err = parser
    .parse(test_file.as_bytes())
    .expect_err("invalid synonym");
  assert!(matches!(err.kind(), LuceneErrorKind::Parse { .. }));
  analyzer.close()
}

// Check equivalent terms, multiple explicit outputs for one key and equivalent multi-word
// phrases.
#[test]
fn test_simple() -> Result<()> {
  let test_file = concat!(
    "i-pod, ipod, ipoooood\n",
    "foo => foo bar\n",
    "foo => baz\n",
    "this test, that testing",
  );
  let mut analyzer = solr_syns_to_analyzer(test_file)?;
  assert_analyzes_to8(&mut random(), &analyzer, "ball", &["ball"], Some(&[1]))?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "i-pod",
    &["ipod", "ipoooood", "i-pod"],
    Some(&[1, 0, 0]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "foo",
    &["foo", "baz", "bar"],
    Some(&[1, 0, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "this test",
    &["that", "this", "testing", "test"],
    Some(&[1, 0, 1, 0]),
  )?;
  analyzer.close()
}

// After the longer candidate beginning with "c g a f" fails, emit the five-token replacement for
// "c" and retry the saved suffix.
#[test]
fn test_buffer_length() -> Result<()> {
  let test_file = concat!(
    "c => 8 2 5 6 7\n",
    "f c e d f, 1\n",
    "c g a f d, 6 5 5\n",
    "e c => 4\n",
    "g => 5\n",
    "a g b f e => 5 0 7 7\n",
    "b => 1",
  );
  let analyzer = solr_syns_to_analyzer(test_file)?;
  let doc = "b c g a f b d";
  let expected = ["1", "8", "2", "5", "6", "7", "5", "a", "f", "1", "d"];
  assert_analyzes_to6(&mut random(), &analyzer, doc, &expected)?;
  Ok(())
}

// Parse Solr rules once and use the flattening analyzer for every stream returned by this helper.
fn solr_syns_to_analyzer(syns: &str) -> Result<GraphAnalyzer> {
  let mut analyzer = MockAnalyzer::new(&mut random());
  let mut parser = SolrSynonymParser::new(true, true, &analyzer)?;
  parser.parse(syns.as_bytes())?;
  let map = parser.build()?;
  analyzer.close()?;
  Ok(get_flatten_analyzer(Arc::new(map), true))
}
// Failure on the fourth token requires replaying the entire unmatched prefix in order.
#[test]
fn test_more_than_one_look_ahead() -> Result<()> {
  let mut b = Builder::new()?;
  add(&mut b, "a b c d", "x", true)?;
  let mut analyzer = get_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "a b c e",
    &["a", "b", "c", "e"],
    Some(&[0, 2, 4, 6]),
    Some(&[1, 3, 5, 7]),
    Some(&["word", "word", "word", "word"]),
    Some(&[1, 1, 1, 1]),
    Some(&[1, 1, 1, 1]),
  )?;
  analyzer.close()
}

// The first "b" takes the shorter rule. A later "b b" must still match the longer one.
#[test]
fn test_lookahead_after_parse() -> Result<()> {
  let mut b = Builder::new()?;
  add(&mut b, "b b", "x", true)?;
  add(&mut b, "b", "y", true)?;
  let analyzer = get_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to4(
    &mut random(),
    &analyzer,
    "b a b b",
    &["y", "b", "a", "x", "b", "b"],
    Some(&[0, 0, 2, 4, 4, 6]),
    Some(&[1, 1, 3, 7, 5, 7]),
    None,
    Some(&[1, 0, 1, 1, 0, 1]),
    Some(&[1, 1, 1, 2, 1, 1]),
    true,
  )?;
  Ok(())
}

// The three-token rule runs past end of input. Both saved tokens must independently match the
// one-token rule.
#[test]
fn test_lookahead_second_parse() -> Result<()> {
  let mut b = Builder::new()?;
  add(&mut b, "b b b", "x", true)?;
  add(&mut b, "b", "y", true)?;
  let analyzer = get_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to4(
    &mut random(),
    &analyzer,
    "b b",
    &["y", "b", "y", "b"],
    Some(&[0, 0, 2, 2]),
    Some(&[1, 1, 3, 3]),
    None,
    Some(&[1, 0, 1, 0]),
    Some(&[1, 1, 1, 1]),
    true,
  )?;
  Ok(())
}

#[test]
fn test_one_input_multiple_output_no_keep_orig() -> Result<()> {
  let mut b = Builder::new()?;
  add(&mut b, "a b", "x", false)?;
  add(&mut b, "a b", "y", false)?;
  let mut analyzer = get_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "c a b c",
    &["c", "x", "y", "c"],
    Some(&[0, 2, 2, 6]),
    Some(&[1, 5, 5, 7]),
    Some(&["word", "SYNONYM", "SYNONYM", "word"]),
    Some(&[1, 1, 0, 1]),
    Some(&[1, 1, 1, 1]),
  )?;
  analyzer.close()
}

// When rules share a key, one request to keep the original is enough to retain its path once.
#[test]
fn test_one_input_multiple_output_mixed_keep_orig() -> Result<()> {
  let mut b = Builder::new()?;
  add(&mut b, "a b", "x", true)?;
  add(&mut b, "a b", "y", false)?;
  let mut analyzer = get_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "c a b c",
    &["c", "x", "y", "a", "b", "c"],
    Some(&[0, 2, 2, 2, 4, 6]),
    Some(&[1, 5, 5, 3, 5, 7]),
    Some(&["word", "SYNONYM", "SYNONYM", "word", "word", "word"]),
    Some(&[1, 1, 0, 0, 1, 1, 1, 1]),
    Some(&[1, 2, 2, 1, 1, 1, 1, 1]),
  )?;
  analyzer.close()
}

#[test]
fn test_syn_at_end() -> Result<()> {
  let mut b = Builder::new()?;
  add(&mut b, "a b", "x", true)?;
  let mut analyzer = get_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "c d e a b",
    &["c", "d", "e", "x", "a", "b"],
    Some(&[0, 2, 4, 6, 6, 8]),
    Some(&[1, 3, 5, 9, 7, 9]),
    Some(&["word", "word", "word", "SYNONYM", "word", "word"]),
    Some(&[1, 1, 1, 1, 0, 1]),
    Some(&[1, 1, 1, 2, 1, 1]),
  )?;
  analyzer.close()
}

#[test]
fn test_two_syns_in_arow() -> Result<()> {
  let mut b = Builder::new()?;
  add(&mut b, "a", "x", false)?;
  let mut analyzer = get_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "c a a b",
    &["c", "x", "x", "b"],
    Some(&[0, 2, 4, 6]),
    Some(&[1, 3, 5, 7]),
    Some(&["word", "SYNONYM", "SYNONYM", "word"]),
    Some(&[1, 1, 1, 1]),
    Some(&[1, 1, 1, 1]),
  )?;
  analyzer.close()
}

// The two generated phrases and the original use separate intermediate positions and rejoin
// before "d".
#[test]
fn test_basic_keep_orig_two_outputs() -> Result<()> {
  let mut b = Builder::new()?;
  add(&mut b, "a b", "x y", true)?;
  add(&mut b, "a b", "m n o", true)?;
  let mut analyzer = get_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "c a b d",
    &["c", "x", "m", "a", "y", "n", "o", "b", "d"],
    Some(&[0, 2, 2, 2, 2, 2, 2, 4, 6]),
    Some(&[1, 5, 5, 3, 5, 5, 5, 5, 7]),
    Some(&[
      "word", "SYNONYM", "SYNONYM", "word", "SYNONYM", "SYNONYM", "SYNONYM", "word", "word",
    ]),
    Some(&[1, 1, 0, 0, 1, 1, 1, 1, 1]),
    Some(&[1, 1, 2, 4, 4, 1, 2, 1, 1]),
  )?;
  analyzer.close()
}

// No token starts a rule, so the filter can pass through the live attributes without saving a
// snapshot.
#[test]
fn test_no_capture_if_no_match() -> Result<()> {
  let mut b = Builder::new()?;
  add(&mut b, "a b", "x y", true)?;
  let mut analyzer = get_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "c d d",
    &["c", "d", "d"],
    Some(&[0, 2, 4]),
    Some(&[1, 3, 5]),
    Some(&["word", "word", "word"]),
    Some(&[1, 1, 1]),
    Some(&[1, 1, 1]),
  )?;
  assert_eq!(0, analyzer.stats.capture_count.load(Ordering::Relaxed));
  analyzer.close()
}

#[test]
fn test_basic_not_keep_orig_one_output() -> Result<()> {
  let mut b = Builder::new()?;
  add(&mut b, "a b", "x", false)?;
  let mut analyzer = get_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "c a b",
    &["c", "x"],
    Some(&[0, 2]),
    Some(&[1, 5]),
    Some(&["word", "SYNONYM"]),
    Some(&[1, 1]),
    Some(&[1, 1]),
  )?;
  analyzer.close()
}

#[test]
fn test_basic_no_keep_orig_two_outputs() -> Result<()> {
  let mut b = Builder::new()?;
  add(&mut b, "a b", "x y", false)?;
  add(&mut b, "a b", "m n o", false)?;
  let mut analyzer = get_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "c a b d",
    &["c", "x", "m", "y", "n", "o", "d"],
    Some(&[0, 2, 2, 2, 2, 2, 6]),
    Some(&[1, 5, 5, 5, 5, 5, 7]),
    Some(&[
      "word", "SYNONYM", "SYNONYM", "SYNONYM", "SYNONYM", "SYNONYM", "word",
    ]),
    Some(&[1, 1, 0, 1, 1, 1, 1]),
    Some(&[1, 1, 2, 3, 1, 1, 1]),
  )?;
  analyzer.close()
}

// Lowercase lookup matches the uppercase phrase. An unmatched "D" must keep its original
// spelling.
#[test]
fn test_ignore_case() -> Result<()> {
  let mut b = Builder::new()?;
  add(&mut b, "a b", "x y", false)?;
  add(&mut b, "a b", "m n o", false)?;
  let mut analyzer = get_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "c A B D",
    &["c", "x", "m", "y", "n", "o", "D"],
    Some(&[0, 2, 2, 2, 2, 2, 6]),
    Some(&[1, 5, 5, 5, 5, 5, 7]),
    Some(&[
      "word", "SYNONYM", "SYNONYM", "SYNONYM", "SYNONYM", "SYNONYM", "word",
    ]),
    Some(&[1, 1, 0, 1, 1, 1, 1]),
    Some(&[1, 1, 2, 3, 1, 1, 1]),
  )?;
  analyzer.close()
}

#[test]
fn test_do_not_ignore_case() -> Result<()> {
  let mut b = Builder::new()?;
  add(&mut b, "a b", "x y", false)?;
  add(&mut b, "a b", "m n o", false)?;
  let mut analyzer = get_analyzer(Arc::new(b.build()?), false);
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "c A B D",
    &["c", "A", "B", "D"],
    Some(&[0, 2, 4, 6]),
    Some(&[1, 3, 5, 7]),
    Some(&["word", "word", "word", "word"]),
    Some(&[1, 1, 1, 1]),
    Some(&[1, 1, 1, 1]),
  )?;
  analyzer.close()
}

// End of input cuts off a candidate. Flush both buffered words in their original order.
#[test]
fn test_buffered_finish1() -> Result<()> {
  let mut b = Builder::new()?;
  add(&mut b, "a b c", "m n o", false)?;
  let mut analyzer = get_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "c a b",
    &["c", "a", "b"],
    Some(&[0, 2, 4]),
    Some(&[1, 3, 5]),
    Some(&["word", "word", "word"]),
    Some(&[1, 1, 1]),
    Some(&[1, 1, 1]),
  )?;
  analyzer.close()
}

// The final token breaks the first rule and starts another incomplete one. Both words must
// survive.
#[test]
fn test_buffered_finish2() -> Result<()> {
  let mut b = Builder::new()?;
  add(&mut b, "a b", "m n o", false)?;
  add(&mut b, "d e", "m n o", false)?;
  let mut analyzer = get_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "c a d",
    &["c", "a", "d"],
    Some(&[0, 2, 4]),
    Some(&[1, 3, 5]),
    Some(&["word", "word", "word"]),
    Some(&[1, 1, 1]),
    Some(&[1, 1, 1]),
  )?;
  analyzer.close()
}

#[test]
fn test_can_reuse() -> Result<()> {
  let mut b = Builder::new()?;
  add(&mut b, "a b", "x", true)?;
  let mut analyzer = get_analyzer(Arc::new(b.build()?), true);
  for _ in 0..10 {
    assert_analyzes_to2(
      &mut random(),
      &analyzer,
      "c a b",
      &["c", "x", "a", "b"],
      Some(&[0, 2, 2, 4]),
      Some(&[1, 5, 3, 5]),
      Some(&["word", "SYNONYM", "word", "word"]),
      Some(&[1, 1, 0, 1]),
      Some(&[1, 2, 1, 1]),
    )?;
  }
  analyzer.close()
}

// One generated "z" reaches the same end position as the three retained input terms.
#[test]
fn test_many_to_one() -> Result<()> {
  let mut b = Builder::new()?;
  add(&mut b, "a b c", "z", true)?;
  let mut analyzer = get_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "a b c d",
    &["z", "a", "b", "c", "d"],
    Some(&[0, 0, 2, 4, 6]),
    Some(&[5, 1, 3, 5, 7]),
    Some(&["SYNONYM", "word", "word", "word", "word"]),
    Some(&[1, 0, 1, 1, 1]),
    Some(&[3, 1, 1, 1, 1]),
  )?;
  analyzer.close()
}

// Read through "c" to try the longer rule. When "e" breaks it, consume only "a b" and retry "c
// e".
#[test]
fn test_buffer_after_match() -> Result<()> {
  let mut b = Builder::new()?;
  add(&mut b, "a b c d", "x", true)?;
  add(&mut b, "a b", "y", false)?;
  let mut analyzer = get_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "f a b c e",
    &["f", "y", "c", "e"],
    Some(&[0, 2, 6, 8]),
    Some(&[1, 5, 7, 9]),
    Some(&["word", "SYNONYM", "word", "word"]),
    Some(&[1, 1, 1, 1]),
    Some(&[1, 1, 1, 1]),
  )?;
  analyzer.close()
}

// Direct construction requires a map with an FST. Factories handle an empty map before
// constructing the filter.
#[test]
fn test_zero_syns() -> Result<()> {
  let mut tokenizer = MockTokenizer::new(random());
  tokenizer.set_reader("aa bb".into())?;
  let expected = SynonymGraphFilter::new(tokenizer, Builder::with_dedup(true)?.build()?, true)
    .err()
    .expect("empty map");
  let LuceneErrorKind::IllegalArgument(err) = expected.kind() else {
    panic!("{expected}")
  };
  assert_eq!("fst must be non-null", err.message);
  Ok(())
}

// The generated "b" extends beyond the last input position but shares the source offsets with
// "a".
#[test]
fn test_output_hangs_off_end() -> Result<()> {
  let mut b = Builder::with_dedup(true)?;
  let keep_orig = false;
  add(&mut b, "a", "a b", keep_orig)?;
  let mut analyzer = get_flatten_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to4(
    &mut random(),
    &analyzer,
    "a",
    &["a", "b"],
    Some(&[0, 0]),
    Some(&[1, 1]),
    None,
    Some(&[1, 1]),
    Some(&[1, 1]),
    true,
  )?;
  analyzer.close()
}

#[test]
fn test_dedup() -> Result<()> {
  let mut b = Builder::with_dedup(true)?;
  let keep_orig = false;
  add(&mut b, "a b", "ab", keep_orig)?;
  add(&mut b, "a b", "ab", keep_orig)?;
  add(&mut b, "a b", "ab", keep_orig)?;
  let mut analyzer = get_flatten_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to8(&mut random(), &analyzer, "a b", &["ab"], Some(&[1]))?;
  analyzer.close()
}

#[test]
fn test_no_dedup() -> Result<()> {
  let mut b = Builder::with_dedup(false)?;
  let keep_orig = false;
  add(&mut b, "a b", "ab", keep_orig)?;
  add(&mut b, "a b", "ab", keep_orig)?;
  add(&mut b, "a b", "ab", keep_orig)?;
  let mut analyzer = get_flatten_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "a b",
    &["ab", "ab", "ab"],
    Some(&[1, 0, 0]),
  )?;
  analyzer.close()
}

// If the four-token rule fails at its last word, retry at "x" so the inner "x c" rule can still
// match.
#[test]
fn test_matching() -> Result<()> {
  let mut b = Builder::with_dedup(true)?;
  let keep_orig = false;
  add(&mut b, "a b", "ab", keep_orig)?;
  add(&mut b, "a c", "ac", keep_orig)?;
  add(&mut b, "a", "aa", keep_orig)?;
  add(&mut b, "b", "bb", keep_orig)?;
  add(&mut b, "z x c v", "zxcv", keep_orig)?;
  add(&mut b, "x c", "xc", keep_orig)?;
  let mut analyzer = get_flatten_analyzer(Arc::new(b.build()?), true);
  check_one_term(&mut random(), &analyzer, "$", "$")?;
  check_one_term(&mut random(), &analyzer, "a", "aa")?;
  check_one_term(&mut random(), &analyzer, "b", "bb")?;
  assert_analyzes_to8(&mut random(), &analyzer, "a $", &["aa", "$"], Some(&[1, 1]))?;
  assert_analyzes_to8(&mut random(), &analyzer, "$ a", &["$", "aa"], Some(&[1, 1]))?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "a a",
    &["aa", "aa"],
    Some(&[1, 1]),
  )?;
  assert_analyzes_to8(&mut random(), &analyzer, "z x c v", &["zxcv"], Some(&[1]))?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "z x c $",
    &["z", "xc", "$"],
    Some(&[1, 1, 1]),
  )?;
  analyzer.close()
}

#[test]
fn test_basic1() -> Result<()> {
  let mut b = Builder::with_dedup(true)?;
  add(&mut b, "a", "foo", true)?;
  add(&mut b, "a b", "bar fee", true)?;
  add(&mut b, "b c", "dog collar", true)?;
  add(&mut b, "c d", "dog harness holder extras", true)?;
  add(&mut b, "m c e", "dog barks loudly", false)?;
  add(&mut b, "i j k", "feep", true)?;
  add(&mut b, "e f", "foo bar", false)?;
  add(&mut b, "e f", "baz bee", false)?;
  add(&mut b, "z", "boo", false)?;
  add(&mut b, "y", "bee", true)?;
  let analyzer = get_flatten_analyzer(Arc::new(b.build()?), true);
  // The longer "a b" consumes the start of "b c". Neither the shorter "a" rule nor the
  // overlapping "b c" rule contributes another path.
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "a b c",
    &["bar", "a", "fee", "b", "c"],
    Some(&[1, 0, 1, 0, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "x a b c d",
    &[
      "x", "bar", "a", "fee", "b", "dog", "c", "harness", "d", "holder", "extras",
    ],
    Some(&[1, 1, 0, 1, 0, 1, 0, 1, 0, 1, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "a b a",
    &["bar", "a", "fee", "b", "foo", "a"],
    Some(&[1, 0, 1, 0, 1, 0]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "c d c d",
    &[
      "dog", "c", "harness", "d", "holder", "extras", "dog", "c", "harness", "d", "holder",
      "extras",
    ],
    Some(&[1, 0, 1, 0, 1, 1, 1, 0, 1, 0, 1, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "e f",
    &["foo", "baz", "bar", "bee"],
    Some(&[1, 0, 1, 0]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "g i j k g",
    &["g", "feep", "i", "j", "k", "g"],
    Some(&[1, 1, 0, 1, 1, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "a m c e x",
    &["foo", "a", "dog", "barks", "loudly", "x"],
    Some(&[1, 0, 1, 1, 1, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "c d m c e x",
    &[
      "dog", "c", "harness", "d", "holder", "extras", "dog", "barks", "loudly", "x",
    ],
    Some(&[1, 0, 1, 0, 1, 1, 1, 1, 1, 1]),
  )?;
  assert!(analyzer.stats.capture_count.load(Ordering::Relaxed) > 0);
  // These tokens cannot start any rule, so the capture count should be zero after reuse.
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "p q r s t",
    &["p", "q", "r", "s", "t"],
    Some(&[1, 1, 1, 1, 1]),
  )?;
  assert_eq!(0, analyzer.stats.capture_count.load(Ordering::Relaxed));
  // Even a one-token match needs a snapshot when the original must be replayed.
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "p q z y t",
    &["p", "q", "boo", "bee", "y", "t"],
    Some(&[1, 1, 1, 1, 0, 1]),
  )?;
  assert!(analyzer.stats.capture_count.load(Ordering::Relaxed) > 0);
  Ok(())
}

#[test]
fn test_basic2() -> Result<()> {
  // The first toggle selects replacement only. The loop exits after this pass, so these
  // assertions exercise reuse across expansions of different lengths with originals omitted.
  let mut keep_orig = true;
  loop {
    keep_orig = !keep_orig;
    let mut b = Builder::with_dedup(true)?;
    add(&mut b, "aaa", "aaaa1 aaaa2 aaaa3", keep_orig)?;
    add(&mut b, "bbb", "bbbb1 bbbb2", keep_orig)?;
    let analyzer = get_flatten_analyzer(Arc::new(b.build()?), true);
    if keep_orig {
      assert_analyzes_to8(
        &mut random(),
        &analyzer,
        "xyzzy bbb pot of gold",
        &["xyzzy", "bbbb1", "bbb", "bbbb2", "pot", "of", "gold"],
        Some(&[1, 1, 0, 1, 1, 1, 1]),
      )?;
      assert_analyzes_to8(
        &mut random(),
        &analyzer,
        "xyzzy aaa pot of gold",
        &[
          "xyzzy", "aaaa1", "aaa", "aaaa2", "aaaa2", "pot", "of", "gold",
        ],
        Some(&[1, 1, 0, 1, 1, 1, 1, 1]),
      )?;
    } else {
      assert_analyzes_to8(
        &mut random(),
        &analyzer,
        "xyzzy bbb pot of gold",
        &["xyzzy", "bbbb1", "bbbb2", "pot", "of", "gold"],
        Some(&[1, 1, 1, 1, 1, 1]),
      )?;
      assert_analyzes_to8(
        &mut random(),
        &analyzer,
        "xyzzy aaa pot of gold",
        &["xyzzy", "aaaa1", "aaaa2", "aaaa3", "pot", "of", "gold"],
        Some(&[1, 1, 1, 1, 1, 1, 1]),
      )?;
    }
    if !keep_orig {
      break;
    }
  }
  Ok(())
}

// Indexing stores the start position of each term and loses the length of the edge for "wtf".
// Check both kinds of phrase-query error caused by this loss.
#[test]
fn test_flattened_graph() -> Result<()> {
  let mut b = Builder::new()?;
  add(&mut b, "wtf", "what the fudge", true)?;
  let analyzer = get_flatten_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to4(
    &mut random(),
    &analyzer,
    "wtf happened",
    &["what", "wtf", "the", "fudge", "happened"],
    Some(&[0, 0, 0, 0, 4]),
    Some(&[3, 3, 3, 3, 12]),
    None,
    Some(&[1, 0, 1, 1, 1]),
    Some(&[1, 3, 1, 1, 1]),
    true,
  )?;
  let mut rng = random();
  let dir = new_directory_shared(&mut rng)?;
  let config =
    new_index_writer_config_with_analyzer(&mut rng, AnalyzerEnum::Custom(Box::new(analyzer)))?;
  let w = RandomIndexWriter::with_config(&mut rng, dir.clone(), config);
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    "field",
    "wtf happened".to_owned(),
    Store::No,
  )?);
  w.add_document(&mut rng, &mut doc)?;
  let r = w.get_reader(&mut rng)?;
  w.close(&mut rng)?;
  let searcher = new_searcher(&mut rng, r)?;
  // "what" is separated from "happened" by the rest of its expansion.
  assert_eq!(
    0,
    searcher.count(PhraseQuery::from_terms_no_slop(
      "field",
      ["what", "happened"]
    )?)?
  );
  // False negative. The original "wtf" path leads directly to "happened", but their indexed
  // starts are three positions apart.
  assert_eq!(
    0,
    searcher.count(PhraseQuery::from_terms_no_slop(
      "field",
      ["wtf", "happened"]
    )?)?
  );
  // The full expansion remains a contiguous indexed phrase.
  assert_eq!(
    1,
    searcher.count(PhraseQuery::from_terms_no_slop(
      "field",
      ["what", "the", "fudge", "happened"]
    )?)?
  );
  // False positive. The two terms occupy adjacent indexed positions but belong to separate paths.
  assert_eq!(
    1,
    searcher.count(PhraseQuery::from_terms_no_slop("field", ["wtf", "the"])?)?
  );
  searcher.get_index_reader().close()?;
  dir.close()
}

fn random_non_empty_string<R: Rng + ?Sized>(rng: &mut R) -> String {
  loop {
    let s = TestUtil::random_unicode_string(rng);
    let s = s.trim_matches(|c| c <= ' ');
    if !s.is_empty() && !s.contains('\0') {
      return s.to_owned();
    }
  }
}

// Generate additional graph edges downstream of synonym expansion to exercise consumers of its
// output.
#[test]
fn test_random_graph_after() -> Result<()> {
  let mut rng = random();
  let num_iters = at_least_usize(&mut rng, 3);
  for _ in 0..num_iters {
    let mut b = Builder::with_dedup(rng.random())?;
    let num_entries = at_least_usize(&mut rng, 10);
    for _ in 0..num_entries {
      add(
        &mut b,
        &random_non_empty_string(&mut rng),
        &random_non_empty_string(&mut rng),
        rng.random(),
      )?;
    }
    let map = Arc::new(b.build()?);
    let ignore_case = rng.random();
    let do_flatten: bool = rng.random();
    let analyzer = Arc::new(SynonymTestAnalyzer::new(move || {
      let tokenizer = MockTokenizer::with_default_max_token_length(random(), SIMPLE.clone(), true);
      let syns = SynonymGraphFilter::new(tokenizer, map.clone(), ignore_case)?;
      let graph = MockGraphTokenFilter::new(&mut random(), syns);
      let graph = if do_flatten {
        AnalyzerTokenStreams::Custom(Box::new(FlattenGraphFilter::new(graph)))
      } else {
        AnalyzerTokenStreams::Custom(Box::new(graph))
      };
      Ok(TokenStreamComponents::new(graph, None))
    }));
    check_random_data(&mut rng, &analyzer, 100, 20)?;
    Arc::into_inner(analyzer)
      .expect("released analyzer")
      .close()?;
  }
  Ok(())
}

#[test]
fn test_empty_string_input() -> Result<()> {
  let mut rng = random();
  let num_iters = at_least_usize(&mut rng, 10);
  for _ in 0..num_iters {
    let mut b = Builder::with_dedup(rng.random())?;
    let num_entries = at_least_usize(&mut rng, 10);
    for _ in 0..num_entries {
      add(
        &mut b,
        &random_non_empty_string(&mut rng),
        &random_non_empty_string(&mut rng),
        rng.random(),
      )?;
    }

    let ignore_case = rng.random();
    let mut analyzer = get_analyzer(Arc::new(b.build()?), ignore_case);
    let use_char_filter = rng.random();
    check_analysis_consistency1(&mut rng, &analyzer, use_char_filter, "")?;
    analyzer.close()?;
  }
  Ok(())
}

// Vary the rules, matching case and optional flattening. These checks exercise stream consistency
// without a reference expansion.
#[test]
fn test_random2() -> Result<()> {
  let mut rng = random();
  let num_iters = at_least_usize(&mut rng, 3);
  for _ in 0..num_iters {
    let mut b = Builder::with_dedup(rng.random())?;
    let num_entries = at_least_usize(&mut rng, 10);
    for _ in 0..num_entries {
      add(
        &mut b,
        &random_non_empty_string(&mut rng),
        &random_non_empty_string(&mut rng),
        rng.random(),
      )?;
    }

    let ignore_case = rng.random();
    let do_flatten: bool = rng.random();
    let analyzer = Arc::new(if do_flatten {
      get_flatten_analyzer(Arc::new(b.build()?), ignore_case)
    } else {
      get_analyzer(Arc::new(b.build()?), ignore_case)
    });
    check_random_data(&mut rng, &analyzer, 100, 20)?;
    Arc::into_inner(analyzer)
      .expect("released analyzer")
      .close()?;
  }
  Ok(())
}

// Repeat the consistency checks on longer random inputs to exercise the lookahead and output
// buffers.
#[test]
fn test_random_huge() -> Result<()> {
  let mut rng = random();
  let num_iters = at_least_usize(&mut rng, 1);
  for _ in 0..num_iters {
    let mut b = Builder::with_dedup(rng.random())?;
    let num_entries = at_least_usize(&mut rng, 10);
    for _ in 0..num_entries {
      add(
        &mut b,
        &random_non_empty_string(&mut rng),
        &random_non_empty_string(&mut rng),
        rng.random(),
      )?;
    }

    let ignore_case = rng.random();
    let do_flatten: bool = rng.random();
    let analyzer = Arc::new(if do_flatten {
      get_flatten_analyzer(Arc::new(b.build()?), ignore_case)
    } else {
      get_analyzer(Arc::new(b.build()?), ignore_case)
    });
    check_random_data(&mut rng, &analyzer, 100, 1024)?;
    Arc::into_inner(analyzer)
      .expect("released analyzer")
      .close()?;
  }
  Ok(())
}

#[test]
fn test_empty_term() -> Result<()> {
  let mut rng = random();
  let num_iters = at_least_usize(&mut rng, 10);
  for _ in 0..num_iters {
    let mut b = Builder::with_dedup(rng.random())?;
    let num_entries = at_least_usize(&mut rng, 10);
    for _ in 0..num_entries {
      add(
        &mut b,
        &random_non_empty_string(&mut rng),
        &random_non_empty_string(&mut rng),
        rng.random(),
      )?;
    }

    let ignore_case = rng.random();
    let mut analyzer = get_analyzer(Arc::new(b.build()?), ignore_case);
    let use_char_filter = rng.random();
    check_analysis_consistency1(&mut rng, &analyzer, use_char_filter, "")?;
    analyzer.close()?;
  }
  Ok(())
}

// LUCENE-3375. The shared Solr helper also flattens this stream. Reusing it for a longer
// expansion must leave the trailing "pot of gold" intact.
#[test]
fn test_vanishing_terms_no_flatten() -> Result<()> {
  let test_file = concat!("aaa => aaaa1 aaaa2 aaaa3\n", "bbb => bbbb1 bbbb2\n",);
  let mut analyzer = solr_syns_to_analyzer(test_file)?;
  assert_analyzes_to6(
    &mut random(),
    &analyzer,
    "xyzzy bbb pot of gold",
    &["xyzzy", "bbbb1", "bbbb2", "pot", "of", "gold"],
  )?;
  assert_analyzes_to6(
    &mut random(),
    &analyzer,
    "xyzzy aaa pot of gold",
    &["xyzzy", "aaaa1", "aaaa2", "aaaa3", "pot", "of", "gold"],
  )?;
  analyzer.close()
}

// LUCENE-3375. Check the words after both expansions with the same flattening analyzer.
#[test]
fn test_vanishing_terms_with_flatten() -> Result<()> {
  let test_file = concat!("aaa => aaaa1 aaaa2 aaaa3\n", "bbb => bbbb1 bbbb2\n",);
  let mut analyzer = solr_syns_to_analyzer(test_file)?;
  assert_analyzes_to6(
    &mut random(),
    &analyzer,
    "xyzzy bbb pot of gold",
    &["xyzzy", "bbbb1", "bbbb2", "pot", "of", "gold"],
  )?;
  assert_analyzes_to6(
    &mut random(),
    &analyzer,
    "xyzzy aaa pot of gold",
    &["xyzzy", "aaaa1", "aaaa2", "aaaa3", "pot", "of", "gold"],
  )?;
  analyzer.close()
}

// Three identical rules should contribute a single alternative when deduplication is enabled.
#[test]
fn test_builder_dedup() -> Result<()> {
  let mut b = Builder::with_dedup(true)?;
  let keep_orig = false;
  add(&mut b, "a b", "ab", keep_orig)?;
  add(&mut b, "a b", "ab", keep_orig)?;
  add(&mut b, "a b", "ab", keep_orig)?;
  let mut analyzer = get_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to8(&mut random(), &analyzer, "a b", &["ab"], Some(&[1]))?;
  analyzer.close()
}

// With deduplication disabled, identical rules still contribute distinct output tokens.
#[test]
fn test_builder_no_dedup() -> Result<()> {
  let mut b = Builder::with_dedup(false)?;
  let keep_orig = false;
  add(&mut b, "a b", "ab", keep_orig)?;
  add(&mut b, "a b", "ab", keep_orig)?;
  add(&mut b, "a b", "ab", keep_orig)?;
  let mut analyzer = get_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "a b",
    &["ab", "ab", "ab"],
    Some(&[1, 0, 0]),
  )?;
  analyzer.close()
}

// A rule that replaces a word with itself must not feed the replacement back into the matcher.
#[test]
fn test_recursion1() -> Result<()> {
  let mut b = Builder::with_dedup(true)?;
  let keep_orig = false;
  add(&mut b, "zoo", "zoo", keep_orig)?;
  let mut analyzer = get_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "zoo zoo $ zoo",
    &["zoo", "zoo", "$", "zoo"],
    Some(&[1, 1, 1, 1]),
  )?;
  analyzer.close()
}

#[test]
fn test_recursion2() -> Result<()> {
  let mut b = Builder::with_dedup(true)?;
  let keep_orig = false;
  add(&mut b, "zoo", "zoo", keep_orig)?;
  add(&mut b, "zoo", "zoo zoo", keep_orig)?;
  let mut analyzer = get_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "zoo zoo $ zoo",
    &[
      "zoo", "zoo", "zoo", "zoo", "zoo", "zoo", "$", "zoo", "zoo", "zoo",
    ],
    Some(&[1, 0, 1, 1, 0, 1, 1, 1, 0, 1]),
  )?;
  analyzer.close()
}

#[test]
fn test_recursion3() -> Result<()> {
  let mut b = Builder::with_dedup(true)?;
  let keep_orig = true;
  add(&mut b, "zoo zoo", "zoo", keep_orig)?;
  let mut analyzer = get_flatten_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "zoo zoo $ zoo",
    &["zoo", "zoo", "zoo", "$", "zoo"],
    Some(&[1, 0, 1, 1, 1]),
  )?;
  analyzer.close()
}

// Even with rules in both directions, only the original input participates in matching.
#[test]
fn test_recursion4() -> Result<()> {
  let mut b = Builder::with_dedup(true)?;
  let keep_orig = true;
  add(&mut b, "zoo zoo", "zoo", keep_orig)?;
  add(&mut b, "zoo", "zoo zoo", keep_orig)?;
  let mut analyzer = get_flatten_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "zoo zoo $ zoo",
    &["zoo", "zoo", "zoo", "$", "zoo", "zoo", "zoo"],
    Some(&[1, 0, 1, 1, 1, 0, 1]),
  )?;
  analyzer.close()
}

#[test]
fn test_keep_orig() -> Result<()> {
  let mut b = Builder::with_dedup(true)?;
  let keep_orig = true;
  add(&mut b, "a b", "ab", keep_orig)?;
  add(&mut b, "a c", "ac", keep_orig)?;
  add(&mut b, "a", "aa", keep_orig)?;
  add(&mut b, "b", "bb", keep_orig)?;
  add(&mut b, "z x c v", "zxcv", keep_orig)?;
  add(&mut b, "x c", "xc", keep_orig)?;
  let mut analyzer = get_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to8(&mut random(), &analyzer, "$", &["$"], Some(&[1]))?;
  assert_analyzes_to8(&mut random(), &analyzer, "a", &["aa", "a"], Some(&[1, 0]))?;
  assert_analyzes_to8(&mut random(), &analyzer, "a", &["aa", "a"], Some(&[1, 0]))?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "$ a",
    &["$", "aa", "a"],
    Some(&[1, 1, 0]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "a $",
    &["aa", "a", "$"],
    Some(&[1, 0, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "$ a !",
    &["$", "aa", "a", "!"],
    Some(&[1, 1, 0, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "a a",
    &["aa", "a", "aa", "a"],
    Some(&[1, 0, 1, 0]),
  )?;
  assert_analyzes_to8(&mut random(), &analyzer, "b", &["bb", "b"], Some(&[1, 0]))?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "z x c v",
    &["zxcv", "z", "x", "c", "v"],
    Some(&[1, 0, 1, 1, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "z x c $",
    &["z", "xc", "x", "c", "$"],
    Some(&[1, 1, 0, 1, 1]),
  )?;
  analyzer.close()
}

// Explicit mappings omit the input path. Check the types and position lengths of alternatives
// with different word counts.
#[test]
fn test_non_preserving_multiword_synonyms() -> Result<()> {
  let test_file = concat!(
    "aaa => two words\n",
    "bbb => one two, very many multiple words\n",
    "ee ff, gg, h i j k, h i => one\n",
    "cc dd => usa,united states,u s a,united states of america",
  );
  let mut analyzer = solr_syns_to_analyzer(test_file)?;
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "aaa",
    &["two", "words"],
    Some(&[0, 0]),
    Some(&[3, 3]),
    Some(&["SYNONYM", "SYNONYM"]),
    Some(&[1, 1]),
    Some(&[1, 1]),
  )?;
  assert_analyzes_to_positions(
    &analyzer,
    "amazing aaa",
    &["amazing", "two", "words"],
    &["word", "SYNONYM", "SYNONYM"],
    &[1, 1, 1],
    &[1, 1, 1],
  )?;
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "p bbb s",
    &["p", "one", "very", "two", "many", "multiple", "words", "s"],
    Some(&[0, 2, 2, 2, 2, 2, 2, 6]),
    Some(&[1, 5, 5, 5, 5, 5, 5, 7]),
    Some(&[
      "word", "SYNONYM", "SYNONYM", "SYNONYM", "SYNONYM", "SYNONYM", "SYNONYM", "word",
    ]),
    Some(&[1, 1, 0, 1, 0, 1, 1, 1]),
    Some(&[1, 1, 1, 3, 1, 1, 1, 1]),
  )?;
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "p ee ff s",
    &["p", "one", "s"],
    Some(&[0, 2, 8]),
    Some(&[1, 7, 9]),
    Some(&["word", "SYNONYM", "word"]),
    Some(&[1, 1, 1]),
    Some(&[1, 1, 1]),
  )?;
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "p h i j s",
    &["p", "one", "j", "s"],
    Some(&[0, 2, 6, 8]),
    Some(&[1, 5, 7, 9]),
    Some(&["word", "SYNONYM", "word", "word"]),
    Some(&[1, 1, 1, 1]),
    Some(&[1, 1, 1, 1]),
  )?;
  analyzer.close()
}

// Build an analyzer that preserves the distinct output paths for graph assertions.
fn get_analyzer(map: Arc<SynonymMap>, ignore_case: bool) -> GraphAnalyzer {
  GraphAnalyzer {
    stored: AnalyzerStoredValue::new(),
    map,
    ignore_case,
    flatten: false,
    stats: Arc::new(FilterStats::default()),
  }
}
// Append a flattening filter to exercise the position layout used for indexing.
fn get_flatten_analyzer(map: Arc<SynonymMap>, ignore_case: bool) -> GraphAnalyzer {
  GraphAnalyzer {
    flatten: true,
    ..get_analyzer(map, ignore_case)
  }
}

// Translate space-separated test phrases into the internal word separator expected by the map
// builder.
fn add(b: &mut Builder, input: &str, output: &str, keep_orig: bool) -> Result<()> {
  let mut input_chars_ref = String::new();
  Builder::join(
    &input
      .split(' ')
      .filter(|s| !s.is_empty())
      .collect::<Vec<_>>(),
    &mut input_chars_ref,
  );
  let mut output_chars_ref = String::new();
  Builder::join(
    &output
      .split(' ')
      .filter(|s| !s.is_empty())
      .collect::<Vec<_>>(),
    &mut output_chars_ref,
  );
  b.add(&input_chars_ref, &output_chars_ref, keep_orig)
}

// Generate single-character tokens from two consecutive letters. The bias controls how often the
// first letter occurs.
fn random_binary_chars<R: Rng + ?Sized>(
  rng: &mut R,
  min_len: usize,
  max_len: usize,
  bias: f64,
  base: u8,
) -> Vec<char> {
  let len = rng.random_range(min_len..=max_len);
  let mut chars = Vec::with_capacity(len);
  for _ in 0..len {
    let ch = if rng.random::<f64>() < bias {
      base
    } else {
      base + 1
    };
    chars.push(char::from(ch));
  }
  chars
}

fn to_token_string(chars: &[char]) -> String {
  let mut b = String::new();
  for &c in chars {
    if !b.is_empty() {
      b.push(' ');
    }
    b.push(c);
  }
  b
}

struct OneSyn {
  input: Vec<char>,
  out: Vec<char>,
  keep_orig: bool,
}
impl std::fmt::Display for OneSyn {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "{} --> {} (keepOrig={})",
      to_token_string(&self.input),
      to_token_string(&self.out),
      self.keep_orig
    )
  }
}

// Compare the stream graph with a separate matcher over a small vocabulary. Repeated prefixes
// force the filter to choose among competing rule lengths.
#[test]
fn test_random_syns() -> Result<()> {
  let mut rng = random();
  let syn_count = at_least_usize(&mut rng, 10);
  let bias = rng.random();
  let dedup = rng.random();
  let flatten = rng.random();
  let mut b = Builder::with_dedup(dedup)?;
  let mut syns = Vec::new();
  let mut max_syn_length = 0;
  // Use a and b for the input vocabulary and x and y for replacement tokens. Generate the
  // document with the same bias as the rule inputs.
  for _ in 0..syn_count {
    let syn = OneSyn {
      input: random_binary_chars(&mut rng, 1, 5, bias, b'a'),
      out: random_binary_chars(&mut rng, 1, 5, 0.5, b'x'),
      keep_orig: rng.random(),
    };
    max_syn_length = max_syn_length.max(syn.input.len());
    add(
      &mut b,
      &to_token_string(&syn.input),
      &to_token_string(&syn.out),
      syn.keep_orig,
    )?;
    syns.push(syn);
  }
  // Compute a separate limit for the flattening buffer, which also holds generated tokens.
  let mut max_flatten_lookahead = 0;
  if flatten {
    for syn1 in &syns {
      let mut count = syn1.out.len();
      let mut keep_orig = syn1.keep_orig;
      // The reference test revisits the same rule on every inner iteration. Preserve that bound
      // here by adding this output length once per rule.
      for _ in 0..syn_count {
        let syn2 = syn1;
        keep_orig |= syn2.keep_orig;
        if syn1.input == syn2.input {
          count += syn2.out.len();
        }
      }
      if keep_orig {
        count += syn1.input.len();
      }
      max_flatten_lookahead = max_flatten_lookahead.max(count);
    }
  }
  let mut a = if flatten {
    get_flatten_analyzer(Arc::new(b.build()?), true)
  } else {
    get_analyzer(Arc::new(b.build()?), true)
  };
  let iters = at_least_usize(&mut rng, 1);
  for _ in 0..iters {
    let doc = to_token_string(&random_binary_chars(&mut rng, 50, 100, bias, b'a'));
    // Run both implementations on the same document and compare their accepted paths, independent
    // of state numbering.
    let expected = slow_syn_filter(&doc, &syns, flatten)?;
    let actual = to_automaton(&mut *a.token_stream_from_text("field", doc.as_str().into())?)?;
    let max_lookahead_used = a.stats.max_lookahead_used.load(Ordering::Relaxed);
    assert!(
      max_lookahead_used <= max_syn_length,
      "maxLookaheadUsed={max_lookahead_used} maxSynLength={max_syn_length}"
    );
    if flatten {
      let max_used = a.stats.max_flatten_lookahead.load(Ordering::Relaxed);
      assert!(
        max_used <= max_flatten_lookahead,
        "flatten maxLookaheadUsed={max_used} maxFlattenLookahead={max_flatten_lookahead}"
      );
    }
    let use_char_filter = rng.random();
    check_analysis_consistency1(&mut rng, &a, use_char_filter, &doc)?;
    // Shared prefixes can yield nondeterministic automata. If either determinization exceeds the
    // work limit, compare sampled paths in both directions for this document.
    let actual = match Operations::determinize(&actual, 50000) {
      Ok(dfa) => dfa,
      Err(e) if matches!(e.kind(), LuceneErrorKind::TooComplexToDeterminize(_)) => {
        assert!(approx_equals(&actual, &expected)?);
        continue;
      },
      Err(e) => return Err(e),
    };
    let expected = match Operations::determinize(&expected, 50000) {
      Ok(dfa) => dfa,
      Err(e) if matches!(e.kind(), LuceneErrorKind::TooComplexToDeterminize(_)) => {
        assert!(approx_equals(&actual, &expected)?);
        continue;
      },
      Err(e) => return Err(e),
    };
    // When both automata fit the limit, also check exact language equality.
    assert!(approx_equals(&actual, &expected)?);
    assert!(AutomatonTestUtil::same_language(&actual, &expected)?);
  }
  a.close()
}
// Keep the two subset checks separate so a failure identifies which direction lost a path.
fn approx_equals(actual: &Automaton, expected: &Automaton) -> Result<bool> {
  let b1 = approx_subset_of(actual, expected)?;
  let b2 = approx_subset_of(expected, actual)?;
  Ok(b1 && b2)
}
// Sample 2,000 accepted strings from the first automaton and require the second to accept each
// one.
fn approx_subset_of(a1: &Automaton, a2: &Automaton) -> Result<bool> {
  let ras = RandomAcceptedStrings::new(a1)?;
  let mut rng = random();
  for _ in 0..2000 {
    let ints = ras.get_random_accepted_string(&mut rng)?;
    let length = ints.len();
    let path = IntsRef::from_slice(ints, 0, length);
    assert!(accepts(a2, &path)?, "a2 does not accept {:?}", path.ints);
  }
  Ok(true)
}
// Track every reachable state for each input label so the check also works before
// determinization.
fn accepts(a: &Automaton, path: &IntsRef<Vec<i32>>) -> Result<bool> {
  let mut states = HashSet::from([0]);
  let mut t = Transition::default();
  let mut next_states = HashSet::new();
  for &digit in &path.ints[path.offset..path.offset + path.length] {
    next_states.clear();
    for &state in &states {
      let count = a.init_transition(state, &mut t);
      for _ in 0..count {
        a.get_next_transition(&mut t)?;
        if digit >= t.min && digit <= t.max {
          next_states.insert(t.dest);
        }
      }
    }
    std::mem::swap(&mut states, &mut next_states);
    if states.is_empty() {
      return Ok(false);
    }
  }
  Ok(states.into_iter().any(|state| a.is_accept(state)))
}
// Construct a reference graph by testing each rule directly at each unconsumed input position.
// Each test token is a single ASCII letter.
fn slow_syn_filter(doc: &str, syns: &[OneSyn], flatten: bool) -> Result<Automaton> {
  let tokens = doc.split(' ').filter(|s| !s.is_empty()).collect::<Vec<_>>();
  let mut i = 0;
  let mut a = AutomatonBuilder::new();
  let mut last_state = a.create_state();
  while i < tokens.len() {
    assert_eq!(tokens[i].len(), 1);
    let mut matches: Vec<&OneSyn> = Vec::new();
    for syn in syns {
      if i + syn.input.len() <= tokens.len() {
        let mut matched = true;
        for (j, &ch) in syn.input.iter().enumerate() {
          if char::from(tokens[i + j].as_bytes()[0]) != ch {
            matched = false;
            break;
          }
        }
        if matched {
          // Keep all rules tied for the longest match. A longer match invalidates every shorter
          // one already collected here.
          if let Some(first) = matches.first() {
            if syn.input.len() < first.input.len() {
              continue;
            } else if syn.input.len() > first.input.len() {
              matches.clear();
            }
          }
          matches.push(syn);
        }
      }
    }
    let next_state = a.create_state();
    if !matches.is_empty() {
      // Preserve one original path if any of the winning rules requests it.
      let mut keep_orig = false;
      for syn in &matches {
        keep_orig |= syn.keep_orig;
      }
      // When flattening, share intermediate states at the same depth across alternatives for this
      // match only.
      let mut flat_states = flatten.then(Vec::new);
      if keep_orig {
        add_side_path(
          &mut a,
          last_state,
          next_state,
          &matches[0].input,
          flat_states.as_mut(),
        )?;
      }
      for syn in &matches {
        add_side_path(
          &mut a,
          last_state,
          next_state,
          &syn.out,
          flat_states.as_mut(),
        )?;
      }
      // Every winning rule consumes the same prefix, regardless of its output length.
      i += matches[0].input.len();
    } else {
      a.add_transition_label(last_state, next_state, i32::from(tokens[i].as_bytes()[0]))?;
      i += 1;
    }
    last_state = next_state;
  }
  a.set_accept(last_state, true);
  topo_sort(&a.finish()?)
}
// Connect a sequence of labels between the common start and end. Unflattened paths get private
// intermediate states.
fn add_side_path(
  a: &mut AutomatonBuilder,
  start_state: i32,
  end_state: i32,
  tokens: &[char],
  mut flat_states: Option<&mut Vec<i32>>,
) -> Result<()> {
  let mut last_state = start_state;
  for (i, &token) in tokens.iter().enumerate() {
    let next_state = if i == tokens.len() - 1 {
      end_state
    } else if let Some(&state) = flat_states.as_ref().and_then(|v| v.get(i)) {
      state
    } else {
      let next_state = a.create_state();
      if let Some(states) = &mut flat_states {
        debug_assert_eq!(i, states.len());
        states.push(next_state);
      }
      next_state
    };
    a.add_transition_label(last_state, next_state, token as i32)?;
    last_state = next_state;
  }
  Ok(())
}
// Read the single-character tokens as labeled edges. Increments identify the source and each
// position length determines the destination.
fn to_automaton<T: TokenStream>(ts: &mut T) -> Result<Automaton> {
  ts.reset()?;
  let mut a = Automaton::new();
  let mut src_node = -1;
  let mut dest_node = -1;
  let mut state = a.create_state()?;
  while ts.increment_token()? {
    let att = ts.get_attribute_source();
    debug_assert_eq!(att.length()?, 1);
    let c = att.buffer()?[0];
    let pos_inc = att.get_position_increment()?;
    if pos_inc != 0 {
      src_node += pos_inc;
      while state < src_node {
        state = a.create_state()?;
      }
    }
    dest_node = src_node + att.get_position_length()?;
    while state < dest_node {
      state = a.create_state()?;
    }
    a.add_transition_label(src_node, dest_node, c as i32)?;
  }
  ts.end()?;
  ts.close()?;
  a.finish_state()?;
  a.set_accept(dest_node, true);
  Ok(a)
}
// Renumber states in topological order, preserving accepting states and every transition range.
fn topo_sort(input: &Automaton) -> Result<Automaton> {
  let new_to_old = Operations::topo_sort_states(input)?;
  let mut old_to_new = vec![0; new_to_old.len()];
  let mut a = AutomatonBuilder::new();
  for (i, &old) in new_to_old.iter().enumerate() {
    a.create_state();
    old_to_new[old as usize] = i as i32;
    if input.is_accept(old) {
      a.set_accept(i as i32, true);
    }
  }
  // The first pass established both mappings. Translate every destination through the inverse
  // map.
  let mut t = Transition::default();
  for (i, &old) in new_to_old.iter().enumerate() {
    let count = input.init_transition(old, &mut t);
    for _ in 0..count {
      input.get_next_transition(&mut t)?;
      a.add_transition(i as i32, old_to_new[t.dest as usize], t.min, t.max)?;
    }
  }
  a.finish()
}

// Check token types and position lengths for equivalent phrases ranging from one to four words
// after flattening.
#[test]
fn test_position_length_and_type() -> Result<()> {
  let test_file = concat!(
    "spider man, spiderman\n",
    "usa,united states,u s a,united states of america",
  );
  let mut analyzer = MockAnalyzer::new(&mut random());
  let mut parser = SolrSynonymParser::new(true, true, &analyzer)?;
  parser.parse(test_file.as_bytes())?;
  let map = Arc::new(parser.build()?);
  analyzer.close()?;
  let mut analyzer = get_flatten_analyzer(map.clone(), true);
  // Inspect the encoded entry for "usa" before tokenization. It should have three replacements,
  // with four words in the last phrase.
  let mut scratch = IntsRefBuilder::<Vec<i32>>::new();
  Util::to_utf32("usa", &mut scratch)?;
  let bytes = Util::get_from_ints(map.fst.as_deref().expect("nonempty map"), scratch.get())?
    .flatten()
    .expect("usa output");
  let mut bytes_reader =
    ByteArrayDataInput::with_range(bytes.bytes.as_slice(), bytes.offset, bytes.length);
  let code = bytes_reader.read_vint()? as u32;
  let count = code >> 1;
  let synonyms_idxs = (0..count)
    .map(|_| bytes_reader.read_vint())
    .collect::<Result<Vec<_>>>()?;
  let scratch_bytes = map.word(synonyms_idxs[2])?;
  let mut synonym_length = 1;
  for b in scratch_bytes.bytes() {
    if b == WORD_SEPARATOR as u8 {
      synonym_length += 1;
    }
  }
  assert_eq!(count, 3);
  assert_eq!(synonym_length, 4);
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "spider man",
    &["spiderman", "spider", "man"],
    Some(&[0, 0, 7]),
    Some(&[10, 6, 10]),
    Some(&["SYNONYM", "word", "word"]),
    Some(&[1, 0, 1]),
    Some(&[2, 1, 1]),
  )?;
  assert_analyzes_to_positions(
    &analyzer,
    "amazing spider man",
    &["amazing", "spiderman", "spider", "man"],
    &["word", "SYNONYM", "word", "word"],
    &[1, 1, 0, 1],
    &[1, 2, 1, 1],
  )?;
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "the united states of america is wealthy",
    &[
      "the", "usa", "united", "u", "united", "states", "s", "states", "a", "of", "america", "is",
      "wealthy",
    ],
    Some(&[0, 4, 4, 4, 4, 11, 11, 11, 18, 18, 21, 29, 32]),
    Some(&[3, 28, 10, 10, 10, 28, 17, 17, 28, 20, 28, 31, 39]),
    Some(&[
      "word", "SYNONYM", "SYNONYM", "SYNONYM", "word", "SYNONYM", "SYNONYM", "word", "SYNONYM",
      "word", "word", "word", "word",
    ]),
    Some(&[1, 1, 0, 0, 0, 1, 0, 0, 1, 0, 1, 1, 1]),
    Some(&[1, 4, 1, 1, 1, 3, 1, 1, 2, 1, 1, 1, 1]),
  )?;
  assert_analyzes_to_positions(
    &analyzer,
    "spiderman",
    &["spider", "spiderman", "man"],
    &["SYNONYM", "word", "SYNONYM"],
    &[1, 0, 1],
    &[1, 2, 1],
  )?;
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "spiderman enemies",
    &["spider", "spiderman", "man", "enemies"],
    Some(&[0, 0, 0, 10]),
    Some(&[9, 9, 9, 17]),
    Some(&["SYNONYM", "word", "SYNONYM", "word"]),
    Some(&[1, 0, 1, 1]),
    Some(&[1, 2, 1, 1]),
  )?;
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "the usa is wealthy",
    &[
      "the", "united", "u", "united", "usa", "states", "s", "states", "a", "of", "america", "is",
      "wealthy",
    ],
    Some(&[0, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 8, 11]),
    Some(&[3, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 10, 18]),
    Some(&[
      "word", "SYNONYM", "SYNONYM", "SYNONYM", "word", "SYNONYM", "SYNONYM", "SYNONYM", "SYNONYM",
      "SYNONYM", "SYNONYM", "word", "word",
    ]),
    Some(&[1, 1, 0, 0, 0, 1, 0, 0, 1, 0, 1, 1, 1]),
    Some(&[1, 1, 1, 1, 4, 3, 1, 1, 2, 1, 1, 1, 1]),
  )?;
  // The first four strings follow the original alternatives. Flattening also admits mixed paths
  // such as "u states" that cross from one expansion to another.
  assert_graph_strings(
    &analyzer,
    "the usa is wealthy",
    &[
      "the usa is wealthy",
      "the united states is wealthy",
      "the u s a is wealthy",
      "the united states of america is wealthy",
      "the u states is wealthy",
      "the u states a is wealthy",
      "the u s of america is wealthy",
      "the u states of america is wealthy",
      "the united s a is wealthy",
      "the united states a is wealthy",
      "the united s of america is wealthy",
    ],
  )?;
  assert_analyzes_to4(
    &mut random(),
    &analyzer,
    "the united states is wealthy",
    &[
      "the", "usa", "u", "united", "united", "s", "states", "states", "a", "of", "america", "is",
      "wealthy",
    ],
    Some(&[0, 4, 4, 4, 4, 11, 11, 11, 11, 11, 11, 18, 21]),
    Some(&[3, 17, 10, 10, 10, 17, 17, 17, 17, 17, 17, 20, 28]),
    Some(&[
      "word", "SYNONYM", "SYNONYM", "SYNONYM", "word", "SYNONYM", "SYNONYM", "word", "SYNONYM",
      "SYNONYM", "SYNONYM", "word", "word",
    ]),
    Some(&[1, 1, 0, 0, 0, 1, 0, 0, 1, 0, 1, 1, 1]),
    Some(&[1, 4, 1, 1, 1, 1, 1, 3, 2, 1, 1, 1, 1]),
    false,
  )?;
  assert_analyzes_to2(
    &mut random(),
    &analyzer,
    "the united states of balance",
    &[
      "the", "usa", "u", "united", "united", "s", "states", "states", "a", "of", "america", "of",
      "balance",
    ],
    Some(&[0, 4, 4, 4, 4, 11, 11, 11, 11, 11, 11, 18, 21]),
    Some(&[3, 17, 10, 10, 10, 17, 17, 17, 17, 17, 17, 20, 28]),
    Some(&[
      "word", "SYNONYM", "SYNONYM", "SYNONYM", "word", "SYNONYM", "SYNONYM", "word", "SYNONYM",
      "SYNONYM", "SYNONYM", "word", "word",
    ]),
    Some(&[1, 1, 0, 0, 0, 1, 0, 0, 1, 0, 1, 1, 1]),
    Some(&[1, 4, 1, 1, 1, 1, 1, 3, 2, 1, 1, 1, 1]),
  )?;
  analyzer.close()
}

// The abbreviation spans the full input phrase while each original word retains its own offsets.
#[test]
fn test_multiword_offsets() -> Result<()> {
  let mut b = Builder::with_dedup(true)?;
  let keep_orig = true;
  add(&mut b, "national hockey league", "nhl", keep_orig)?;
  let mut analyzer = get_flatten_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to10(
    &mut random(),
    &analyzer,
    "national hockey league",
    &["nhl", "national", "hockey", "league"],
    Some(&[0, 0, 9, 16]),
    Some(&[22, 8, 15, 22]),
    Some(&[1, 0, 1, 1]),
  )?;
  analyzer.close()
}

#[test]
fn test_include_orig() -> Result<()> {
  let mut b = Builder::with_dedup(true)?;
  let keep_orig = true;
  add(&mut b, "a b", "ab", keep_orig)?;
  add(&mut b, "a c", "ac", keep_orig)?;
  add(&mut b, "a", "aa", keep_orig)?;
  add(&mut b, "b", "bb", keep_orig)?;
  add(&mut b, "z x c v", "zxcv", keep_orig)?;
  add(&mut b, "x c", "xc", keep_orig)?;
  let mut analyzer = get_flatten_analyzer(Arc::new(b.build()?), true);
  assert_analyzes_to8(&mut random(), &analyzer, "$", &["$"], Some(&[1]))?;
  assert_analyzes_to8(&mut random(), &analyzer, "a", &["aa", "a"], Some(&[1, 0]))?;
  assert_analyzes_to8(&mut random(), &analyzer, "a", &["aa", "a"], Some(&[1, 0]))?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "$ a",
    &["$", "aa", "a"],
    Some(&[1, 1, 0]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "a $",
    &["aa", "a", "$"],
    Some(&[1, 0, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "$ a !",
    &["$", "aa", "a", "!"],
    Some(&[1, 1, 0, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "a a",
    &["aa", "a", "aa", "a"],
    Some(&[1, 0, 1, 0]),
  )?;
  assert_analyzes_to8(&mut random(), &analyzer, "b", &["bb", "b"], Some(&[1, 0]))?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "z x c v",
    &["zxcv", "z", "x", "c", "v"],
    Some(&[1, 0, 1, 1, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "z x c $",
    &["z", "xc", "x", "c", "$"],
    Some(&[1, 1, 0, 1, 1]),
  )?;
  analyzer.close()
}

// Lowercase the map key before construction. Case-insensitive lookup must retain the original
// input spelling alongside the synonym.
#[test]
fn test_upper_case() -> Result<()> {
  assert_mapping("word", "synonym")?;
  assert_mapping(&"word".to_uppercase(), "synonym")
}

fn assert_mapping(input_string: &str, output_string: &str) -> Result<()> {
  let mut builder = Builder::with_dedup(false)?;
  let mut input = String::new();
  // Only the lookup key is lowercased. Keep the replacement spelling unchanged.
  Builder::join(
    &input_string.to_lowercase().split(' ').collect::<Vec<_>>(),
    &mut input,
  );
  let mut output = String::new();
  Builder::join(&output_string.split(' ').collect::<Vec<_>>(), &mut output);
  builder.add(&input, &output, true)?;
  let synonym_map = Arc::new(builder.build()?);
  let analyzer = SynonymTestAnalyzer::new(move || {
    let tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    let stream = SynonymGraphFilter::new(tokenizer, synonym_map.clone(), true)?;
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(stream)),
      None,
    ))
  });
  let mut token_stream = analyzer.token_stream_from_text("field", input_string.into())?;
  assert_token_stream_contents12(&mut *token_stream, &[output_string, input_string])
}
