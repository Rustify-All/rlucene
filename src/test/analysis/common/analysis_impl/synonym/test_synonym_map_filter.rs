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
use super::{SynonymTestAnalyzer, synonym_analyzer};
use crate::analysis::common::analysis_impl::core::keyword_tokenizer::KeywordTokenizer;
use crate::analysis::common::analysis_impl::synonym::{
  solr_synonym_parser::SolrSynonymParser,
  synonym_filter::SynonymFilter,
  synonym_map::{Builder, Parser, SynonymMap},
};
use crate::core::analysis::analyzer::TokenStreamComponents;
use crate::core::analysis::token_stream::{AnalyzerTokenStreams, TokenStream};
use crate::core::index::index_writer::MAX_TERM_LENGTH;
use crate::core::util::attribute_source::AttributeSource;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_analyzes_to4, assert_analyzes_to6, assert_analyzes_to8, assert_analyzes_to10,
  check_analysis_consistency1, check_one_term, check_random_data,
};
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::analysis::mock_graph_token_filter::MockGraphTokenFilter;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, SIMPLE, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::{at_least_usize, random};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::{Rng, RngExt};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestSynonymMapFilter;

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

fn verify<T: TokenStream>(
  tokens_out: &mut SynonymFilter<T, SynonymMap>,
  input: &str,
  output: &str,
) -> Result<()> {
  tokens_out.set_reader(input.into())?;
  tokens_out.reset()?;
  let expected = output.trim_end_matches(' ').split(' ').collect::<Vec<_>>();
  let mut expected_upto = 0;
  while tokens_out.increment_token()? {
    assert!(expected_upto < expected.len());
    let start_offset = tokens_out.get_attribute_source().start_offset()?;
    let end_offset = tokens_out.get_attribute_source().end_offset()?;
    let expected_at_pos = expected[expected_upto].split('/');
    expected_upto += 1;
    for (at_pos, token) in expected_at_pos.enumerate() {
      if at_pos > 0 {
        assert!(tokens_out.increment_token()?);
      }
      let (expected_token, expected_end_offset, expected_pos_len) =
        if let Some((term, offset)) = token.split_once(':') {
          if let Some((end, len)) = offset.split_once('_') {
            (
              term,
              end.parse::<i32>().expect("end offset"),
              len.parse::<i32>().expect("position length"),
            )
          } else {
            (term, offset.parse::<i32>().expect("end offset"), 1)
          }
        } else {
          (token, end_offset, 1)
        };
      let att = tokens_out.get_attribute_source();
      let length = att.length()?;
      let buf = att.buffer()?;
      assert_eq!(expected_token, buf[..length].iter().collect::<String>());
      assert_eq!(i32::from(at_pos == 0), att.get_position_increment()?);
      assert_eq!(start_offset, att.start_offset()?);
      assert_eq!(expected_end_offset, att.end_offset()?);
      assert_eq!(expected_pos_len, att.get_position_length()?);
    }
  }
  tokens_out.end()?;
  tokens_out.close()?;
  assert_eq!(expected_upto, expected.len());
  Ok(())
}
#[test]
fn test_dont_keep_orig() -> Result<()> {
  let mut b = Builder::with_dedup(true)?;
  add(&mut b, "a b", "foo", false)?;
  let mut analyzer = synonym_analyzer(b.build()?, SIMPLE.clone(), true, false);
  assert_analyzes_to4(
    &mut random(),
    &analyzer,
    "a b c",
    &["foo", "c"],
    Some(&[0, 4]),
    Some(&[3, 5]),
    None,
    Some(&[1, 1]),
    Some(&[1, 1]),
    true,
  )?;
  check_analysis_consistency1(&mut random(), &analyzer, false, "a b c")?;
  analyzer.close()
}

#[test]
fn test_do_keep_orig() -> Result<()> {
  let mut b = Builder::with_dedup(true)?;
  add(&mut b, "a b", "foo", true)?;
  let mut analyzer = synonym_analyzer(b.build()?, SIMPLE.clone(), true, false);
  assert_analyzes_to4(
    &mut random(),
    &analyzer,
    "a b c",
    &["a", "foo", "b", "c"],
    Some(&[0, 0, 2, 4]),
    Some(&[1, 3, 3, 5]),
    None,
    Some(&[1, 0, 1, 1]),
    Some(&[1, 2, 1, 1]),
    true,
  )?;
  check_analysis_consistency1(&mut random(), &analyzer, false, "a b c")?;
  analyzer.close()
}

