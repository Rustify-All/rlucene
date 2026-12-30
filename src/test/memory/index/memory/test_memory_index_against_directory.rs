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
//! Compares a single document in MemoryIndex and a directory-backed index.
//! The randomized query test uses a byte-buffer directory and checks hit
//! counts. Separate tests compare reader data such as norms and term vectors.

use crate::core::index::multi_doc_values::MultiDocValues;
use crate::core::index::two_phase_commit::TwoPhaseCommit;
use crate::core::search::query::Query;
use crate::core::{
  analysis::{
    analyzer::{Analyzer, AnalyzerEnum, AnalyzerStoredValue, TokenStreamComponents},
    reader::ReaderEnum,
    token_filter::{TokenFilter, TokenFilterBase},
    token_stream::{AnalyzerTokenStreams, TokenStream},
  },
  document::{
    binary_doc_values_field::BinaryDocValuesField,
    document::Document,
    double_point::DoublePoint,
    field::{Field, Store},
    field_type::FieldType,
    float_point::FloatPoint,
    int_point::IntPoint,
    long_point::LongPoint,
    numeric_doc_values_field::NumericDocValuesField,
    sorted_doc_values_field::SortedDocValuesField,
    sorted_numeric_doc_values_field::SortedNumericDocValuesField,
    sorted_set_doc_values_field::SortedSetDocValuesField,
    string_field::StringField,
    text_field::{TYPE_STORED, TextField},
  },
  index::{
    BytesRef, BytesRefValue,
    binary_doc_values::BinaryDocValues,
    directory_reader,
    field_infos::get_indexed_fields,
    fields::Fields,
    index_options::IndexOptions,
    index_reader::IndexReader,
    index_reader_context::IndexReaderContext,
    index_writer::{IndexWriter, MAX_TERM_LENGTH},
    index_writer_config::IndexWriterConfig,
    indexable_field::IndexableField,
    indexable_field_type::IndexableFieldType,
    leaf_reader::LeafReader,
    numeric_doc_values::NumericDocValues,
    postings_enum::{ALL, NONE, POSITIONS, PostingsEnum, PostingsEnumEnum2},
    sorted_doc_values::SortedDocValues,
    sorted_numeric_doc_values::SortedNumericDocValues,
    sorted_set_doc_values::SortedSetDocValues,
    term::Term,
    term_vectors::TermVectors,
    terms::Terms,
    terms_enum::TermsEnum,
  },
  search::{
    doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS},
    index_searcher,
    phrase_query::PhraseQuery,
    regexp_query::RegexpQuery,
    term_query::TermQuery,
  },
  store::{ByteBuffersDirectory, directory::DirEnum},
  util::{
    attribute_source::{AttributeSource, Attributes},
    bytes_ref_iterator::BytesRefIterator,
    close::{Closeable, CloseableRef},
    error::lucene_error::Result,
  },
};
use crate::memory::index::memory::memory_index::{MemoryIndex, MemoryIndexReader};
use crate::queries::span::{
  span_multi_term_query_wrapper::SpanMultiTermQueryWrapper, span_or_query::SpanOrQuery,
  span_query::SpanQueryEnum,
};
use crate::queryparser::classic::query_parser::QueryParser;
use crate::test_framework::core::{
  analysis::{
    canned_token_stream::CannedTokenStream,
    mock_analyzer::MockAnalyzer,
    mock_token_filter::ENGLISH_STOPSET,
    mock_tokenizer::{MockTokenizer, SIMPLE, WHITESPACE},
    token,
  },
  util::{
    line_file_docs::LineFileDocs,
    lucene_test_case::{
      at_least, is_night_mode, new_directory_shared, new_index_writer_config_with_analyzer,
      new_searcher, new_text_field, random, random_multiplier,
    },
    test_util::TestUtil,
  },
};
use rand::RngExt;
use std::{
  collections::{HashMap, HashSet},
  sync::Arc,
};

#[allow(dead_code)] // for quick search
struct TestMemoryIndexAgainstDirectory;

fn set_up() -> HashSet<&'static str> {
  let mut queries = read_queries(include_str!("testqueries.txt"));
  queries.extend(read_queries(include_str!("testqueries2.txt")));
  queries
}

/// Collects distinct queries from an embedded resource. Trim each line
/// and ignore blank lines and lines starting with `#` or `//`.
fn read_queries(resource: &str) -> HashSet<&str> {
  resource
    .lines()
    .map(|line| line.trim_matches(|c: char| c <= ' '))
    .filter(|line| !line.is_empty() && !line.starts_with('#') && !line.starts_with("//"))
    .collect()
}

