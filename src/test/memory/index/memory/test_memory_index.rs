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
use crate::core::index::indexable_field_type::IndexableFieldType;
use crate::core::{
  analysis::{
    analyzer::Analyzer, reader::ReaderEnum, standard::standard_analyzer::StandardAnalyzer,
  },
  document::{field::FieldDataEnum, int_field::IntField, invertable_field::InvertableType},
  index::{
    indexable_field::{
      BinaryValueEnum, IndexableField, IndexingTokenStream, ReusedIndexingTokenStream,
    },
    postings_enum::ALL,
  },
  util::number::Number,
};
use crate::core::{
  document::{
    binary_doc_values_field::BinaryDocValuesField,
    binary_point::BinaryPoint,
    document::Document,
    double_point::DoublePoint,
    field::{Field, Store},
    field_type::FieldType,
    fields::Fields as DocumentField,
    float_point::FloatPoint,
    int_point::IntPoint,
    knn_byte_vector_field::KnnByteVectorField,
    knn_float_vector_field::KnnFloatVectorField,
    long_point::LongPoint,
    numeric_doc_values_field::NumericDocValuesField,
    sorted_doc_values_field::SortedDocValuesField,
    sorted_numeric_doc_values_field::SortedNumericDocValuesField,
    sorted_set_doc_values_field::SortedSetDocValuesField,
    stored_field::StoredField,
    string_field::StringField,
    text_field::TextField,
  },
  index::{
    BytesRef, BytesRefValue,
    binary_doc_values::BinaryDocValues,
    byte_vector_values::ByteVectorValues,
    doc_values_iterator::DocValuesIterator,
    doc_values_type::DocValuesType,
    field_invert_state::FieldInvertState,
    fields::Fields,
    float_vector_values::FloatVectorValues,
    index_options::IndexOptions,
    index_reader::IndexReader,
    knn_vector_values::KnnVectorValues,
    leaf_reader::LeafReader,
    numeric_doc_values::NumericDocValues,
    point_values::PointValues,
    postings_enum::{OFFSETS, PostingsEnum},
    sorted_doc_values::SortedDocValues,
    sorted_numeric_doc_values::SortedNumericDocValues,
    sorted_set_doc_values::SortedSetDocValues,
    stored_fields::StoredFields,
    term::Term,
    term_vectors::TermVectors,
    terms::Terms,
    terms_enum::TermsEnum,
    vector_similarity_function::VectorSimilarityFunction,
  },
  search::{
    collection_statistics::CollectionStatistics,
    doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS},
    match_all_docs_query::MatchAllDocsQuery,
    phrase_query::PhraseQuery,
    similarities_impl::{
      bm25_similarity::BM25Similarity,
      classic_similarity,
      similarities::{BoxSimScorer, Similarity},
    },
    term_query::TermQuery,
    term_statistics::TermStatistics,
    vector_scorer::VectorScorer,
  },
  util::{
    bytes_ref_iterator::BytesRefIterator,
    close::Closeable,
    error::lucene_error::{LuceneError, LuceneErrorKind, Result},
  },
};
use crate::memory::index::memory::memory_index::MemoryIndex;
use crate::test_framework::core::{
  analysis::{mock_analyzer::MockAnalyzer, mock_payload_analyzer::MockPayloadAnalyzer},
  util::{lucene_test_case::random, test_util::TestUtil},
};
use rand::RngExt;
use rand::seq::SliceRandom;
use std::{borrow::Cow, sync::Arc};

#[allow(dead_code)] // for quick search
struct TestMemoryIndex;

fn setup() -> MockAnalyzer {
  let mut analyzer = MockAnalyzer::new(&mut random());
  // Once field setup succeeds, MemoryIndex closes the stream even if
  // reset fails. Allow close without the usual end-of-stream sequence.
  analyzer.set_enable_checks(false);
  analyzer
}

#[test]
fn test_freeze_api() -> Result<()> {
  let analyzer = setup();
  let mut mi = MemoryIndex::new()?;
  mi.add_field("f1", "some text", &analyzer)?;
  assert_ne!(0., mi.search(MatchAllDocsQuery::new())?);
  assert_ne!(
    0.,
    mi.search(TermQuery::new(Term::from_text("f1", "some")))?
  );
  // The temporary searcher has been dropped, so the index can accept
  // another field before it is frozen.
  mi.add_field("f2", "some more text", &analyzer)?;
  assert_ne!(
    0.,
    mi.search(TermQuery::new(Term::from_text("f2", "some")))?
  );
  // Freezing rejects both new fields and similarity changes but still allows searches.
  mi.freeze()?;
  assert!(
    mi.add_field("f3", "and yet more", &analyzer)
      .unwrap_err()
      .to_string()
      .contains("frozen")
  );
  assert!(
    mi.set_similarity(Arc::new(BM25Similarity::with_k1_b(1., 1.)?))
      .unwrap_err()
      .to_string()
      .contains("frozen")
  );
  assert_ne!(
    0.,
    mi.search(TermQuery::new(Term::from_text("f1", "some")))?
  );
  mi.reset()?;
  mi.add_field("f1", "wibble", &analyzer)?;
  assert_eq!(
    0.,
    mi.search(TermQuery::new(Term::from_text("f1", "some")))?
  );
  assert_ne!(
    0.,
    mi.search(TermQuery::new(Term::from_text("f1", "wibble")))?
  );
  // Check that we can set the similarity again.
  mi.set_similarity(Arc::new(classic_similarity::new()))?;
  Ok(())
}

#[test]
fn test_seek_by_term_ord() -> Result<()> {
  let analyzer = setup();
  let mut mi = MemoryIndex::new()?;
  mi.add_field("field", "some terms be here", &analyzer)?;
  let searcher = mi.create_searcher()?;
  let reader = searcher.get_index_reader();
  let mut terms = reader.terms("field")?.unwrap().iterator()?;
  terms.seek_exact_with_ord(0)?;
  assert_eq!("be", terms.term()?.utf8_to_string()?);
  TestUtil::check_reader(reader)
}