#[test]
fn test_basic() -> Result<()> {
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
  let mut tokens_in =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), true);
  tokens_in.set_reader("a".into())?;
  tokens_in.reset()?;
  assert!(tokens_in.increment_token()?);
  assert!(!tokens_in.increment_token()?);
  tokens_in.end()?;
  tokens_in.close()?;
  let mut tokens_out = SynonymFilter::new(tokens_in, b.build()?, true)?;
  verify(&mut tokens_out, "a b c", "a/bar b/fee c")?;
  verify(
    &mut tokens_out,
    "x a b c d",
    "x a/bar b/fee c/dog d/harness holder extras",
  )?;
  verify(&mut tokens_out, "a b a", "a/bar b/fee a/foo")?;
  verify(
    &mut tokens_out,
    "c d c d",
    "c/dog d/harness c/holder/dog d/extras/harness holder extras",
  )?;
  verify(&mut tokens_out, "e f", "foo/baz bar/bee")?;
  verify(&mut tokens_out, "g i j k g", "g i/feep:7_3 j k g")?;
  verify(&mut tokens_out, "a m c e x", "a/foo dog barks loudly x")?;
  verify(
    &mut tokens_out,
    "c d m c e x",
    "c/dog d/harness holder/dog extras/barks loudly x",
  )?;
  assert!(tokens_out.get_capture_count() > 0);
  verify(&mut tokens_out, "p q r s t", "p q r s t")?;
  assert_eq!(0, tokens_out.get_capture_count());
  verify(&mut tokens_out, "p q z y t", "p q boo y/bee t")?;
  assert_eq!(0, tokens_out.get_capture_count());
  Ok(())
}
fn get_random_string<R: Rng + ?Sized>(
  rng: &mut R,
  start: u8,
  alphabet_size: u8,
  length: usize,
) -> String {
  assert!(alphabet_size <= 26);
  let mut s = String::with_capacity(2 * length);
  for _ in 0..length {
    s.push(char::from(start + rng.random_range(0..alphabet_size)));
    s.push(' ');
  }
  s
}
struct OneSyn {
  input: String,
  out: Vec<String>,
  keep_orig: bool,
}
fn slow_syn_matcher(doc: &str, syns: &[OneSyn], max_output_length: usize) -> String {
  assert!(doc.len().is_multiple_of(2));
  let num_inputs = doc.len() / 2;
  let mut keep_origs = vec![false; num_inputs];
  let mut has_match = vec![false; num_inputs];
  let mut outputs = vec![String::new(); num_inputs + max_output_length];
  let mut matches: Vec<Option<&OneSyn>> = vec![None; num_inputs];
  for syn in syns {
    let mut from = 0;
    while let Some(delta) = doc[from..].find(&syn.input) {
      let idx = from + delta;
      from = idx + 1;
      assert!(idx.is_multiple_of(2));
      let match_idx = idx / 2;
      assert_eq!(syn.input.len() % 2, 1);
      if let Some(prev) = matches[match_idx] {
        if syn.input.len() > prev.input.len() {
          matches[match_idx] = Some(syn);
        } else {
          assert!(syn.input.len() < prev.input.len());
        }
      } else {
        matches[match_idx] = Some(syn);
      }
    }
  }
  for input_idx in 0..num_inputs {
    if let Some(syn) = matches[input_idx] {
      let syn_in_length = syn.input.len().div_ceil(2);
      matches[input_idx + 1..num_inputs.min(input_idx + syn_in_length)].fill(None);
    }
  }
  for (input_idx, syn) in matches.iter().enumerate() {
    let Some(syn) = syn else {
      continue;
    };
    for idx in 0..syn.input.len().div_ceil(2) {
      has_match[input_idx + idx] = true;
      keep_origs[input_idx + idx] |= syn.keep_orig;
    }
    for syn_out in &syn.out {
      let syn_outputs = syn_out.split(' ').collect::<Vec<_>>();
      assert_eq!(syn_outputs.len(), syn_out.len().div_ceil(2));
      for (syn_upto, term) in syn_outputs.iter().enumerate() {
        let match_idx = input_idx + syn_upto;
        let output = &mut outputs[match_idx];
        if !output.is_empty() {
          output.push('/');
        }
        output.push_str(term);
        if match_idx < num_inputs {
          let (end_offset, pos_len) = if syn_outputs.len() == 1 {
            (
              input_idx * 2 + syn.input.len(),
              if syn.keep_orig {
                syn.input.len().div_ceil(2)
              } else {
                1
              },
            )
          } else {
            (match_idx * 2 + 1, 1)
          };
          write!(output, ":{end_offset}_{pos_len}").expect("writing to String");
        }
      }
    }
  }
  let mut sb = String::new();
  let input_tokens = doc.split_terminator(' ').collect::<Vec<_>>();
  let limit = input_tokens.len() + max_output_length;
  for input_idx in 0..limit {
    let mut pos_has_output = false;
    if input_idx >= num_inputs && outputs[input_idx].is_empty() {
      break;
    }
    if input_idx < num_inputs && (!has_match[input_idx] || keep_origs[input_idx]) {
      assert!(!input_tokens[input_idx].is_empty());
      sb.push_str(input_tokens[input_idx]);
      pos_has_output = true;
    }
    if !outputs[input_idx].is_empty() {
      if pos_has_output {
        sb.push('/');
      }
      sb.push_str(&outputs[input_idx]);
    } else if !pos_has_output {
      continue;
    }
    if input_idx < limit - 1 {
      sb.push(' ');
    }
  }
  sb
}