/// Runs the randomized comparison for the configured number of iterations.
#[test]
fn test_random_queries() -> Result<()> {
  let queries = set_up();
  let mut rng = random();
  let mut index = random_memory_index(&mut rng)?;
  let iterations = if is_night_mode() { 100 } else { 10 } * random_multiplier();
  for _ in 0..iterations {
    assert_against_directory(&mut rng, &mut index, &queries)?;
  }
  Ok(())
}

/// Builds the same random document in a directory and in MemoryIndex, then
/// runs all the queries against it.
fn assert_against_directory(
  rng: &mut rand::rngs::StdRng,
  memory: &mut MemoryIndex,
  queries: &HashSet<&str>,
) -> Result<()> {
  memory.reset()?;
  let mut make_text = || {
    let mut s = String::new();
    for _ in 0..rng.random_range(0..250 * random_multiplier()) {
      s.push(' ');
      s.push_str(&random_term(rng));
    }
    s
  };
  // For foo, draw the term count from 0..250 * random_multiplier().
  let foo = make_text();
  // Draw an independent count from the same range for the field named "term".
  let term = make_text();
  let dir = DirEnum::for_test(ByteBuffersDirectory::new());
  let analyzer = Arc::new(random_analyzer(rng));
  let mut conf =
    IndexWriterConfig::with_analyzer(AnalyzerEnum::Custom(Box::new(analyzer.clone())))?;
  conf.set_codec(TestUtil::always_postings_format(
    TestUtil::get_default_postings_format(),
  ));
  let writer = IndexWriter::new(dir.clone(), conf)?;
  let mut doc = Document::new();
  let mut types = HashMap::new();
  doc.add(new_text_field(
    rng,
    "foo",
    foo.clone(),
    Store::No,
    &mut types,
  )?);
  doc.add(new_text_field(
    rng,
    "term",
    term.clone(),
    Store::No,
    &mut types,
  )?);
  writer.add_document(&mut doc)?;
  writer.close()?;
  memory.add_field("foo", &foo, &analyzer)?;
  memory.add_field("term", &term, &analyzer)?;
  let searcher = memory.create_searcher()?;
  let reader = searcher.get_index_reader();
  TestUtil::check_reader(reader)?;
  let competitor = Arc::new(directory_reader::open(dir.clone())?);
  duell_readers(&competitor, reader)?;
  reader.close()?;
  competitor.close()?;
  assert_all_queries(memory, dir.clone(), analyzer, queries)?;
  dir.close()
}

fn duell_readers(
  other: &crate::test_framework::core::util::DefaultCRReaderShared,
  reader: &MemoryIndexReader,
) -> Result<()> {
  let mem_fields = reader.term_vectors()?.get(0)?.unwrap();
  for field in get_indexed_fields(other.clone())? {
    let mem_terms = mem_fields.terms(&field)?;
    let Some(iw_terms) = reader.terms(&field)? else {
      assert!(mem_terms.is_none());
      continue;
    };
    let norms = MultiDocValues::get_norm_values(other.clone(), &field)?;
    let mem_norms = reader.get_norm_values(&field)?;
    if let Some(mut norms) = norms {
      // MemoryIndex computes norms on demand.
      let mut mem_norms = mem_norms.unwrap();
      assert_eq!(0, norms.next_doc()?);
      assert_eq!(0, mem_norms.next_doc()?);
      assert_eq!(norms.long_value()?, mem_norms.long_value()?, "{field}");
    }
    let mem_terms = mem_terms.unwrap();
    assert_eq!(iw_terms.get_doc_count()?, mem_terms.get_doc_count()?);
    assert_eq!(iw_terms.get_sum_doc_freq()?, mem_terms.get_sum_doc_freq()?);
    assert_eq!(
      iw_terms.get_sum_total_term_freq()?,
      mem_terms.get_sum_total_term_freq()?
    );
    let mut iw_it = iw_terms.iterator()?;
    let mut mem_it = mem_terms.iterator()?;
    if iw_terms.has_positions() {
      let offsets = iw_terms.has_offsets() && mem_terms.has_offsets();
      while iw_it.next()?.is_some() {
        assert!(mem_it.next()?.is_some());
        assert_eq!(iw_it.term()?.as_bytes(), mem_it.term()?.as_bytes());
        let mut iw = iw_it.postings_with_flags(None, ALL as i32)?;
        let mut mem = mem_it.postings_with_flags(None, ALL as i32)?;
        while iw.next_doc()? != NO_MORE_DOCS {
          assert_eq!(iw.doc_id(), mem.next_doc()?);
          assert_eq!(iw.freq()?, mem.freq()?);
          for _ in 0..iw.freq()? {
            assert_eq!(
              iw.next_position()?,
              mem.next_position()?,
              "term {}",
              iw_it.term()?
            );
            if offsets {
              assert_eq!(iw.start_offset()?, mem.start_offset()?);
              assert_eq!(iw.end_offset()?, mem.end_offset()?);
            }
            if iw_terms.has_payloads() {
              assert_eq!(
                iw.get_payload()?.map(BytesRefValue::into_owned),
                mem.get_payload()?.map(BytesRefValue::into_owned)
              );
            }
          }
        }
      }
    } else {
      while iw_it.next()?.is_some() {
        assert_eq!(iw_it.term()?.as_bytes(), mem_it.term()?.as_bytes());
        let mut iw = iw_it.postings(None)?;
        let mut mem = mem_it.postings(None)?;
        while iw.next_doc()? != NO_MORE_DOCS {
          assert_eq!(iw.doc_id(), mem.next_doc()?);
          assert_eq!(iw.freq()?, mem.freq()?);
        }
      }
    }
  }
  Ok(())
}