#[test]
fn test_fields_only_returns_indexed_fields() -> Result<()> {
  let analyzer = setup();
  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("numeric", 29));
  doc.add(TextField::from_string("text", "some text", Store::No)?);
  let mi = MemoryIndex::from_document(doc, &analyzer)?;
  let searcher = mi.create_searcher()?;
  assert_eq!(
    1,
    searcher
      .get_index_reader()
      .term_vectors()?
      .get(0)?
      .unwrap()
      .size()?
  );
  Ok(())
}

#[test]
fn test_reader_consistency() -> Result<()> {
  let _analyzer = setup();
  let mut analyzer = MockPayloadAnalyzer::new();

  // Defaults.
  let mut mi = MemoryIndex::new()?;
  mi.add_field("field", "some terms be here", &analyzer)?;
  TestUtil::check_reader(mi.create_searcher()?.get_index_reader())?;

  // All combinations of the offsets and payloads options.
  mi = MemoryIndex::with_options(true, true)?;
  mi.add_field("field", "some terms be here", &analyzer)?;
  TestUtil::check_reader(mi.create_searcher()?.get_index_reader())?;

  mi = MemoryIndex::with_options(true, false)?;
  mi.add_field("field", "some terms be here", &analyzer)?;
  TestUtil::check_reader(mi.create_searcher()?.get_index_reader())?;

  mi = MemoryIndex::with_options(false, true)?;
  mi.add_field("field", "some terms be here", &analyzer)?;
  TestUtil::check_reader(mi.create_searcher()?.get_index_reader())?;

  mi = MemoryIndex::with_options(false, false)?;
  mi.add_field("field", "some terms be here", &analyzer)?;
  TestUtil::check_reader(mi.create_searcher()?.get_index_reader())?;

  analyzer.close()?;
  Ok(())
}

#[test]
fn test_similarities() -> Result<()> {
  let analyzer = setup();
  let mut mi = MemoryIndex::new()?;
  mi.add_field(
    "f1",
    "a long text field that contains many many terms",
    &analyzer,
  )?;
  let searcher = mi.create_searcher()?;
  let reader = searcher.get_index_reader();
  let mut norms = reader.get_norm_values("f1")?.unwrap();
  assert_eq!(0, norms.next_doc()?);
  let n1 = norms.long_value()?;

  // Norms are recomputed when we change the similarity.
  struct FixedNorm;
  impl std::fmt::Display for FixedNorm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
      f.write_str("FixedNorm")
    }
  }
  impl Similarity for FixedNorm {
    type SimScorer = BoxSimScorer;
    fn compute_norm(&self, _: &FieldInvertState) -> Result<i64> {
      Ok(74)
    }
    fn scorer(
      &self,
      _: f32,
      _: &CollectionStatistics,
      _: &[TermStatistics],
    ) -> Result<Self::SimScorer> {
      Err(LuceneError::unsupported_operation(""))
    }
  }
  mi.set_similarity(Arc::new(FixedNorm))?;
  let mut norms = reader.get_norm_values("f1")?.unwrap();
  assert_eq!(0, norms.next_doc()?);
  let n2 = norms.long_value()?;

  assert_ne!(n1, n2);
  TestUtil::check_reader(reader)
}

#[test]
fn test_omit_norms() -> Result<()> {
  let analyzer = setup();
  let mut mi = MemoryIndex::new()?;
  let mut ft = FieldType::new();
  ft.set_tokenized(true)?;
  ft.set_index_options(IndexOptions::DocsAndFreqs)?;
  ft.set_omit_norms(true)?;
  mi.add_indexable_field(Field::new("f1", "some text in here", ft), &analyzer)?;
  mi.freeze()?;
  let searcher = mi.create_searcher()?;
  let reader = searcher.get_index_reader();
  assert!(reader.get_norm_values("f1")?.is_none());
  Ok(())
}

#[test]
fn test_build_from_document() -> Result<()> {
  let mut analyzer = setup();
  let mut doc = Document::new();
  doc.add(TextField::from_string("field1", "some text", Store::No)?);
  doc.add(TextField::from_string(
    "field1",
    "some more text",
    Store::No,
  )?);
  doc.add(StringField::from_string(
    "field2",
    "untokenized text",
    Store::No,
  )?);
  analyzer.set_position_increment_gap(100);
  let mi = MemoryIndex::from_document(doc, &analyzer)?;
  assert_ne!(
    0.,
    mi.search(TermQuery::new(Term::from_text("field1", "text")))?
  );
  assert_eq!(
    0.,
    mi.search(TermQuery::new(Term::from_text("field2", "text")))?
  );
  assert_ne!(
    0.,
    mi.search(TermQuery::new(Term::from_text(
      "field2",
      "untokenized text"
    )))?
  );
  assert_eq!(
    0.,
    mi.search(TermQuery::new(Term::from_text("field1", "some more text")))?
  );
  assert_ne!(
    0.,
    mi.search(PhraseQuery::from_terms_no_slop(
      "field1",
      ["some", "more", "text"]
    )?)?
  );
  assert_ne!(
    0.,
    mi.search(PhraseQuery::from_terms_no_slop("field1", ["some", "text"])?)?
  );
  assert_eq!(
    0.,
    mi.search(PhraseQuery::from_terms_no_slop("field1", ["text", "some"])?)?
  );
  Ok(())
}