#[test]
fn test_random() -> Result<()> {
  let mut rng = random();
  let alphabet_size = rng.random_range(2..=7);
  let doc_len = at_least_usize(&mut rng, 3000);
  let document = get_random_string(&mut rng, b'a', alphabet_size, doc_len);
  let num_syn = at_least_usize(&mut rng, 5);
  let mut syn_map = HashMap::new();
  let mut syns = Vec::new();
  let dedup = rng.random();
  let mut b = Builder::with_dedup(dedup)?;
  for _ in 0..num_syn {
    let len = rng.random_range(1..=5);
    let syn_in = get_random_string(&mut rng, b'a', alphabet_size, len);
    let syn_in = syn_in.trim();
    let idx = *syn_map.entry(syn_in.to_owned()).or_insert_with(|| {
      syns.push(OneSyn {
        input: syn_in.to_owned(),
        out: Vec::new(),
        keep_orig: rng.random(),
      });
      syns.len() - 1
    });
    let s = &mut syns[idx];
    let len = rng.random_range(1..=5);
    let syn_out = get_random_string(&mut rng, b'0', 10, len);
    let syn_out = syn_out.trim();
    s.out.push(syn_out.to_owned());
    add(&mut b, syn_in, syn_out, s.keep_orig)?;
  }
  let mut tokens_in =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), true);
  tokens_in.set_reader("a".into())?;
  tokens_in.reset()?;
  assert!(tokens_in.increment_token()?);
  assert!(!tokens_in.increment_token()?);
  tokens_in.end()?;
  tokens_in.close()?;
  let mut tokens_out = SynonymFilter::new(tokens_in, b.build()?, true)?;

  if dedup {
    prune_dups(&mut syns);
  }
  let expected = slow_syn_matcher(&document, &syns, 5);
  verify(&mut tokens_out, &document, &expected)
}
fn prune_dups(syns: &mut [OneSyn]) {
  let mut seen = HashSet::new();
  for syn in syns {
    syn.out.retain(|out| seen.insert(out.clone()));
    seen.clear();
  }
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
    let map = b.build()?;
    let ignore_case = rng.random();
    let analyzer = Arc::new(synonym_analyzer(map, SIMPLE.clone(), true, ignore_case));
    check_random_data(&mut rng, &analyzer, 100, 20)?;
    Arc::into_inner(analyzer)
      .expect("released analyzer")
      .close()?;
  }
  Ok(())
}

#[test]
fn test_random2_graph_after() -> Result<()> {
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
    let analyzer = Arc::new(SynonymTestAnalyzer::new(move || {
      let tokenizer = MockTokenizer::with_default_max_token_length(random(), SIMPLE.clone(), true);
      let syns = SynonymFilter::new(tokenizer, Arc::clone(&map), ignore_case)?;
      let graph = MockGraphTokenFilter::new(&mut random(), syns);
      Ok(TokenStreamComponents::new(
        AnalyzerTokenStreams::Custom(Box::new(graph)),
        None,
      ))
    }));
    check_random_data(&mut rng, &analyzer, 100, 20)?;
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
    let map = Arc::new(b.build()?);
    let ignore_case = rng.random();
    let mut analyzer = SynonymTestAnalyzer::new(move || {
      let tokenizer = KeywordTokenizer::new()?;
      let syns = SynonymFilter::new(tokenizer, Arc::clone(&map), ignore_case)?;

      Ok(TokenStreamComponents::new(
        AnalyzerTokenStreams::Custom(Box::new(syns)),
        None,
      ))
    });
    let use_char_filter = rng.random();
    check_analysis_consistency1(&mut rng, &analyzer, use_char_filter, "")?;
    analyzer.close()?;
  }
  Ok(())
}