/// Parses each query separately for the two searches, using `foo` as
/// the default field. Request one hit and compare total hit counts. The
/// assertion does not compare scores.
fn assert_all_queries(
  memory: &MemoryIndex,
  dir: Arc<DirEnum>,
  analyzer: Arc<AnalyzerEnum>,
  queries: &HashSet<&str>,
) -> Result<()> {
  let reader = Arc::new(directory_reader::open(dir)?);
  let ram = new_searcher(&mut random(), reader.clone())?;
  let mem = memory.create_searcher()?;
  let qp = QueryParser::new("foo", AnalyzerEnum::Custom(Box::new(analyzer)));
  for &query in queries {
    let ram_docs = ram.search(qp.parse(query)?, 1)?;
    let mem_docs = mem.search(qp.parse(query)?, 1)?;
    assert_eq!(
      ram_docs.total_hits.value, mem_docs.total_hits.value,
      "{query}"
    );
  }
  reader.close()
}

/// Picks an analyzer at random for the generated terms. The choices are
/// simple analysis with or without English stop words, a tokenizer with
/// the custom filter below, and case-sensitive whitespace analysis.
fn random_analyzer(rng: &mut rand::rngs::StdRng) -> AnalyzerEnum {
  match rng.random_range(0..4) {
    0 => MockAnalyzer::with_automaton(rng, SIMPLE.clone(), true).into(),
    1 => MockAnalyzer::with_filter(rng, SIMPLE.clone(), true, ENGLISH_STOPSET.clone()).into(),
    2 => AnalyzerEnum::Custom(Box::new(CrazyAnalyzer::default())),
    _ => MockAnalyzer::with_automaton(rng, WHITESPACE.clone(), false).into(),
  }
}
#[derive(Default)]
struct CrazyAnalyzer {
  stored_value: AnalyzerStoredValue,
}

impl Analyzer for CrazyAnalyzer {
  fn create_components(&self, _: &str) -> Result<TokenStreamComponents> {
    let filter = CrazyTokenFilter {
      base: TokenFilterBase::new(MockTokenizer::new(random())),
    };
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(filter)),
      None,
    ))
  }
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}
crate::impl_analyzer_close!(CrazyAnalyzer);

// A token filter that turns every term starting with 't' into an empty term.
struct CrazyTokenFilter<T> {
  base: TokenFilterBase<T>,
}

impl<T: TokenStream<Attrs = Attributes>> TokenStream for CrazyTokenFilter<T> {
  type Attrs = Attributes;
  fn increment_token(&mut self) -> Result<bool> {
    if !self.base.input.increment_token()? {
      return Ok(false);
    }
    let att = self.base.get_attribute_source_mut();
    if att.length()? > 0 && att.buffer()?[0] == 't' {
      att.set_length(0)?;
    }
    Ok(true)
  }
  fn reset(&mut self) -> Result<()> {
    self.base.reset()
  }
  fn end(&mut self) -> Result<()> {
    self.base.end()
  }
  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }
  fn get_attribute_source(&self) -> &Attributes {
    self.base.get_attribute_source()
  }
  fn get_attribute_source_mut(&mut self) -> &mut Attributes {
    self.base.get_attribute_source_mut()
  }
}

impl<T: TokenStream<Attrs = Attributes>> Closeable for CrazyTokenFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

impl<T: TokenStream<Attrs = Attributes>> TokenFilter for CrazyTokenFilter<T> {}

/// Terms that occur frequently in the queries, indexed alongside random words.
const TEST_TERMS: [&str; 23] = [
  "term",
  "Term",
  "tErm",
  "TERM",
  "telm",
  "stop",
  "drop",
  "roll",
  "phrase",
  "a",
  "c",
  "bar",
  "blar",
  "gack",
  "weltbank",
  "worlbank",
  "hello",
  "on",
  "the",
  "apache",
  "Apache",
  "copyright",
  "Copyright",
];
/// Picks a random entry from [`TEST_TERMS`] half the time and a random
/// Unicode string otherwise.
fn random_term(rng: &mut rand::rngs::StdRng) -> String {
  if rng.random::<bool>() {
    // Return a random test term.
    TEST_TERMS[rng.random_range(0..TEST_TERMS.len())].to_owned()
  } else {
    // Return a random Unicode term.
    TestUtil::random_unicode_string(rng)
  }
}