#[test]
fn test_doc_values() -> Result<()> {
  let analyzer = setup();
  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("numeric", 29));
  for n in [33, 32, 32, 31, 30] {
    doc.add(SortedNumericDocValuesField::new("sorted_numeric", n));
  }
  doc.add(BinaryDocValuesField::new("binary", "a"));
  doc.add(SortedDocValuesField::new("sorted", "b"));
  for s in ["f", "d", "d", "c"] {
    doc.add(SortedSetDocValuesField::new("sorted_set", s));
  }
  let mi = MemoryIndex::from_document(doc, &analyzer)?;
  let searcher = mi.create_searcher()?;
  let reader = searcher.get_index_reader();
  let mut numeric = reader.get_numeric_doc_values("numeric")?.unwrap();
  assert_eq!(0, numeric.next_doc()?);
  assert_eq!(29, numeric.long_value()?);
  assert_eq!(NO_MORE_DOCS, numeric.next_doc()?);
  let mut numbers = reader
    .get_sorted_numeric_doc_values("sorted_numeric")?
    .unwrap();
  assert_eq!(0, numbers.next_doc()?);
  assert_eq!(5, numbers.doc_value_count()?);
  for n in [30, 31, 32, 32, 33] {
    assert_eq!(n, numbers.next_value()?);
  }
  assert_eq!(NO_MORE_DOCS, numbers.next_doc()?);
  let mut binary = reader.get_binary_doc_values("binary")?.unwrap();
  assert_eq!(0, binary.next_doc()?);
  assert_eq!("a", binary.binary_value()?.utf8_to_string()?);
  assert_eq!(NO_MORE_DOCS, binary.next_doc()?);
  let mut sorted = reader.get_sorted_doc_values("sorted")?.unwrap();
  assert_eq!(0, sorted.next_doc()?);
  let ord = sorted.ord_value()?;
  assert_eq!("b", sorted.lookup_ord(ord)?.utf8_to_string()?);
  assert_eq!(0, sorted.ord_value()?);
  assert_eq!("b", sorted.lookup_ord(0)?.utf8_to_string()?);
  assert_eq!(NO_MORE_DOCS, sorted.next_doc()?);
  let mut set = reader.get_sorted_set_doc_values("sorted_set")?.unwrap();
  assert_eq!(3, set.get_value_count()?);
  assert_eq!(0, set.next_doc()?);
  assert_eq!(3, set.doc_value_count()?);
  for i in 0..3 {
    assert_eq!(i, set.next_ord()?);
  }
  for (i, s) in ["c", "d", "f"].into_iter().enumerate() {
    assert_eq!(s.as_bytes(), set.lookup_ord(i as i64)?.as_byte_slice());
  }
  assert_eq!(NO_MORE_DOCS, sorted.next_doc()?);
  Ok(())
}

#[test]
fn test_doc_values_reset_iterator() -> Result<()> {
  let analyzer = setup();
  let mut doc = Document::new();
  for s in ["f", "d", "d", "c"] {
    doc.add(SortedSetDocValuesField::new("sorted_set", s));
  }
  for n in [33, 32, 32, 31, 30] {
    doc.add(SortedNumericDocValuesField::new("sorted_numeric", n));
  }
  let mi = MemoryIndex::from_document(doc, &analyzer)?;
  let searcher = mi.create_searcher()?;
  let reader = searcher.get_index_reader();
  let mut set = reader.get_sorted_set_doc_values("sorted_set")?.unwrap();
  assert_eq!(3, set.get_value_count()?);
  for _ in 0..3 {
    assert!(set.advance_exact(0)?);
    assert_eq!(3, set.doc_value_count()?);
    for ord in 0..3 {
      assert_eq!(ord, set.next_ord()?);
    }
  }
  let mut numbers = reader
    .get_sorted_numeric_doc_values("sorted_numeric")?
    .unwrap();
  for _ in 0..3 {
    assert!(numbers.advance_exact(0)?);
    assert_eq!(5, numbers.doc_value_count()?);
    for n in [30, 31, 32, 32, 33] {
      assert_eq!(n, numbers.next_value()?);
    }
  }
  Ok(())
}

#[test]
fn test_invalid_doc_values_usage() -> Result<()> {
  let analyzer = setup();
  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("field", 29));
  doc.add(BinaryDocValuesField::new("field", "30"));
  if let Err(error) = MemoryIndex::from_document(doc, &analyzer) {
    let LuceneErrorKind::IllegalArgument(e) = error.kind() else {
      return Err(error);
    };
    assert_eq!(
      "cannot change DocValues type from NUMERIC to BINARY for field \"field\"",
      e.message
    );
  }
  let mut doc = Document::new();

  doc.add(NumericDocValuesField::new("field", 29));
  doc.add(NumericDocValuesField::new("field", 30));

  if let Err(error) = MemoryIndex::from_document(doc, &analyzer) {
    let LuceneErrorKind::IllegalArgument(e) = error.kind() else {
      return Err(error);
    };
    assert_eq!(
      "Only one value per field allowed for [NUMERIC] doc values field [field]",
      e.message
    );
  }
  let mut doc = Document::new();
  doc.add(TextField::from_string("field", "a b", Store::No)?);
  doc.add(BinaryDocValuesField::new("field", "a"));
  doc.add(BinaryDocValuesField::new("field", "b"));

  if let Err(error) = MemoryIndex::from_document(doc, &analyzer) {
    let LuceneErrorKind::IllegalArgument(e) = error.kind() else {
      return Err(error);
    };
    assert_eq!(
      "Only one value per field allowed for [BINARY] doc values field [field]",
      e.message
    );
  }
  let mut doc = Document::new();

  doc.add(SortedDocValuesField::new("field", "a"));
  doc.add(SortedDocValuesField::new("field", "b"));
  doc.add(TextField::from_string("field", "a b", Store::No)?);
  if let Err(error) = MemoryIndex::from_document(doc, &analyzer) {
    let LuceneErrorKind::IllegalArgument(e) = error.kind() else {
      return Err(error);
    };
    assert_eq!(
      "Only one value per field allowed for [SORTED] doc values field [field]",
      e.message
    );
  }
  Ok(())
}