#[test]
fn test_random_huge() -> Result<()> {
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
    let analyzer = Arc::new(SynonymTestAnalyzer::new(move || {
      let tokenizer =
        MockTokenizer::with_automaton(random(), SIMPLE.clone(), true, MAX_TERM_LENGTH / 2);
      let syns = SynonymFilter::new(tokenizer, Arc::clone(&map), ignore_case)?;

      Ok(TokenStreamComponents::new(
        AnalyzerTokenStreams::Custom(Box::new(syns)),
        None,
      ))
    }));
    check_random_data(&mut rng, &analyzer, 100, 1024)?;
    Arc::into_inner(analyzer)
      .expect("released analyzer")
      .close()?;
  }
  Ok(())
}

#[test]
fn test_vanishing_terms() -> Result<()> {
  let test_file = concat!("aaa => aaaa1 aaaa2 aaaa3\n", "bbb => bbbb1 bbbb2\n",);
  let mut analyzer = MockAnalyzer::new(&mut random());
  let mut parser = SolrSynonymParser::new(true, true, &analyzer)?;
  parser.parse(test_file.as_bytes())?;
  let map = parser.build()?;
  analyzer.close()?;
  let mut analyzer = synonym_analyzer(map, WHITESPACE.clone(), true, true);
  assert_analyzes_to6(
    &mut random(),
    &analyzer,
    "xyzzy bbb pot of gold",
    &["xyzzy", "bbbb1", "pot", "bbbb2", "of", "gold"],
  )?;
  assert_analyzes_to6(
    &mut random(),
    &analyzer,
    "xyzzy aaa pot of gold",
    &["xyzzy", "aaaa1", "pot", "aaaa2", "of", "aaaa3", "gold"],
  )?;
  analyzer.close()
}

#[test]
fn test_basic2() -> Result<()> {
  let mut b = Builder::with_dedup(true)?;
  let keep_orig = false;
  add(&mut b, "aaa", "aaaa1 aaaa2 aaaa3", keep_orig)?;
  add(&mut b, "bbb", "bbbb1 bbbb2", keep_orig)?;
  let mut tokens_in =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), true);
  tokens_in.set_reader("a".into())?;
  tokens_in.reset()?;
  assert!(tokens_in.increment_token()?);
  assert!(!tokens_in.increment_token()?);
  tokens_in.end()?;
  tokens_in.close()?;
  let mut tokens_out = SynonymFilter::new(tokens_in, b.build()?, true)?;
  if keep_orig {
    verify(
      &mut tokens_out,
      "xyzzy bbb pot of gold",
      "xyzzy bbb/bbbb1 pot/bbbb2 of gold",
    )?;
    verify(
      &mut tokens_out,
      "xyzzy aaa pot of gold",
      "xyzzy aaa/aaaa1 pot/aaaa2 of/aaaa3 gold",
    )?;
  } else {
    verify(
      &mut tokens_out,
      "xyzzy bbb pot of gold",
      "xyzzy bbbb1 pot/bbbb2 of gold",
    )?;
    verify(
      &mut tokens_out,
      "xyzzy aaa pot of gold",
      "xyzzy aaaa1 pot/aaaa2 of/aaaa3 gold",
    )?;
  }
  Ok(())
}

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
  let mut analyzer = synonym_analyzer(b.build()?, WHITESPACE.clone(), false, true);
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
fn test_repeats_off() -> Result<()> {
  let mut b = Builder::with_dedup(true)?;
  let keep_orig = false;
  add(&mut b, "a b", "ab", keep_orig)?;
  add(&mut b, "a b", "ab", keep_orig)?;
  add(&mut b, "a b", "ab", keep_orig)?;
  let mut analyzer = synonym_analyzer(b.build()?, WHITESPACE.clone(), false, true);
  assert_analyzes_to8(&mut random(), &analyzer, "a b", &["ab"], Some(&[1]))?;
  analyzer.close()
}

#[test]
fn test_repeats_on() -> Result<()> {
  let mut b = Builder::with_dedup(false)?;
  let keep_orig = false;
  add(&mut b, "a b", "ab", keep_orig)?;
  add(&mut b, "a b", "ab", keep_orig)?;
  add(&mut b, "a b", "ab", keep_orig)?;
  let mut analyzer = synonym_analyzer(b.build()?, WHITESPACE.clone(), false, true);
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "a b",
    &["ab", "ab", "ab"],
    Some(&[1, 0, 0]),
  )?;
  analyzer.close()
}