#[test]
fn test_docs_enum_start() -> Result<()> {
  let _queries = set_up();
  let mut rng = random();
  let analyzer = MockAnalyzer::new(&mut rng);
  let mut memory =
    MemoryIndex::with_max_reused_bytes(rng.random(), false, rng.random_range(0..50) * 1024 * 1024)?;
  memory.add_field("foo", "bar", &analyzer)?;
  let searcher = memory.create_searcher()?;
  let reader = searcher.get_index_reader();
  TestUtil::check_reader(reader)?;
  let PostingsEnumEnum2::A(mut disi) = TestUtil::docs_with_reader(
    &mut rng,
    reader,
    "foo",
    &BytesRef::from("bar"),
    None,
    NONE as i32,
  )?
  .unwrap() else {
    unreachable!("MemoryIndex has exactly one leaf")
  };
  assert_eq!(-1, disi.doc_id());
  assert_ne!(NO_MORE_DOCS, disi.next_doc()?);
  // Reuse the postings and check their initial state again.
  let mut te = reader.terms("foo")?.unwrap().iterator()?;
  assert!(te.seek_exact(&BytesRef::from("bar"))?);
  disi = te.postings_with_flags(Some(disi), NONE as i32)?;
  assert_eq!(-1, disi.doc_id());
  assert_ne!(NO_MORE_DOCS, disi.next_doc()?);
  reader.close()
}

fn random_memory_index(rng: &mut rand::rngs::StdRng) -> Result<MemoryIndex> {
  MemoryIndex::with_max_reused_bytes(
    rng.random(),
    rng.random(),
    rng.random_range(0..50) * 1024 * 1024,
  )
}

#[test]
fn test_docs_and_positions_enum_start() -> Result<()> {
  let _queries = set_up();
  let mut rng = random();
  let analyzer = MockAnalyzer::new(&mut rng);
  let num_iters = at_least(&mut rng, 3);
  let mut memory =
    MemoryIndex::with_max_reused_bytes(true, false, rng.random_range(0..50) * 1024 * 1024)?;
  for _ in 0..num_iters {
    // Check reuse.
    memory.add_field("foo", "bar", &analyzer)?;
    {
      let searcher = memory.create_searcher()?;
      let reader = searcher.get_index_reader();
      TestUtil::check_reader(reader)?;
      assert_eq!(1, reader.terms("foo")?.unwrap().get_sum_total_term_freq()?);
      let mut disi = reader
        .postings_with_flag(&Term::from_text("foo", "bar"), ALL as i32)?
        .unwrap();
      assert_eq!(-1, disi.doc_id());
      assert_ne!(NO_MORE_DOCS, disi.next_doc()?);
      assert_eq!(0, disi.next_position()?);
      assert_eq!(0, disi.start_offset()?);
      assert_eq!(3, disi.end_offset()?);
      // Reuse the postings and check their initial state again.
      let mut te = reader.terms("foo")?.unwrap().iterator()?;
      assert!(te.seek_exact(&BytesRef::from("bar"))?);
      disi = te.postings(Some(disi))?;
      assert_eq!(-1, disi.doc_id());
      assert_ne!(NO_MORE_DOCS, disi.next_doc()?);
      reader.close()?;
    }
    memory.reset()?;
  }
  Ok(())
}

// LUCENE-3831
#[test]
fn test_null_pointer_exception() -> Result<()> {
  let _queries = set_up();
  let regex = RegexpQuery::new(Term::from_text("field", "worl."))?;
  let wrapped: SpanQueryEnum = SpanMultiTermQueryWrapper::new(regex).into();

  let mut rng = random();
  let mut mi = random_memory_index(&mut rng)?;
  let analyzer = MockAnalyzer::new(&mut rng);
  let mut stream = analyzer.token_stream_from_text("field", "hello there".into())?;
  mi.add_field_stream("field", &mut *stream)?;
  // A wrapped regular expression with no matching terms must return a zero score.
  assert!(mi.search(wrapped)?.abs() <= 0.00001);
  TestUtil::check_reader(mi.create_searcher()?.get_index_reader())
}
// LUCENE-3831
#[test]
fn test_passes_if_wrapped() -> Result<()> {
  let _queries = set_up();
  let regex = RegexpQuery::new(Term::from_text("field", "worl."))?;
  let wrapped: SpanQueryEnum = SpanMultiTermQueryWrapper::new(regex).into();
  let wrapped = SpanOrQuery::new([wrapped])?;
  let mut rng = random();
  let mut mi = random_memory_index(&mut rng)?;
  let analyzer = MockAnalyzer::new(&mut rng);
  let mut stream = analyzer.token_stream_from_text("field", "hello there".into())?;
  mi.add_field_stream("field", &mut *stream)?;
  // The extra SpanOrQuery wrapper must preserve the zero score for a missing term.
  assert!(mi.search(wrapped)?.abs() <= 0.00001);
  TestUtil::check_reader(mi.create_searcher()?.get_index_reader())
}