#[test]
fn test_doc_values_do_not_affect_boost_positions_or_offset() -> Result<()> {
  let analyzer = setup();
  let mut doc = Document::new();
  doc.add(BinaryDocValuesField::new("text", "quick brown fox"));
  doc.add(TextField::from_string(
    "text",
    "quick brown fox",
    Store::No,
  )?);
  let mi = MemoryIndex::from_document_with_offsets_and_payloads(doc, &analyzer, true, true)?;
  let searcher = mi.create_searcher()?;
  let reader = searcher.get_index_reader();
  let mut terms = reader.terms("text")?.unwrap().iterator()?;
  let mut reuse = None;
  for (word, pos, start, end) in [("brown", 1, 6, 11), ("fox", 2, 12, 15), ("quick", 0, 0, 5)] {
    assert_eq!(word, terms.next()?.unwrap().utf8_to_string()?);
    let mut postings = terms.postings_with_flags(reuse, OFFSETS as i32)?;
    assert_eq!(0, postings.next_doc()?);
    assert_eq!(1, postings.freq()?);
    assert_eq!(pos, postings.next_position()?);
    assert_eq!(start, postings.start_offset()?);
    assert_eq!(end, postings.end_offset()?);
    reuse = Some(postings);
  }
  let mut binary = reader.get_binary_doc_values("text")?.unwrap();
  assert_eq!(0, binary.next_doc()?);
  assert_eq!("quick brown fox", binary.binary_value()?.utf8_to_string()?);
  Ok(())
}

#[test]
fn test_big_binary_doc_values() -> Result<()> {
  let analyzer = setup();
  let mut bytes = vec![0u8; 33 * 1024];
  random().fill(&mut bytes[..]);
  let mut doc = Document::new();
  doc.add(BinaryDocValuesField::new("binary", bytes.clone()));
  let mi = MemoryIndex::from_document_with_offsets_and_payloads(doc, &analyzer, true, true)?;
  let mut values = mi
    .create_searcher()?
    .get_index_reader()
    .get_binary_doc_values("binary")?
    .unwrap();
  assert_eq!(0, values.next_doc()?);
  assert_eq!(bytes, values.binary_value()?.bytes);
  Ok(())
}

#[test]
fn test_big_sorted_doc_values() -> Result<()> {
  let analyzer = setup();
  let mut bytes = vec![0u8; 33 * 1024];
  random().fill(&mut bytes[..]);
  let mut doc = Document::new();
  doc.add(SortedDocValuesField::new("binary", bytes.clone()));
  let mi = MemoryIndex::from_document_with_offsets_and_payloads(doc, &analyzer, true, true)?;
  let mut values = mi
    .create_searcher()?
    .get_index_reader()
    .get_sorted_doc_values("binary")?
    .unwrap();
  assert_eq!(0, values.next_doc()?);
  assert_eq!(bytes, values.lookup_ord(0)?.bytes);
  Ok(())
}

#[test]
fn test_point_values() -> Result<()> {
  let analyzer = setup();
  macro_rules! check_points {
    ($point:ident,$t:ty) => {{
      let mut doc = Document::new();
      for number in (1..32).step_by(2) {
        doc.add($point::new("number", [number as $t])?);
      }
      let mi = MemoryIndex::from_document(doc, &analyzer)?;
      let searcher = mi.create_searcher()?;
      for (v, expected) in [(5, 1), (4, 0)] {
        assert_eq!(
          expected,
          searcher.count($point::new_exact_query("number", v as $t)?)?
        );
      }
      for (values, expected) in [([3, 9, 19], 1), ([2, 8, 13], 1), ([2, 8, 16], 0)] {
        assert_eq!(
          expected,
          searcher.count($point::new_set_query("number", values.map(|v| v as $t))?)?
        );
      }
      for (lo, hi, expected) in [(2, 16, 1), (24, 48, 1), (48, 68, 0)] {
        assert_eq!(
          expected,
          searcher.count($point::new_range_query("number", lo as $t, hi as $t)?)?
        );
      }
    }};
  }
  check_points!(IntPoint, i32);
  check_points!(LongPoint, i64);
  check_points!(FloatPoint, f32);
  check_points!(DoublePoint, f64);
  Ok(())
}

#[test]
fn test_missing_points() -> Result<()> {
  let analyzer = setup();
  let mut doc = Document::new();
  doc.add(StoredField::from_i32("field", 42)?);
  let mi = MemoryIndex::from_document(doc, &analyzer)?;
  let searcher = mi.create_searcher()?;
  let reader = searcher.get_index_reader();
  // A field that exists but has no points.
  assert!(reader.get_point_values("field")?.is_none());
  // A field that does not exist.
  assert!(reader.get_point_values("some_missing_field")?.is_none());
  Ok(())
}

#[test]
fn test_point_values_do_not_affect_positions_or_offset() -> Result<()> {
  let analyzer = setup();
  let mut mi = MemoryIndex::with_options(true, true)?;
  mi.add_indexable_field(
    TextField::from_string("text", "quick brown fox", Store::No)?,
    &analyzer,
  )?;
  mi.add_indexable_field(BinaryPoint::new("text", [b"quick"])?, &analyzer)?;
  mi.add_indexable_field(BinaryPoint::new("text", [b"brown"])?, &analyzer)?;
  let searcher = mi.create_searcher()?;
  let reader = searcher.get_index_reader();
  let mut terms = reader.terms("text")?.unwrap().iterator()?;
  let mut reuse = None;
  for (word, pos, start, end) in [("brown", 1, 6, 11), ("fox", 2, 12, 15), ("quick", 0, 0, 5)] {
    assert_eq!(word, terms.next()?.unwrap().utf8_to_string()?);
    let mut postings = terms.postings_with_flags(reuse, OFFSETS as i32)?;
    assert_eq!(0, postings.next_doc()?);
    assert_eq!(1, postings.freq()?);
    assert_eq!(pos, postings.next_position()?);
    assert_eq!(start, postings.start_offset()?);
    assert_eq!(end, postings.end_offset()?);
    reuse = Some(postings);
  }
  let searcher = mi.create_searcher()?;
  for (value, expected) in [(b"quick", 1), (b"brown", 1), (b"jumps", 0)] {
    assert_eq!(
      expected,
      searcher.count(BinaryPoint::new_exact_query("text", value)?)?
    );
  }
  Ok(())
}