#[test]
fn test_recursion() -> Result<()> {
  let mut b = Builder::with_dedup(true)?;
  let keep_orig = false;
  add(&mut b, "zoo", "zoo", keep_orig)?;
  let mut analyzer = synonym_analyzer(b.build()?, WHITESPACE.clone(), false, true);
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
  let mut analyzer = synonym_analyzer(b.build()?, WHITESPACE.clone(), false, true);
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "zoo zoo $ zoo",
    &[
      "zoo", "zoo", "zoo", "zoo", "zoo", "$", "zoo", "zoo", "zoo", "zoo",
    ],
    Some(&[1, 0, 1, 0, 0, 1, 0, 1, 0, 1]),
  )?;
  analyzer.close()
}

#[test]
fn test_output_hangs_off_end() -> Result<()> {
  let mut b = Builder::with_dedup(true)?;
  let keep_orig = false;
  add(&mut b, "a", "a b", keep_orig)?;
  let mut tokens_in =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), true);
  tokens_in.set_reader("a".into())?;
  tokens_in.reset()?;
  assert!(tokens_in.increment_token()?);
  assert!(!tokens_in.increment_token()?);
  tokens_in.end()?;
  tokens_in.close()?;
  let mut tokens_out = SynonymFilter::new(tokens_in, b.build()?, true)?;
  verify(&mut tokens_out, "a", "a b:1")?;
  Ok(())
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
  let mut analyzer = synonym_analyzer(b.build()?, WHITESPACE.clone(), false, true);
  assert_analyzes_to8(&mut random(), &analyzer, "$", &["$"], Some(&[1]))?;
  assert_analyzes_to8(&mut random(), &analyzer, "a", &["a", "aa"], Some(&[1, 0]))?;
  assert_analyzes_to8(&mut random(), &analyzer, "a", &["a", "aa"], Some(&[1, 0]))?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "$ a",
    &["$", "a", "aa"],
    Some(&[1, 1, 0]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "a $",
    &["a", "aa", "$"],
    Some(&[1, 0, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "$ a !",
    &["$", "a", "aa", "!"],
    Some(&[1, 1, 0, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "a a",
    &["a", "aa", "a", "aa"],
    Some(&[1, 0, 1, 0]),
  )?;
  assert_analyzes_to8(&mut random(), &analyzer, "b", &["b", "bb"], Some(&[1, 0]))?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "z x c v",
    &["z", "zxcv", "x", "c", "v"],
    Some(&[1, 0, 1, 1, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "z x c $",
    &["z", "x", "xc", "c", "$"],
    Some(&[1, 1, 0, 1, 1]),
  )?;
  analyzer.close()
}

#[test]
fn test_recursion3() -> Result<()> {
  let mut b = Builder::with_dedup(true)?;
  let keep_orig = true;
  add(&mut b, "zoo zoo", "zoo", keep_orig)?;
  let mut analyzer = synonym_analyzer(b.build()?, WHITESPACE.clone(), false, true);
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "zoo zoo $ zoo",
    &["zoo", "zoo", "zoo", "$", "zoo"],
    Some(&[1, 0, 1, 1, 1]),
  )?;
  analyzer.close()
}

#[test]
fn test_recursion4() -> Result<()> {
  let mut b = Builder::with_dedup(true)?;
  let keep_orig = true;
  add(&mut b, "zoo zoo", "zoo", keep_orig)?;
  add(&mut b, "zoo", "zoo zoo", keep_orig)?;
  let mut analyzer = synonym_analyzer(b.build()?, WHITESPACE.clone(), false, true);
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
fn test_multiword_offsets() -> Result<()> {
  let mut b = Builder::with_dedup(true)?;
  let keep_orig = true;
  add(&mut b, "national hockey league", "nhl", keep_orig)?;
  let mut analyzer = synonym_analyzer(b.build()?, WHITESPACE.clone(), false, true);
  assert_analyzes_to10(
    &mut random(),
    &analyzer,
    "national hockey league",
    &["national", "nhl", "hockey", "league"],
    Some(&[0, 0, 9, 16]),
    Some(&[8, 22, 15, 22]),
    Some(&[1, 0, 1, 1]),
  )?;
  analyzer.close()
}

#[test]
fn test_empty() -> Result<()> {
  let mut tokenizer = MockTokenizer::new(random());
  tokenizer.set_reader("aa bb".into())?;
  let expected = SynonymFilter::new(tokenizer, Builder::with_dedup(true)?.build()?, true)
    .err()
    .expect("empty map");
  let LuceneErrorKind::IllegalArgument(err) = expected.kind() else {
    panic!("{expected}")
  };
  assert_eq!("fst must be non-null", err.message);
  Ok(())
}