#[test]
fn test_same_field_added_multiple_times() -> Result<()> {
  let _queries = set_up();
  let mut rng = random();
  let mut mi = random_memory_index(&mut rng)?;
  let mut analyzer = MockAnalyzer::new(&mut rng);
  mi.add_field("field", "the quick brown fox", &analyzer)?;
  mi.add_field("field", "jumps over the", &analyzer)?;
  {
    let searcher = mi.create_searcher()?;
    let reader = searcher.get_index_reader();
    TestUtil::check_reader(reader)?;
    assert_eq!(
      7,
      reader.terms("field")?.unwrap().get_sum_total_term_freq()?
    );
  }
  let query = PhraseQuery::from_terms_no_slop("field", ["fox", "jumps"])?;
  assert!(mi.search(query.clone())? > 0.1);
  mi.reset()?;
  analyzer.set_position_increment_gap(rng.random_range(1..=10));
  mi.add_field("field", "the quick brown fox", &analyzer)?;
  mi.add_field("field", "jumps over the", &analyzer)?;
  assert!(mi.search(query)?.abs() <= 0.00001);
  let query = PhraseQuery::from_terms(10, "field", ["fox", "jumps"])?;
  assert!(mi.search(query)? > 0.0001);
  TestUtil::check_reader(mi.create_searcher()?.get_index_reader())
}

#[test]
fn test_non_existent_field() -> Result<()> {
  let _queries = set_up();
  let mut rng = random();
  let mut mi = random_memory_index(&mut rng)?;
  mi.add_field("field", "the quick brown fox", &MockAnalyzer::new(&mut rng))?;
  let searcher = mi.create_searcher()?;
  let reader = searcher.get_index_reader();
  TestUtil::check_reader(reader)?;
  let field = "not-in-index";
  assert!(reader.get_numeric_doc_values(field)?.is_none());
  assert!(reader.get_norm_values(field)?.is_none());
  let term = Term::from_text(field, "foo");
  assert!(reader.postings(&term)?.is_none());
  assert!(reader.postings_with_flag(&term, ALL as i32)?.is_none());
  assert!(reader.terms(field)?.is_none());
  Ok(())
}