#[test]
fn test_2d_points() -> Result<()> {
  let analyzer = setup();
  let mut doc = Document::new();
  for [x, y] in [[0, -100], [20, 20], [100, -100]] {
    doc.add(IntPoint::new("ints", [x, y])?);
  }
  for [x, y] in [[0, -100], [20, 20], [100, -100]] {
    doc.add(LongPoint::new("longs", [x as i64, y as i64])?);
  }
  for [x, y] in [[0, -100], [20, 20], [100, -100]] {
    doc.add(FloatPoint::new("floats", [x as f32, y as f32])?);
  }
  for [x, y] in [[0, -100], [20, 20], [100, -100]] {
    doc.add(DoublePoint::new("doubles", [x as f64, y as f64])?);
  }
  let mi = MemoryIndex::from_document(doc, &analyzer)?;
  let s = mi.create_searcher()?;
  assert_eq!(
    1,
    s.count(IntPoint::new_range_query_n("ints", [10; 2], [30; 2])?)?
  );
  assert_eq!(
    1,
    s.count(LongPoint::new_range_query_n("longs", [10; 2], [30; 2])?)?
  );
  assert_eq!(
    1,
    s.count(FloatPoint::new_range_query_n("floats", [10.; 2], [30.; 2])?)?
  );
  assert_eq!(
    1,
    s.count(DoublePoint::new_range_query_n(
      "doubles", [10.; 2], [30.; 2]
    )?)?
  );
  Ok(())
}

#[test]
fn test_multi_valued_points_sorted_correctly() -> Result<()> {
  let analyzer = setup();
  let mut doc = Document::new();
  for n in [3, 2, 1] {
    doc.add(IntPoint::new("ints", [n])?);
  }
  for n in [3, 2, 1] {
    doc.add(LongPoint::new("longs", [n as i64])?);
  }
  for n in [3, 2, 1] {
    doc.add(FloatPoint::new("floats", [n as f32])?);
  }
  for n in [3, 2, 1] {
    doc.add(DoublePoint::new("doubles", [n as f64])?);
  }
  let mi = MemoryIndex::from_document(doc, &analyzer)?;
  let s = mi.create_searcher()?;
  assert_eq!(1, s.count(IntPoint::new_set_query("ints", [2])?)?);
  assert_eq!(1, s.count(LongPoint::new_set_query("longs", [2])?)?);
  assert_eq!(1, s.count(FloatPoint::new_set_query("floats", [2.])?)?);
  assert_eq!(1, s.count(DoublePoint::new_set_query("doubles", [2.])?)?);
  Ok(())
}

#[test]
fn test_indexing_points_and_doc_values() -> Result<()> {
  let analyzer = setup();
  let mut ft = FieldType::new();
  ft.set_dimensions(1, 4)?;
  ft.set_doc_values_type(DocValuesType::Binary)?;
  ft.freeze();
  let mut doc = Document::new();
  doc.add(BinaryPoint::with_type("field", b"term", ft)?);
  let mi = MemoryIndex::from_document(doc, &analyzer)?;
  let searcher = mi.create_searcher()?;
  let reader = searcher.get_index_reader();
  assert_eq!(1, reader.get_point_values("field")?.unwrap().size()?);
  assert_eq!(
    b"term",
    reader
      .get_point_values("field")?
      .unwrap()
      .get_min_packed_value()?
      .unwrap()
      .as_ref()
  );
  assert_eq!(
    b"term",
    reader
      .get_point_values("field")?
      .unwrap()
      .get_max_packed_value()?
      .unwrap()
      .as_ref()
  );
  let mut dvs = reader.get_binary_doc_values("field")?.unwrap();
  assert_eq!(0, dvs.next_doc()?);
  assert_eq!("term", dvs.binary_value()?.utf8_to_string()?);
  Ok(())
}

#[test]
fn test_to_string_debug() -> Result<()> {
  let _analyzer = setup();
  let mut mi = MemoryIndex::with_options(true, true)?;
  let analyzer = MockPayloadAnalyzer::new();
  mi.add_field("analyzedField", "aa bb aa", &analyzer)?;
  let mut ft = FieldType::new();
  ft.set_dimensions(1, 4)?;
  ft.set_doc_values_type(DocValuesType::Binary)?;
  ft.freeze();
  mi.add_indexable_field(
    BinaryPoint::with_type("pointAndDvField", b"term", ft)?,
    &analyzer,
  )?;
  assert_eq!(
    concat!(
      "analyzedField:\n",
      "\t'[61 61]':2: [(0, 0, 2, [70 6f 73 3a 20 30]), (1, 6, 8, [70 6f 73 3a 20 32])]\n",
      "\t'[62 62]':1: [(1, 3, 5, [70 6f 73 3a 20 31])]\n",
      "\tterms=2, positions=3\n",
      "pointAndDvField:\n",
      "\tterms=0, positions=0\n",
      "\n",
      "fields=2, terms=2, positions=3"
    ),
    mi.to_string_debug()?
  );
  Ok(())
}