#[test]
fn test_doc_values_memory_index_vs_normal_index() -> Result<()> {
  let _queries = set_up();
  let mut rng = random();
  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("numeric", rng.random()));
  for _ in 0..at_least(&mut rng, 5) {
    let n = rng.random();
    doc.add(SortedNumericDocValuesField::new("sorted_numeric", n));
    if rng.random::<bool>() {
      // Randomly duplicate the field and value.
      doc.add(SortedNumericDocValuesField::new("sorted_numeric", n));
    }
  }
  let term = BytesRef::from(random_term(&mut rng));
  doc.add(BinaryDocValuesField::new("binary", term.clone()));
  if rng.random::<bool>() {
    doc.add(StringField::from_bytes_ref("binary", term, Store::No)?);
  }
  let term = BytesRef::from(random_term(&mut rng));
  doc.add(SortedDocValuesField::new("sorted", term.clone()));
  if rng.random::<bool>() {
    doc.add(StringField::from_bytes_ref("sorted", term, Store::No)?);
  }
  for _ in 0..at_least(&mut rng, 5) {
    let term = BytesRef::from(random_term(&mut rng));
    doc.add(SortedSetDocValuesField::new("sorted_set", term.clone()));
    if rng.random::<bool>() {
      // Randomly duplicate the field and value.
      doc.add(SortedSetDocValuesField::new("sorted_set", term.clone()));
    }
    if rng.random::<bool>() {
      // Randomly add a normal string field.
      doc.add(StringField::from_bytes_ref("sorted_set", term, Store::No)?);
    }
  }
  let analyzer = Arc::new(MockAnalyzer::new(&mut rng));
  let dir = new_directory_shared(&mut rng)?;
  let writer = IndexWriter::new(
    dir.clone(),
    new_index_writer_config_with_analyzer(
      &mut rng,
      AnalyzerEnum::Custom(Box::new(analyzer.clone())),
    )?,
  )?;
  writer.add_document(&mut doc)?;
  writer.close()?;
  let memory = MemoryIndex::from_document(doc, &analyzer)?;
  let searcher = memory.create_searcher()?;
  let reader = searcher.get_index_reader();
  let control = Arc::new(directory_reader::open(dir.clone())?);
  let context = control.clone().get_context()?;
  let leaves = context.leaves()?;
  let other = leaves[0].reader();
  let mut numbers = reader.get_numeric_doc_values("numeric")?.unwrap();
  let mut expected = other.get_numeric_doc_values("numeric")?.unwrap();
  assert_eq!(0, numbers.next_doc()?);
  assert_eq!(0, expected.next_doc()?);
  assert_eq!(expected.long_value()?, numbers.long_value()?);
  let mut sorted = reader
    .get_sorted_numeric_doc_values("sorted_numeric")?
    .unwrap();
  let mut expected = other
    .get_sorted_numeric_doc_values("sorted_numeric")?
    .unwrap();
  assert_eq!(0, sorted.next_doc()?);
  assert_eq!(0, expected.next_doc()?);
  let count = expected.doc_value_count()?;
  assert_eq!(count, sorted.doc_value_count()?);
  for _ in 0..count {
    assert_eq!(expected.next_value()?, sorted.next_value()?);
  }
  let mut binary = reader.get_binary_doc_values("binary")?.unwrap();
  let mut expected = other.get_binary_doc_values("binary")?.unwrap();
  assert_eq!(0, binary.next_doc()?);
  assert_eq!(0, expected.next_doc()?);
  assert_eq!(
    expected.binary_value()?.as_bytes_ref().as_byte_slice(),
    binary.binary_value()?.as_byte_slice()
  );
  let mut sorted = reader.get_sorted_doc_values("sorted")?.unwrap();
  let mut expected = other.get_sorted_doc_values("sorted")?.unwrap();
  assert_eq!(expected.get_value_count()?, sorted.get_value_count()?);
  assert_eq!(0, sorted.next_doc()?);
  assert_eq!(0, expected.next_doc()?);
  assert_eq!(expected.ord_value()?, sorted.ord_value()?);
  assert_eq!(
    expected.lookup_ord(0)?.as_bytes_ref().as_byte_slice(),
    sorted.lookup_ord(0)?.as_byte_slice()
  );
  let mut set = reader.get_sorted_set_doc_values("sorted_set")?.unwrap();
  let mut expected = other.get_sorted_set_doc_values("sorted_set")?.unwrap();
  assert_eq!(0, set.next_doc()?);
  assert_eq!(0, expected.next_doc()?);
  assert_eq!(expected.get_value_count()?, set.get_value_count()?);
  for _ in 0..expected.doc_value_count()? {
    let ord = expected.next_ord()?;
    assert_eq!(ord, set.next_ord()?);
    assert_eq!(
      expected.lookup_ord(ord)?.as_bytes_ref().as_byte_slice(),
      set.lookup_ord(ord)?.as_byte_slice()
    );
  }
  reader.close()?;
  control.close()?;
  dir.close()
}

#[test]
fn test_norms_with_doc_values() -> Result<()> {
  let _queries = set_up();
  let mut rng = random();
  let mut mi = MemoryIndex::with_options(true, true)?;
  let analyzer = MockAnalyzer::new(&mut rng);
  mi.add_indexable_field(
    BinaryDocValuesField::new("text", "quick brown fox"),
    &analyzer,
  )?;
  mi.add_indexable_field(
    TextField::from_string("text", "quick brown fox", Store::No)?,
    &analyzer,
  )?;
  let searcher = mi.create_searcher()?;
  let reader = searcher.get_index_reader();
  let mut doc = Document::new();
  doc.add(BinaryDocValuesField::new("text", "quick brown fox"));
  doc.add(TextField::from_string(
    "text",
    "quick brown fox",
    Store::No,
  )?);
  let dir = new_directory_shared(&mut rng)?;
  let writer = IndexWriter::new(
    dir.clone(),
    new_index_writer_config_with_analyzer(&mut rng, analyzer)?,
  )?;
  writer.add_document(&mut doc)?;
  writer.close()?;
  let control = Arc::new(directory_reader::open(dir.clone())?);
  let context = control.clone().get_context()?;
  let mut norms = context.leaves()?[0]
    .reader()
    .get_norm_values("text")?
    .unwrap();
  assert_eq!(0, norms.next_doc()?);
  let mut norms2 = reader.get_norm_values("text")?.unwrap();
  assert_eq!(0, norms2.next_doc()?);
  assert_eq!(norms.long_value()?, norms2.long_value()?);
  control.close()?;
  dir.close()
}

#[test]
fn test_point_values_memory_index_vs_normal_index() -> Result<()> {
  let _queries = set_up();
  let mut rng = random();
  let mut doc = Document::new();
  let mut values = Vec::new();
  for _ in 0..at_least(&mut rng, 12) {
    let v: i32 = rng.random();
    values.push(v);
    doc.add(IntPoint::new("int", [v])?);
    doc.add(LongPoint::new("long", [v as i64])?);
    doc.add(FloatPoint::new("float", [v as f32])?);
    doc.add(DoublePoint::new("double", [v as f64])?);
  }
  let dir = new_directory_shared(&mut rng)?;
  let analyzer = Arc::new(MockAnalyzer::new(&mut rng));
  let writer = IndexWriter::new(
    dir.clone(),
    new_index_writer_config_with_analyzer(
      &mut rng,
      AnalyzerEnum::Custom(Box::new(analyzer.clone())),
    )?,
  )?;
  writer.add_document(&mut doc)?;
  writer.close()?;
  let memory = MemoryIndex::from_document(doc, &analyzer)?;
  let mem = memory.create_searcher()?;
  let reader = Arc::new(directory_reader::open(dir.clone())?);
  let control = index_searcher::from_reader(reader.clone())?;
  let mut value = || values[rng.random_range(0..values.len())];
  let queries: [Query; 12] = [
    IntPoint::new_exact_query("int", value())?.into(),
    LongPoint::new_exact_query("long", value() as i64)?.into(),
    FloatPoint::new_exact_query("float", value() as f32)?.into(),
    DoublePoint::new_exact_query("double", value() as f64)?.into(),
    IntPoint::new_set_query("int", [value(), value()])?.into(),
    LongPoint::new_set_query("long", [value() as i64, value() as i64])?.into(),
    FloatPoint::new_set_query("float", [value() as f32, value() as f32])?.into(),
    DoublePoint::new_set_query("double", [value() as f64, value() as f64])?.into(),
    IntPoint::new_range_query("int", value(), value())?.into(),
    LongPoint::new_range_query("long", value() as i64, value() as i64)?.into(),
    FloatPoint::new_range_query("float", value() as f32, value() as f32)?.into(),
    DoublePoint::new_range_query("double", value() as f64, value() as f64)?.into(),
  ];
  for query in &queries {
    // Lucene 10.1.0 compares the control searcher to itself here.
    assert_eq!(control.count(query.clone())?, control.count(query.clone())?);
  }
  // Additionally exercise the in-memory index against the same queries.
  for query in queries {
    assert_eq!(control.count(query.clone())?, mem.count(query)?);
  }
  mem.get_index_reader().close()?;
  reader.close()?;
  dir.close()
}

#[test]
fn test_duell_mem_index() -> Result<()> {
  let _queries = set_up();
  let mut rng = random();
  let mut docs = LineFileDocs::new(&mut rng)?;
  let mut memory = random_memory_index(&mut rng)?;
  for _ in 0..at_least(&mut rng, 10) {
    let dir = new_directory_shared(&mut rng)?;
    let mut analyzer = MockAnalyzer::new(&mut rng);
    analyzer.set_max_token_length(rng.random_range(1..=MAX_TERM_LENGTH));
    let analyzer = Arc::new(analyzer);
    let writer = IndexWriter::new(
      dir.clone(),
      new_index_writer_config_with_analyzer(
        &mut rng,
        AnalyzerEnum::Custom(Box::new(analyzer.clone())),
      )?,
    )?;
    let next_doc = docs.next_doc()?;
    let mut doc = Document::new();
    for field in next_doc.get_fields() {
      let ft = field.field_type();
      if *ft.index_options() != IndexOptions::None {
        let value = field.string_value()?.unwrap();
        // Randomly add the same field twice.
        let copies = if rng.random_range(0..3) == 0 { 2 } else { 1 };
        for _ in 0..copies {
          let name = field.name().to_owned();
          if matches!(field, crate::core::document::fields::Fields::Keyword(_)) {
            doc.add(
              crate::core::document::keyword_field::KeywordField::from_string(
                name,
                value.to_string(),
                Store::No,
              )?,
            );
          } else if matches!(field, crate::core::document::fields::Fields::String(_)) {
            doc.add(StringField::from_string(
              name,
              value.to_string(),
              if ft.stored() { Store::Yes } else { Store::No },
            )?);
          } else {
            doc.add(Field::new(
              name,
              value.to_string(),
              FieldType::from_ref(&ft)?,
            ));
          }
        }
      }
    }
    writer.add_document(&mut doc)?;
    writer.close()?;
    for field in doc.get_fields() {
      memory.add_field(field.name(), &field.string_value()?.unwrap(), &analyzer)?;
    }
    let competitor = Arc::new(directory_reader::open(dir.clone())?);
    {
      let searcher = memory.create_searcher()?;
      let reader = searcher.get_index_reader();
      TestUtil::check_reader(reader)?;
      duell_readers(&competitor, reader)?;
      competitor.close()?;
      reader.close()?;
    }
    memory.reset()?;
    dir.close()?;
  }
  docs.close();
  Ok(())
}