#[test]
fn test_stored_fields() -> Result<()> {
  let _analyzer = setup();
  let mut fields = vec![
    StoredField::from_f32("float", 1.5)?,
    StoredField::from_f32("multifloat", 2.5)?,
    StoredField::from_f32("multifloat", 3.5)?,
    StoredField::from_i64("long", 10)?,
    StoredField::from_i64("multilong", 15)?,
    StoredField::from_i64("multilong", 20)?,
    StoredField::from_f64("int", 1.7)?,
    StoredField::from_f64("multiint", 2.7)?,
    StoredField::from_f64("multiint", 2.8)?,
    StoredField::from_f64("multiint", 2.9)?,
    StoredField::from_f64("double", 3.7)?,
    StoredField::from_f64("multidouble", 4.5)?,
    StoredField::from_f64("multidouble", 4.6)?,
    StoredField::from_f64("multidouble", 4.7)?,
    StoredField::from_string("string", "foo")?,
    StoredField::from_string("multistring", "bar")?,
    StoredField::from_string("multistring", "baz")?,
    StoredField::from_binary("binary", b"bfoo")?,
    StoredField::from_binary("multibinary", b"bbar")?,
    StoredField::from_binary("multibinary", b"bbaz")?,
  ];
  fields.shuffle(&mut random());
  let mut doc = Document::new();
  for f in fields {
    doc.add(f);
  }
  let mi = MemoryIndex::from_document(doc, &StandardAnalyzer::new())?;
  let d = mi.create_searcher()?.stored_fields()?.document(0)?;
  assert_contains(&d, "long", Number::I64(10), IndexableField::numeric_value)?;
  assert_contains(&d, "int", Number::F64(1.7), IndexableField::numeric_value)?;
  assert_contains(
    &d,
    "double",
    Number::F64(3.7),
    IndexableField::numeric_value,
  )?;
  assert_contains(&d, "float", Number::F32(1.5), IndexableField::numeric_value)?;
  assert_contains(
    &d,
    "string",
    Cow::Borrowed("foo"),
    IndexableField::string_value,
  )?;
  assert_binary_contains(&d, "binary", b"bfoo")?;

  assert_multi_contains(
    &d,
    "multilong",
    &[Number::I64(15), Number::I64(20)],
    IndexableField::numeric_value,
  )?;
  assert_multi_contains(
    &d,
    "multiint",
    &[Number::F64(2.7), Number::F64(2.8), Number::F64(2.9)],
    IndexableField::numeric_value,
  )?;
  assert_multi_contains(
    &d,
    "multidouble",
    &[Number::F64(4.5), Number::F64(4.6), Number::F64(4.7)],
    IndexableField::numeric_value,
  )?;
  assert_multi_contains(
    &d,
    "multifloat",
    &[Number::F32(2.5), Number::F32(3.5)],
    IndexableField::numeric_value,
  )?;
  assert_multi_contains(
    &d,
    "multistring",
    &[Cow::Borrowed("bar"), Cow::Borrowed("baz")],
    IndexableField::string_value,
  )?;
  assert_binary_multi_contains(&d, "multibinary", &[b"bbar", b"bbaz"])
}

#[test]
fn test_knn_float_vector_only_one_vector_allowed() -> Result<()> {
  let _analyzer = setup();
  let mut doc = Document::new();
  doc.add(KnnFloatVectorField::new("knnFloatA", [1.0, 2.0])?);
  doc.add(KnnFloatVectorField::new("knnFloatA", [3.0, 4.0])?);
  assert!(matches!(
    MemoryIndex::from_document(doc, &StandardAnalyzer::new())
      .err()
      .as_ref()
      .map(LuceneError::kind),
    Some(LuceneErrorKind::IllegalArgument(_))
  ));
  Ok(())
}

#[test]
fn test_knn_float_vectors() -> Result<()> {
  let _analyzer = setup();
  let mut fields = [
    KnnFloatVectorField::new("knnFloatA", [1.0, 2.0])?,
    KnnFloatVectorField::new("knnFloatB", [3.0, 4.0, 5.0, 6.0])?,
    KnnFloatVectorField::with_similarity_function(
      "knnFloatC",
      [7.0, 8.0, 9.0],
      VectorSimilarityFunction::DotProduct,
    )?,
  ];
  let mut rng = random();
  fields.shuffle(&mut rng);
  let mut doc = Document::new();
  for field in fields {
    doc.add(field);
  }
  let mi = MemoryIndex::from_document(doc, &StandardAnalyzer::new())?;
  assert_float_vector_value(&mi, "knnFloatA", &[1.0, 2.0])?;
  assert_float_vector_value(&mi, "knnFloatB", &[3.0, 4.0, 5.0, 6.0])?;
  assert_float_vector_value(&mi, "knnFloatC", &[7.0, 8.0, 9.0])?;
  assert_float_vector_score(&mut rng, &mi, "knnFloatA", &[1.0, 1.0], 0.5)?;
  assert_float_vector_score(
    &mut rng,
    &mi,
    "knnFloatB",
    &[3.0, 3.0, 3.0, 3.0],
    0.06666667,
  )?;
  assert_float_vector_score(&mut rng, &mi, "knnFloatC", &[7.0, 7.0, 7.0], 84.5)?;
  assert!(
    mi.create_searcher()?
      .get_index_reader()
      .get_float_vector_values("knnFloatMissing")?
      .is_none()
  );
  assert!(
    mi.create_searcher()?
      .get_index_reader()
      .get_byte_vector_values("knnByteVectorValue")?
      .is_none()
  );
  Ok(())
}

#[test]
fn test_knn_byte_vector_only_one_vector_allowed() -> Result<()> {
  let _analyzer = setup();
  let mut doc = Document::new();
  doc.add(KnnByteVectorField::new("knnByteA", [1, 2])?);
  doc.add(KnnByteVectorField::new("knnByteA", [3, 4])?);
  assert!(matches!(
    MemoryIndex::from_document(doc, &StandardAnalyzer::new())
      .err()
      .as_ref()
      .map(LuceneError::kind),
    Some(LuceneErrorKind::IllegalArgument(_))
  ));
  Ok(())
}

#[test]
fn test_knn_byte_vectors() -> Result<()> {
  let _analyzer = setup();
  let mut fields = [
    KnnByteVectorField::new("knnByteA", [1, 2])?,
    KnnByteVectorField::new("knnByteB", [3, 4, 5, 6])?,
    KnnByteVectorField::with_similarity_function(
      "knnByteC",
      [7, 8, 9],
      VectorSimilarityFunction::DotProduct,
    )?,
  ];
  let mut rng = random();
  fields.shuffle(&mut rng);
  let mut doc = Document::new();
  for field in fields {
    doc.add(field);
  }
  let mi = MemoryIndex::from_document(doc, &StandardAnalyzer::new())?;
  assert_byte_vector_value(&mi, "knnByteA", &[1, 2])?;
  assert_byte_vector_value(&mi, "knnByteB", &[3, 4, 5, 6])?;
  assert_byte_vector_value(&mi, "knnByteC", &[7, 8, 9])?;
  assert_byte_vector_score(&mut rng, &mi, "knnByteA", &[1, 1], 0.5)?;
  assert_byte_vector_score(&mut rng, &mi, "knnByteB", &[3, 3, 3, 3], 0.06666667)?;
  assert_byte_vector_score(&mut rng, &mi, "knnByteC", &[7, 7, 7], 0.501709)?;
  assert!(
    mi.create_searcher()?
      .get_index_reader()
      .get_byte_vector_values("knnByteMissing")?
      .is_none()
  );
  assert!(
    mi.create_searcher()?
      .get_index_reader()
      .get_float_vector_values("knnFloatVectorValue")?
      .is_none()
  );
  Ok(())
}

fn assert_float_vector_value(mi: &MemoryIndex, name: &str, expected: &[f32]) -> Result<()> {
  let values = mi
    .create_searcher()?
    .get_index_reader()
    .get_float_vector_values(name)?
    .unwrap();
  let mut it = values.iterator()?;
  assert_eq!(0, it.next_doc()?);
  let actual = values.vector_value(0)?;
  let actual: &[f32] = actual.as_ref();
  assert_eq!(expected.len(), actual.len());
  for (&expected, &actual) in expected.iter().zip(actual) {
    assert!((expected - actual).abs() <= 1e-6);
  }
  assert_eq!(NO_MORE_DOCS, it.next_doc()?);
  Ok(())
}

fn assert_float_vector_score(
  rng: &mut rand::rngs::StdRng,
  mi: &MemoryIndex,
  name: &str,
  query: &[f32],
  expected: f32,
) -> Result<()> {
  let values = mi
    .create_searcher()?
    .get_index_reader()
    .get_float_vector_values(name)?
    .unwrap();
  if rng.random::<bool>() {
    values.iterator()?.next_doc()?;
  }
  let mut scorer = values.scorer(query)?.unwrap();
  assert_eq!(0, scorer.next_doc()?);
  assert_eq!(expected, scorer.score()?);
  assert_eq!(NO_MORE_DOCS, scorer.next_doc()?);
  Ok(())
}

fn assert_byte_vector_value(mi: &MemoryIndex, name: &str, expected: &[u8]) -> Result<()> {
  let values = mi
    .create_searcher()?
    .get_index_reader()
    .get_byte_vector_values(name)?
    .unwrap();
  let mut it = values.iterator()?;
  assert_eq!(0, it.next_doc()?);
  assert_eq!(expected, values.vector_value(0)?.as_ref());
  assert_eq!(NO_MORE_DOCS, it.next_doc()?);
  Ok(())
}

fn assert_byte_vector_score(
  rng: &mut rand::rngs::StdRng,
  mi: &MemoryIndex,
  name: &str,
  query: &[u8],
  expected: f32,
) -> Result<()> {
  let values = mi
    .create_searcher()?
    .get_index_reader()
    .get_byte_vector_values(name)?
    .unwrap();
  if rng.random::<bool>() {
    values.iterator()?.next_doc()?;
  }
  let mut scorer = values.scorer(query)?.unwrap();
  assert_eq!(0, scorer.next_doc()?);
  assert_eq!(expected, scorer.score()?);
  assert_eq!(NO_MORE_DOCS, scorer.next_doc()?);
  Ok(())
}