// LUCENE-4880
#[test]
fn test_empty_string() -> Result<()> {
  let _queries = set_up();
  let mut memory = MemoryIndex::new()?;
  memory.add_field_stream(
    "foo",
    &mut CannedTokenStream::new(vec![token::with_range(Some(""), 0, 5)?]),
  )?;
  let searcher = memory.create_searcher()?;
  let docs = searcher.search(TermQuery::new(Term::from_text("foo", "")), 10)?;
  assert_eq!(1, docs.total_hits.value);
  TestUtil::check_reader(searcher.get_index_reader())
}

#[test]
fn test_duel_memory_index_core_directory_with_array_field() -> Result<()> {
  let _queries = set_up();
  let mut rng = random();
  let name = "text";
  let mut analyzer = MockAnalyzer::new(&mut rng);
  if rng.random::<bool>() {
    analyzer.set_offset_gap(rng.random_range(0..100));
  }
  let analyzer = Arc::new(analyzer);
  let mut ft = FieldType::from_ref(&*TYPE_STORED)?;
  ft.set_store_term_vector_offsets(true)?;
  ft.set_store_term_vector_payloads(false)?;
  ft.set_store_term_vector_positions(true)?;
  ft.set_store_term_vectors(true)?;
  ft.freeze();
  let mut doc = Document::new();
  doc.add(Field::new(name, "la la", ft.clone()));
  doc.add(Field::new(name, "foo bar foo bar foo", ft));
  // Index into a random directory.
  let dir = new_directory_shared(&mut rng)?;
  let writer = IndexWriter::new(
    dir.clone(),
    new_index_writer_config_with_analyzer(
      &mut rng,
      AnalyzerEnum::Custom(Box::new(analyzer.clone())),
    )?,
  )?;
  writer.update_document_with_term(Term::from_text("id", "1"), &mut doc)?;
  writer.commit()?;
  writer.close()?;
  let reader = Arc::new(directory_reader::open(dir.clone())?);
  // Index the document in MemoryIndex.
  let mut memory = MemoryIndex::with_offsets(true)?;
  memory.add_field(name, "la la", &analyzer)?;
  memory.add_field(name, "foo bar foo bar foo", &analyzer)?;
  // Compare term vectors.
  let ram_tv = reader.term_vectors()?.get_field_terms(0, name)?.unwrap();
  let searcher = memory.create_searcher()?;
  let mem_reader = searcher.get_index_reader();
  TestUtil::check_reader(mem_reader)?;
  let mem_tv = mem_reader
    .term_vectors()?
    .get_field_terms(0, name)?
    .unwrap();
  compare_term_vectors(ram_tv, mem_tv, name)?;
  mem_reader.close()?;
  reader.close()?;
  dir.close()
}

fn compare_term_vectors<T: Terms, M: Terms>(
  terms: T,
  mem_terms: M,
  field_name: &str,
) -> Result<()> {
  let mut it = terms.iterator()?;
  let mut mem_it = mem_terms.iterator()?;
  while it.next()?.is_some() {
    assert!(mem_it.next()?.is_some());
    assert_eq!(mem_it.total_term_freq()?, it.total_term_freq()?);
    let mut docs = it.postings_with_flags(None, POSITIONS as i32)?;
    let mut mem_docs = mem_it.postings_with_flags(None, POSITIONS as i32)?;
    let current = it.term()?;
    let term = current.utf8_to_string()?;
    assert_eq!(
      mem_it.term()?.utf8_to_string()?,
      term,
      "Token mismatch for field {field_name}"
    );
    docs.next_doc()?;
    mem_docs.next_doc()?;
    let freq = docs.freq()?;
    assert_eq!(mem_docs.freq()?, freq);
    for _ in 0..freq {
      let mem_pos = mem_docs.next_position()?;
      let pos = docs.next_position()?;
      assert_eq!(
        pos, mem_pos,
        "Position test failed (field:{field_name} term:{term})"
      );
      assert_eq!(docs.start_offset()?, mem_docs.start_offset()?);
      assert_eq!(docs.end_offset()?, mem_docs.end_offset()?);
      assert_eq!(
        docs.get_payload()?.map(BytesRefValue::into_owned),
        mem_docs.get_payload()?.map(BytesRefValue::into_owned)
      );
    }
  }
  assert!(mem_it.next()?.is_none(), "Still some tokens not processed");
  Ok(())
}