fn assert_contains<'a, T, F>(doc: &'a Document, field: &str, expected: T, value: F) -> Result<()>
where
  T: PartialEq + std::fmt::Debug,
  F: Fn(&'a DocumentField) -> Result<Option<T>>,
{
  assert!(doc.get_field(field).is_some());
  let fields = doc.get_fields_with_name(field);
  assert_eq!(1, fields.len());
  assert_eq!(Some(expected), value(fields[0])?);
  Ok(())
}

fn assert_binary_contains(doc: &Document, field: &str, expected: &[u8]) -> Result<()> {
  assert!(doc.get_field(field).is_some());
  let fields = doc.get_fields_with_name(field);
  assert_eq!(1, fields.len());
  assert_eq!(expected, fields[0].binary_value()?.unwrap().as_byte_slice());
  Ok(())
}

fn assert_multi_contains<'a, T, F>(
  doc: &'a Document,
  field: &str,
  expected: &[T],
  value: F,
) -> Result<()>
where
  T: PartialEq,
  F: Fn(&'a DocumentField) -> Result<Option<T>>,
{
  assert!(doc.get(field)?.is_some());
  let fields = doc.get_fields_with_name(field);
  assert_eq!(expected.len(), fields.len());
  for f in fields {
    let actual = value(f)?.unwrap();
    assert!(array_contains(expected, &actual));
  }
  Ok(())
}

fn assert_binary_multi_contains(doc: &Document, field: &str, expected: &[&[u8]]) -> Result<()> {
  let fields = doc.get_fields_with_name(field);
  assert_eq!(expected.len(), fields.len());
  for f in fields {
    let actual = f.binary_value()?.unwrap();
    assert!(array_binary_contains(expected, actual.as_byte_slice()));
  }
  Ok(())
}

fn array_contains<T: PartialEq>(array: &[T], value: &T) -> bool {
  array.contains(value)
}

fn array_binary_contains(array: &[&[u8]], value: &[u8]) -> bool {
  array.contains(&value)
}

#[test]
fn test_integer_numeric_doc_value() -> Result<()> {
  let _analyzer = setup();
  // MemoryIndex used to fail when doc values were enabled and numeric_value()
  // supplied a 32-bit integer (Number::I32), as it does for IntField.
  let mut ft = FieldType::new();
  ft.set_doc_values_type(DocValuesType::Numeric)?;
  ft.freeze();
  let mut multi_ft = FieldType::new();
  multi_ft.set_doc_values_type(DocValuesType::SortedNumeric)?;
  multi_ft.freeze();
  let mut doc = Document::new();
  doc.add(Field::new("field", 35, ft));
  doc.add(Field::new("multi_field", 42, multi_ft));
  doc.add(IntField::new("int_field", 50, Store::No)?);
  let index = MemoryIndex::from_document_without_analyzer(doc)?;
  let searcher = index.create_searcher()?;
  let reader = searcher.get_index_reader();
  let mut ndv = reader.get_numeric_doc_values("field")?.unwrap();
  assert!(ndv.advance_exact(0)?);
  assert_eq!(35, ndv.long_value()?);
  for (name, expected) in [("multi_field", 42), ("int_field", 50)] {
    let mut sndv = reader.get_sorted_numeric_doc_values(name)?.unwrap();
    assert!(sndv.advance_exact(0)?);
    assert_eq!(1, sndv.doc_value_count()?);
    assert_eq!(expected, sndv.next_value()?);
  }
  Ok(())
}

struct MockIndexableField<'a> {
  field: &'a str,
  value: BytesRef<Vec<u8>>,
  field_type: &'a FieldType,
}

impl std::fmt::Display for MockIndexableField<'_> {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.write_str(self.field)
  }
}

impl IndexableField for MockIndexableField<'_> {
  fn name(&self) -> &str {
    self.field
  }
  type FieldType<'a>
    = &'a FieldType
  where
    Self: 'a;
  fn field_type(&self) -> &FieldType {
    self.field_type
  }
  fn token_stream<'a, A: Analyzer>(
    &'a mut self,
    _: &'a A,
    _: &'a mut Option<ReusedIndexingTokenStream>,
  ) -> Result<IndexingTokenStream<'a>> {
    Ok(None)
  }
  fn binary_value(&self) -> Result<Option<BinaryValueEnum<'_>>> {
    Ok(Some((&self.value).into()))
  }
  fn take_binary_value(&mut self) -> Result<Option<BytesRef<Vec<u8>>>> {
    Ok(Some(self.value.clone()))
  }
  fn string_value(&self) -> Result<Option<Cow<'_, str>>> {
    Ok(None)
  }
  fn take_string_value(&mut self) -> Result<Option<String>> {
    Ok(None)
  }
  fn take_reader_value(&mut self) -> Result<Option<ReaderEnum>> {
    Ok(None)
  }
  fn numeric_value(&self) -> Result<Option<Number>> {
    Ok(None)
  }
  type StoredValue<'a>
    = &'a FieldDataEnum
  where
    Self: 'a;
  fn stored_value(&self) -> Result<Option<Self::StoredValue<'_>>> {
    Ok(None)
  }
  fn invertable_type(&self) -> &InvertableType {
    &InvertableType::BINARY
  }
}

#[test]
fn test_keyword_without_token_stream() -> Result<()> {
  let _analyzer = setup();
  let mut legal_field_types = Vec::new();
  for (omit_norms, vectors) in [(false, false), (true, false), (false, true)] {
    for options in [IndexOptions::Docs, IndexOptions::DocsAndFreqs] {
      let mut ft = FieldType::new();
      ft.set_tokenized(false)?;
      ft.set_index_options(options)?;
      ft.set_omit_norms(omit_norms)?;
      ft.set_store_term_vectors(vectors)?;
      ft.freeze();
      legal_field_types.push(ft);
    }
  }
  for ft in &legal_field_types {
    let fields = [(); 2].map(|_| MockIndexableField {
      field: "field",
      value: BytesRef::from("a"),
      field_type: ft,
    });
    let index = MemoryIndex::from_document_without_analyzer(fields)?;
    let searcher = index.create_searcher()?;
    let reader = searcher.get_index_reader();
    {
      let terms = reader.terms("field")?.unwrap();
      assert_eq!(1, terms.get_sum_doc_freq()?);
      assert_eq!(2, terms.get_sum_total_term_freq()?);
      let mut it = terms.iterator()?;
      assert!(it.seek_exact(&BytesRef::from("a"))?);
      let mut pe = it.postings_with_flags(None, ALL as i32)?;
      assert_eq!(0, pe.next_doc()?);
      assert_eq!(2, pe.freq()?);
      assert_eq!(0, pe.next_position()?);
      assert_eq!(1, pe.next_position()?);
      assert_eq!(NO_MORE_DOCS, pe.next_doc()?);
    }
    if ft.store_term_vectors() {
      let terms = reader
        .term_vectors()?
        .get(0)?
        .unwrap()
        .terms("field")?
        .unwrap();
      assert_eq!(1, terms.get_sum_doc_freq()?);
      assert_eq!(2, terms.get_sum_total_term_freq()?);
      let mut it = terms.iterator()?;
      assert!(it.seek_exact(&BytesRef::from("a"))?);
      let mut pe = it.postings_with_flags(None, ALL as i32)?;
      assert_eq!(0, pe.next_doc()?);
      assert_eq!(2, pe.freq()?);
      assert_eq!(0, pe.next_position()?);
      assert_eq!(1, pe.next_position()?);
      assert_eq!(NO_MORE_DOCS, pe.next_doc()?);
    }
  }
  Ok(())
}
