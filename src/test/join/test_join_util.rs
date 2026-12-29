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
use crate::core::document::document::Document;
use crate::core::document::double_doc_values_field::DoubleDocValuesField;
use crate::core::document::double_point::DoublePoint;
use crate::core::document::field::Store;
use crate::core::document::field_type::FieldType;
use crate::core::document::float_doc_values_field::FloatDocValuesField;
use crate::core::document::float_point::FloatPoint;
use crate::core::document::int_point::IntPoint;
use crate::core::document::long_point::LongPoint;
use crate::core::document::numeric_doc_values_field::NumericDocValuesField;
use crate::core::document::sorted_doc_values_field::SortedDocValuesField;
use crate::core::document::sorted_numeric_doc_values_field::SortedNumericDocValuesField;
use crate::core::document::sorted_set_doc_values_field::SortedSetDocValuesField;
use crate::core::document::string_field::StringField;
use crate::core::document::text_field::TextField;
use crate::core::index::directory_reader;
use crate::core::index::doc_values::{DocValues, EmptySorted, Sorted, SortedSet};
use crate::core::index::doc_values_iterator::DocValuesIterator;
use crate::core::index::index_reader::{Identity, IndexReader};
use crate::core::index::index_reader_context::{IRCLeafReader, IRCNDV, IndexReaderContext};
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::multi_terms::{get_term_postings_enum_with_flag, get_terms};
use crate::core::index::no_merge_policy::NoMergePolicy;
use crate::core::index::numeric_doc_values::NumericDocValues;
use crate::core::index::ordinal_map::OrdinalMap;
use crate::core::index::postings_enum::NONE;
use crate::core::index::sorted_doc_values::SortedDocValues;
use crate::core::index::sorted_set_doc_values::SortedSetDocValues;
use crate::core::index::stored_fields::StoredFields;
use crate::core::index::term::Term;
use crate::core::index::terms::Terms;
use crate::core::index::terms_enum::TermsEnum;
use crate::core::index::{BytesRef, BytesRefValue};
use crate::core::search::approximation_disi::{ApproximationBitSetAccess, ApproximationDISI};
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder;
use crate::core::search::boost_query::BoostQuery;
use crate::core::search::collector::Collector;
use crate::core::search::collector_manager::CollectorManager;
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions, EmptyDISI, NO_MORE_DOCS,
};
use crate::core::search::dummy::dummy_scorable::DummyScorable;
use crate::core::search::explanation::Explanation;
use crate::core::search::field_exists_query::{FieldExistsQuery, FieldExistsWeight};
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::leaf_collector::{LeafCollector, LeafCollectorEnum2};
use crate::core::search::match_all_docs_query::MatchAllDocsQuery;
use crate::core::search::match_no_docs_query::MatchNoDocsQuery;
use crate::core::search::multi_collector;
use crate::core::search::query::{Query, QueryBase, QueryRef, QueryWeightSsScorer};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::scorable::{FixedScore, Scorable};
use crate::core::search::score_doc::ScoreDoc;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer::{Scorer, TwoPhaseState};
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::simple_collector::SimpleCollector;
use crate::core::search::sort_field::SortFieldType;
use crate::core::search::term_query::TermQuery;
use crate::core::search::top_docs::TopDocs;
use crate::core::search::top_docs_collector::TopDocsCollector;
use crate::core::search::top_score_doc_collector_manager::TopScoreDocCollectorManager;
use crate::core::search::total_hits::{Relation, TotalHits};
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::search::weight::{DefaultScorerSupplier, Weight};
use crate::core::store::directory::DirEnum;
use crate::core::util::HasIdentity;
use crate::core::util::accountable::Accountable;
use crate::core::util::bit_set::BitSet;
use crate::core::util::bit_set_iterator::BitSetIterator;
use crate::core::util::close::CloseableRef;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::fixed_bit_set::FixedBitSet;
use crate::core::util::io_utils::IOUtils;
use crate::core::util::packed::PackedInts;
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use crate::core::util::sparse_fixed_bit_set::SparseFixedBitSet;
use crate::join::{JoinUtil, ScoreMode as JoinScoreMode};
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::analysis::mock_tokenizer;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::query_utils::QueryUtils;
use crate::test_framework::core::util::lucene_test_case::{
  at_least, new_directory_shared, new_index_writer_config, new_index_writer_config_with_analyzer,
  new_log_merge_policy, new_merge_policy_with_mock_mp, new_searcher, new_searcher_with_reader,
  new_string_field, new_text_field, random,
};
use crate::test_framework::core::util::test_util::TestUtil;
use crate::test_framework::core::util::{DefaultCRReader, DefaultIndexSearchCR};
use rand::prelude::{IndexedRandom, SliceRandom};
use rand::{Rng, RngExt};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::{Display, Formatter};
use std::hash::{Hash, Hasher};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestJoinUtil;

#[test]
fn test_simple() -> Result<()> {
  let mut random = random();
  let id_field = "id";
  let to_field = "productId";

  let dir = new_directory_shared(&mut random)?;
  let analyzer = MockAnalyzer::new(&mut random);
  let mut iwc = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
  iwc.set_merge_policy(new_log_merge_policy(&mut random)?);
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);

  // 0
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    "description",
    "random text",
    Store::No,
  )?);
  doc.add(TextField::from_string("name", "name1", Store::No)?);
  doc.add(TextField::from_string(id_field, "1", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("1"),
  ));
  w.add_document(&mut random, doc)?;

  // 1
  let mut doc = Document::new();
  doc.add(TextField::from_string("price", "10.0", Store::No)?);
  doc.add(TextField::from_string(id_field, "2", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("2"),
  ));
  doc.add(TextField::from_string(to_field, "1", Store::No)?);
  doc.add(SortedDocValuesField::new(
    to_field,
    BytesRef::from_string("1"),
  ));
  w.add_document(&mut random, doc)?;

  // 2
  let mut doc = Document::new();
  doc.add(TextField::from_string("price", "20.0", Store::No)?);
  doc.add(TextField::from_string(id_field, "3", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("3"),
  ));
  doc.add(TextField::from_string(to_field, "1", Store::No)?);
  doc.add(SortedDocValuesField::new(
    to_field,
    BytesRef::from_string("1"),
  ));
  w.add_document(&mut random, doc)?;

  // 3
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    "description",
    "more random text",
    Store::No,
  )?);
  doc.add(TextField::from_string("name", "name2", Store::No)?);
  doc.add(TextField::from_string(id_field, "4", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("4"),
  ));
  w.add_document(&mut random, doc)?;
  w.commit(&mut random)?;

  // 4
  let mut doc = Document::new();
  doc.add(TextField::from_string("price", "10.0", Store::No)?);
  doc.add(TextField::from_string(id_field, "5", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("5"),
  ));
  doc.add(TextField::from_string(to_field, "4", Store::No)?);
  doc.add(SortedDocValuesField::new(
    to_field,
    BytesRef::from_string("4"),
  ));
  w.add_document(&mut random, doc)?;

  // 5
  let mut doc = Document::new();
  doc.add(TextField::from_string("price", "20.0", Store::No)?);
  doc.add(TextField::from_string(id_field, "6", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("6"),
  ));
  doc.add(TextField::from_string(to_field, "4", Store::No)?);
  doc.add(SortedDocValuesField::new(
    to_field,
    BytesRef::from_string("4"),
  ));
  w.add_document(&mut random, doc)?;

  let index_searcher = new_searcher_with_reader(w.get_reader(&mut random)?)?;
  w.close(&mut random)?;

  // Search for product
  let join_query = JoinUtil::create_join_query(
    id_field,
    false,
    to_field,
    TermQuery::new(Term::from_text("name", "name2")),
    &index_searcher,
    JoinScoreMode::None,
  )?;

  let result = index_searcher.search(join_query, 10)?;
  assert_eq!(2, result.total_hits.value());
  assert_eq!(4, result.score_docs[0].doc);
  assert_eq!(5, result.score_docs[1].doc);

  let join_query = JoinUtil::create_join_query(
    id_field,
    false,
    to_field,
    TermQuery::new(Term::from_text("name", "name1")),
    &index_searcher,
    JoinScoreMode::None,
  )?;
  let result = index_searcher.search(join_query, 10)?;
  assert_eq!(2, result.total_hits.value());
  assert_eq!(1, result.score_docs[0].doc);
  assert_eq!(2, result.score_docs[1].doc);

  // Search for offer
  let join_query = JoinUtil::create_join_query(
    to_field,
    false,
    id_field,
    TermQuery::new(Term::from_text("id", "5")),
    &index_searcher,
    JoinScoreMode::None,
  )?;
  let result = index_searcher.search(join_query, 10)?;
  assert_eq!(1, result.total_hits.value());
  assert_eq!(3, result.score_docs[0].doc);

  index_searcher.get_index_reader().close()?;
  dir.close()
}

#[test]
fn test_simple_ordinals_join() -> Result<()> {
  let mut random = random();
  let id_field = "id";
  let product_id_field = "productId";
  // A field indicating to what type a document belongs, which is then used to distinguish between
  // documents during joining.
  let type_field = "type";
  // A single sorted doc values field that holds the join values for all document types.
  // Typically during indexing a schema will automatically create this field with the values
  let join_field = format!("{id_field}{product_id_field}");

  let dir = new_directory_shared(&mut random)?;
  let analyzer = MockAnalyzer::new(&mut random);
  let mut iwc = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
  iwc.set_merge_policy(NoMergePolicy::default());
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);

  // 0
  let mut doc = Document::new();
  doc.add(TextField::from_string(id_field, "1", Store::No)?);
  doc.add(TextField::from_string(type_field, "product", Store::No)?);
  doc.add(TextField::from_string(
    "description",
    "random text",
    Store::No,
  )?);
  doc.add(TextField::from_string("name", "name1", Store::No)?);
  doc.add(SortedDocValuesField::new(
    join_field.clone(),
    BytesRef::from_string("1"),
  ));
  w.add_document(&mut random, doc)?;

  // 1
  let mut doc = Document::new();
  doc.add(TextField::from_string(product_id_field, "1", Store::No)?);
  doc.add(TextField::from_string(type_field, "price", Store::No)?);
  doc.add(TextField::from_string("price", "10.0", Store::No)?);
  doc.add(SortedDocValuesField::new(
    join_field.clone(),
    BytesRef::from_string("1"),
  ));
  w.add_document(&mut random, doc)?;

  // 2
  let mut doc = Document::new();
  doc.add(TextField::from_string(product_id_field, "1", Store::No)?);
  doc.add(TextField::from_string(type_field, "price", Store::No)?);
  doc.add(TextField::from_string("price", "20.0", Store::No)?);
  doc.add(SortedDocValuesField::new(
    join_field.clone(),
    BytesRef::from_string("1"),
  ));
  w.add_document(&mut random, doc)?;

  // 3
  let mut doc = Document::new();
  doc.add(TextField::from_string(id_field, "2", Store::No)?);
  doc.add(TextField::from_string(type_field, "product", Store::No)?);
  doc.add(TextField::from_string(
    "description",
    "more random text",
    Store::No,
  )?);
  doc.add(TextField::from_string("name", "name2", Store::No)?);
  doc.add(SortedDocValuesField::new(
    join_field.clone(),
    BytesRef::from_string("2"),
  ));
  w.add_document(&mut random, doc)?;
  w.commit(&mut random)?;

  // 4
  let mut doc = Document::new();
  doc.add(TextField::from_string(product_id_field, "2", Store::No)?);
  doc.add(TextField::from_string(type_field, "price", Store::No)?);
  doc.add(TextField::from_string("price", "10.0", Store::No)?);
  doc.add(SortedDocValuesField::new(
    join_field.clone(),
    BytesRef::from_string("2"),
  ));
  w.add_document(&mut random, doc)?;

  // 5
  let mut doc = Document::new();
  doc.add(TextField::from_string(product_id_field, "2", Store::No)?);
  doc.add(TextField::from_string(type_field, "price", Store::No)?);
  doc.add(TextField::from_string("price", "20.0", Store::No)?);
  doc.add(SortedDocValuesField::new(
    join_field.clone(),
    BytesRef::from_string("2"),
  ));
  w.add_document(&mut random, doc)?;

  let index_searcher = new_searcher_with_reader(w.get_reader(&mut random)?)?;
  w.close(&mut random)?;

  let mut values = Vec::with_capacity(index_searcher.get_leaf_contexts()?.len());
  for leaf in index_searcher.get_leaf_contexts()? {
    let leaf_reader = leaf.reader();
    values.push(DocValues::get_sorted(leaf_reader, &join_field)?);
  }
  let ordinal_map = Arc::new(OrdinalMap::build_from_sorted(
    None,
    &mut values,
    PackedInts::DEFAULT,
  )?);

  let to_query = TermQuery::new(Term::from_text(type_field, "price"));
  let from_query = TermQuery::new(Term::from_text("name", "name2"));
  // Search for product and return prices
  let join_query = JoinUtil::create_join_query_global_ordinals(
    &join_field,
    from_query,
    to_query.clone(),
    &index_searcher,
    JoinScoreMode::None,
    Some(ordinal_map.clone()),
  )?;
  let result = index_searcher.search(join_query, 10)?;
  assert_eq!(2, result.total_hits.value());
  assert_eq!(4, result.score_docs[0].doc);
  assert_eq!(5, result.score_docs[1].doc);

  let from_query = TermQuery::new(Term::from_text("name", "name1"));
  let join_query = JoinUtil::create_join_query_global_ordinals(
    &join_field,
    from_query,
    to_query,
    &index_searcher,
    JoinScoreMode::None,
    Some(ordinal_map.clone()),
  )?;
  let result = index_searcher.search(join_query, 10)?;
  assert_eq!(2, result.total_hits.value());
  assert_eq!(1, result.score_docs[0].doc);
  assert_eq!(2, result.score_docs[1].doc);

  // Search for prices and return products
  let from_query = TermQuery::new(Term::from_text("price", "20.0"));
  let to_query = TermQuery::new(Term::from_text(type_field, "product"));
  let join_query = JoinUtil::create_join_query_global_ordinals(
    &join_field,
    from_query,
    to_query,
    &index_searcher,
    JoinScoreMode::None,
    Some(ordinal_map),
  )?;
  let result = index_searcher.search(join_query, 10)?;
  assert_eq!(2, result.total_hits.value());
  assert_eq!(0, result.score_docs[0].doc);
  assert_eq!(3, result.score_docs[1].doc);

  index_searcher.get_index_reader().close()?;
  dir.close()
}

#[test]
fn test_ordinals_join_explain_no_matches() -> Result<()> {
  let mut random = random();
  let id_field = "id";
  let product_id_field = "productId";
  // A field indicating to what type a document belongs, which is then used to distinguish between
  // documents during joining.
  let type_field = "type";
  // A single sorted doc values field that holds the join values for all document types.
  // Typically during indexing a schema will automatically create this field with the values
  let join_field = format!("{id_field}{product_id_field}");

  let dir = new_directory_shared(&mut random)?;
  let analyzer = MockAnalyzer::new(&mut random);
  let mut iwc = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
  iwc.set_merge_policy(NoMergePolicy::default());
  let w = IndexWriter::new(dir.clone(), iwc)?;

  // 0
  let mut doc = Document::new();
  doc.add(TextField::from_string(id_field, "1", Store::No)?);
  doc.add(TextField::from_string(type_field, "product", Store::No)?);
  doc.add(TextField::from_string(
    "description",
    "random text",
    Store::No,
  )?);
  doc.add(TextField::from_string("name", "name1", Store::No)?);
  doc.add(SortedDocValuesField::new(
    join_field.clone(),
    BytesRef::from_string("1"),
  ));
  w.add_document(doc)?;

  // 1
  let mut doc = Document::new();
  doc.add(TextField::from_string(id_field, "2", Store::No)?);
  doc.add(TextField::from_string(type_field, "product", Store::No)?);
  doc.add(TextField::from_string(
    "description",
    "random text",
    Store::No,
  )?);
  doc.add(TextField::from_string("name", "name2", Store::No)?);
  doc.add(SortedDocValuesField::new(
    join_field.clone(),
    BytesRef::from_string("2"),
  ));
  w.add_document(doc)?;

  // 2
  let mut doc = Document::new();
  doc.add(TextField::from_string(product_id_field, "1", Store::No)?);
  doc.add(TextField::from_string(type_field, "price", Store::No)?);
  doc.add(TextField::from_string("price", "10.0", Store::No)?);
  doc.add(SortedDocValuesField::new(
    join_field.clone(),
    BytesRef::from_string("1"),
  ));
  w.add_document(doc)?;

  // 3
  let mut doc = Document::new();
  doc.add(TextField::from_string(product_id_field, "2", Store::No)?);
  doc.add(TextField::from_string(type_field, "price", Store::No)?);
  doc.add(TextField::from_string("price", "20.0", Store::No)?);
  doc.add(SortedDocValuesField::new(
    join_field.clone(),
    BytesRef::from_string("1"),
  ));
  w.add_document(doc)?;

  if random.random() {
    w.flush()?;
  }

  // 4
  let mut doc = Document::new();
  doc.add(TextField::from_string(product_id_field, "3", Store::No)?);
  doc.add(TextField::from_string(type_field, "price", Store::No)?);
  doc.add(TextField::from_string("price", "5.0", Store::No)?);
  doc.add(SortedDocValuesField::new(
    join_field.clone(),
    BytesRef::from_string("2"),
  ));
  w.add_document(doc)?;

  // 5
  let mut doc = Document::new();
  doc.add(TextField::from_string("field", "value", Store::No)?);
  w.add_document(doc)?;

  let r = directory_reader::open_from_writer(&w)?;
  let index_searcher = new_searcher_with_reader(r)?;
  let mut values = Vec::with_capacity(index_searcher.get_leaf_contexts()?.len());
  for leaf in index_searcher.get_leaf_contexts()? {
    let leaf_reader = leaf.reader();
    values.push(DocValues::get_sorted(leaf_reader, &join_field)?);
  }
  let ordinal_map = Arc::new(OrdinalMap::build_from_sorted(
    None,
    &mut values,
    PackedInts::DEFAULT,
  )?);

  let to_query = TermQuery::new(Term::from_text("price", "5.0"));
  let from_query = TermQuery::new(Term::from_text("name", "name2"));

  for &score_mode in JoinScoreMode::values() {
    let join_query = JoinUtil::create_join_query_global_ordinals(
      &join_field,
      from_query.clone(),
      to_query.clone(),
      &index_searcher,
      score_mode,
      Some(ordinal_map.clone()),
    )?;
    let result = index_searcher.search(join_query.clone(), 10)?;
    assert_eq!(1, result.total_hits.value());
    assert_eq!(4, result.score_docs[0].doc); // doc with price: 5.0
    let explanation = index_searcher.explain(join_query.clone(), 4)?;
    assert!(explanation.is_match());
    assert_eq!(explanation.get_description(), "A match, join value 2");

    let explanation = index_searcher.explain(join_query.clone(), 3)?;
    assert!(!explanation.is_match());
    assert_eq!(explanation.get_description(), "Not a match, join value 1");

    let explanation = index_searcher.explain(join_query, 5)?;
    assert!(!explanation.is_match());
    assert_eq!(explanation.get_description(), "Not a match");
  }

  w.close()?;
  index_searcher.get_index_reader().close()?;
  dir.close()
}

#[test]
fn test_random_ordinals_join() -> Result<()> {
  let mut random = random();
  let mut field_types = HashMap::new();
  let context = create_context(&mut random, 128, false, true, &mut field_types)?;
  let search_iters = at_least(&mut random, 1);
  let index_searcher = &context.searcher;
  let verbose = cfg!(feature = "test_log_verbose");
  for i in 0..search_iters {
    if verbose {
      println!("search iter={i}");
    }
    let r = random.random_range(0..context.random_unique_values.len());
    let from = context.random_from[r];
    let random_value = &context.random_unique_values[r];
    let expected_result = create_expected_result(
      random_value,
      from,
      index_searcher.get_index_reader(),
      &context,
    )?;

    let actual_query = TermQuery::new(Term::from_text("value", random_value));
    if verbose {
      println!("actualQuery={}", actual_query.to_string("")?);
    }
    let score_mode = JoinScoreMode::values()[random.random_range(0..JoinScoreMode::values().len())];
    if verbose {
      println!("scoreMode={score_mode:?}");
    }

    let join_query = if from {
      let mut from_query = Builder::new();
      from_query.add(
        TermQuery::new(Term::from_text("type", "from")),
        Occur::Filter,
      )?;
      from_query.add(actual_query, Occur::Must)?;
      let to_query = TermQuery::new(Term::from_text("type", "to"));
      JoinUtil::create_join_query_global_ordinals(
        "join_field",
        from_query.build(),
        to_query,
        index_searcher,
        score_mode,
        context.ordinal_map.clone(),
      )?
    } else {
      let mut from_query = Builder::new();
      from_query.add(TermQuery::new(Term::from_text("type", "to")), Occur::Filter)?;
      from_query.add(actual_query, Occur::Must)?;
      let to_query = TermQuery::new(Term::from_text("type", "from"));
      JoinUtil::create_join_query_global_ordinals(
        "join_field",
        from_query.build(),
        to_query,
        index_searcher,
        score_mode,
        context.ordinal_map.clone(),
      )?
    };
    if verbose {
      println!("joinQuery={}", join_query.to_string("")?);
    }

    let mut actual_result = FixedBitSet::new(index_searcher.get_index_reader().max_doc()? as usize);
    let mut top_score_doc_collector =
      TopScoreDocCollectorManager::new(10, i32::MAX as usize)?.new_collector()?;
    let mut bit_set_collector = BitSetCollector::new(&mut actual_result);
    index_searcher.search_with_collector(
      join_query.clone(),
      &mut multi_collector::wrap([
        Some(JoinCollector::BitSet(&mut bit_set_collector)),
        Some(JoinCollector::TopScore(&mut top_score_doc_collector)),
      ])?,
    )?;

    assert_bit_set(&expected_result, &actual_result, index_searcher)?;

    let expected_top_docs = create_expected_top_docs(random_value, from, score_mode, &context);
    let actual_top_docs = top_score_doc_collector.top_docs()?;
    assert_top_docs(
      &expected_top_docs,
      &actual_top_docs,
      score_mode,
      index_searcher,
      &join_query,
    )?;
  }
  context.close()
}

#[test]
fn test_min_max_score() -> Result<()> {
  let mut random = random();
  let price_field = "price";
  let price_query = numeric_doc_values_score_query(price_field);

  let dir = new_directory_shared(&mut random)?;
  let analyzer = MockAnalyzer::with_automaton(&mut random, mock_tokenizer::KEYWORD.clone(), false);
  let mut iwc = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
  iwc.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
  let iw = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);

  let mut lowest_scores_per_parent = HashMap::new();
  let mut highest_scores_per_parent = HashMap::new();
  let num_parents = random.random_range(16..=64);
  for p in 0..num_parents {
    let parent_id = p.to_string();
    let mut parent_doc = Document::new();
    parent_doc.add(StringField::from_string(
      "id",
      parent_id.as_str(),
      Store::Yes,
    )?);
    parent_doc.add(StringField::from_string("type", "to", Store::No)?);
    parent_doc.add(SortedDocValuesField::new(
      "join_field",
      BytesRef::from_string(&parent_id),
    ));
    iw.add_document(&mut random, parent_doc)?;
    let num_children = random.random_range(2..=16);
    let mut lowest = i32::MAX;
    let mut highest = i32::MIN;
    for c in 0..num_children {
      let child_id = (p + c).to_string();
      let mut child_doc = Document::new();
      child_doc.add(StringField::from_string("id", child_id, Store::Yes)?);
      child_doc.add(StringField::from_string("type", "from", Store::No)?);
      child_doc.add(SortedDocValuesField::new(
        "join_field",
        BytesRef::from_string(&parent_id),
      ));
      let price = random.random_range(0..1000);
      child_doc.add(NumericDocValuesField::new(price_field, i64::from(price)));
      iw.add_document(&mut random, child_doc)?;
      lowest = lowest.min(price);
      highest = highest.max(price);
    }
    lowest_scores_per_parent.insert(parent_id.clone(), lowest as f32);
    highest_scores_per_parent.insert(parent_id, highest as f32);
  }
  iw.close(&mut random)?;

  let searcher = new_searcher_with_reader(directory_reader::open(dir.clone())?)?;
  let mut values = Vec::with_capacity(searcher.get_leaf_contexts()?.len());
  for leaf_context in searcher.get_leaf_contexts()? {
    values.push(DocValues::get_sorted(leaf_context.reader(), "join_field")?);
  }
  let ordinal_map = Arc::new(OrdinalMap::build_from_sorted(
    None,
    &mut values,
    PackedInts::DEFAULT,
  )?);
  let mut from_query = Builder::new();
  from_query.add(price_query, Occur::Must)?;
  let to_query = TermQuery::new(Term::from_text("type", "to"));
  let join_query = JoinUtil::create_join_query_global_ordinals(
    "join_field",
    from_query.clone().build(),
    to_query.clone(),
    &searcher,
    JoinScoreMode::Min,
    Some(ordinal_map.clone()),
  )?;
  let top_docs = searcher.search(join_query.clone(), num_parents)?;
  assert_eq!(num_parents, top_docs.total_hits.value());
  for score_doc in &top_docs.score_docs {
    let document = searcher.stored_fields()?.document(score_doc.doc)?;
    let id = document.get("id")?.unwrap();
    assert_eq!(lowest_scores_per_parent[id.as_ref()], score_doc.score);
  }
  check_boost(join_query, &searcher)?;

  let join_query = JoinUtil::create_join_query_global_ordinals(
    "join_field",
    from_query.build(),
    to_query,
    &searcher,
    JoinScoreMode::Max,
    Some(ordinal_map),
  )?;
  let top_docs = searcher.search(join_query.clone(), num_parents)?;
  assert_eq!(num_parents, top_docs.total_hits.value());
  for score_doc in &top_docs.score_docs {
    let document = searcher.stored_fields()?.document(score_doc.doc)?;
    let id = document.get("id")?.unwrap();
    assert_eq!(highest_scores_per_parent[id.as_ref()], score_doc.score);
  }
  check_boost(join_query, &searcher)?;

  searcher.get_index_reader().close()?;
  dir.close()
}

// FunctionQuery would be helpful, but join module doesn't depend on queries module.
pub(crate) fn numeric_doc_values_score_query(field: &str) -> Query {
  NumericDocValuesScoreQuery {
    field_query: FieldExistsQuery::new(field),
    id: Identity::new(),
  }
  .into()
}

#[derive(Clone, Debug)]
pub struct NumericDocValuesScoreQuery {
  field_query: FieldExistsQuery,
  id: Identity,
}

impl QueryBase for NumericDocValuesScoreQuery {
  type Weight<IRC: IndexReaderContext + 'static, SIM: Similarity> = NumericDocValuesScoreWeight;

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    _score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let field_weight =
      self
        .field_query
        .clone()
        .create_weight(searcher, &ScoreMode::CompleteNoScores, boost)?;
    Ok(NumericDocValuesScoreWeight {
      query: self,
      field_weight,
    })
  }

  fn visit<QV: QueryVisitor>(&self, _visitor: &mut QV) -> Result<()> {
    Ok(())
  }

  fn to_string(&self, field: &str) -> Result<String> {
    self.field_query.to_string(field)
  }
}

impl PartialEq for NumericDocValuesScoreQuery {
  fn eq(&self, other: &Self) -> bool {
    self.id == other.id
  }
}

impl Eq for NumericDocValuesScoreQuery {}

impl Hash for NumericDocValuesScoreQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.id.hash(state);
  }
}

impl HasIdentity for NumericDocValuesScoreQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Accountable for NumericDocValuesScoreQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}

pub struct NumericDocValuesScoreWeight {
  query: NumericDocValuesScoreQuery,
  field_weight: FieldExistsWeight,
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> Weight<IRC, SIM>
  for NumericDocValuesScoreWeight
{
  fn explain(
    &self,
    _context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _doc: i32,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Explanation> {
    // The fixture returns null in Java. Weight requires a non-null Explanation.
    Err(LuceneError::unsupported_operation(
      "No explanation for this test query",
    ))
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.query).into()
  }

  type ScorerSupplier =
    DefaultScorerSupplier<NumericDocValuesScoreScorer<QueryWeightSsScorer<IRC, SIM>, IRCNDV<IRC>>>;

  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let Some(field_scorer) = self.field_weight.scorer(context, searcher)? else {
      return Ok(None);
    };
    let price = context
      .reader()
      .get_numeric_doc_values(self.query.field_query.get_field())?
      .ok_or_else(|| LuceneError::illegal_state("Expected numeric doc values"))?;
    let scorer = NumericDocValuesScoreScorer {
      inner: field_scorer,
      price,
    };
    Ok(Some(DefaultScorerSupplier::new(scorer)))
  }
}

impl<IRC: IndexReaderContext> SegmentCacheable<IRC> for NumericDocValuesScoreWeight {
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(false)
  }
}

pub struct NumericDocValuesScoreScorer<S, N> {
  inner: S,
  price: N,
}

impl<S: Scorer, N: NumericDocValues> Scorable for NumericDocValuesScoreScorer<S, N> {
  type Child<'a>
    = DummyScorable
  where
    Self: 'a;

  fn score(&mut self) -> Result<f32> {
    assert_eq!(
      self.inner.scoring_doc_id()?,
      self.price.advance(self.inner.scoring_doc_id()?)?
    );
    Ok(self.price.long_value()? as f32)
  }

  fn cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(self)
  }
}

impl<S, N> FixedScore for NumericDocValuesScoreScorer<S, N> {}

impl<S: Scorer, N: NumericDocValues> Scorer for NumericDocValuesScoreScorer<S, N> {
  fn get_max_score(&mut self, _up_to: i32) -> Result<f32> {
    Ok(f32::INFINITY)
  }

  fn scoring_doc_id(&mut self) -> Result<i32> {
    self.inner.scoring_doc_id()
  }

  fn has_two_phase_iterator(&self) -> TwoPhaseState {
    self.inner.has_two_phase_iterator()
  }
}

impl<S: DocIdSetIterator, N> DocIdSetIterator for NumericDocValuesScoreScorer<S, N> {
  fn doc_id(&self) -> i32 {
    self.inner.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.inner.next_doc()
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.inner.advance(target)
  }

  fn slow_advance(&mut self, target: i32) -> Result<i32> {
    self.inner.slow_advance(target)
  }

  fn cost(&self) -> Result<i64> {
    self.inner.cost()
  }
}

impl<S: DocIdSetIterator, N> DocIdSetIteratorExtensions for NumericDocValuesScoreScorer<S, N> {
  fn or_into_bit_set(&mut self, up_to: i32, words: &mut [u64]) -> Result<Option<i32>> {
    self.inner.or_into_bit_set(up_to, words)
  }

  fn get_fixed_bit_set(&self) -> Option<&FixedBitSet> {
    self.inner.get_fixed_bit_set()
  }

  fn get_sparse_fixed_bit_set(&self) -> Option<&SparseFixedBitSet> {
    self.inner.get_sparse_fixed_bit_set()
  }

  fn get_doc_base_fixed_bit_set(&self) -> Option<(usize, &FixedBitSet)> {
    self.inner.get_doc_base_fixed_bit_set()
  }
}

impl<S: DocIdSetIterator, N> BitSetIteratorAccess for NumericDocValuesScoreScorer<S, N> {
  fn is_bit_iter(&self) -> bool {
    self.inner.is_bit_iter()
  }

  fn get(&self, index: usize) -> Result<bool> {
    self.inner.get(index)
  }

  fn set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.inner.set_doc_id(doc)
  }

  fn bit_set_length(&self) -> Result<usize> {
    self.inner.bit_set_length()
  }
}

impl<S: TwoPhaseIterator, N> ApproximationDISI for NumericDocValuesScoreScorer<S, N> {
  fn approx_doc_id(&self) -> i32 {
    self.inner.approx_doc_id()
  }

  fn approx_next_doc(&mut self) -> Result<i32> {
    self.inner.approx_next_doc()
  }

  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    self.inner.approx_advance(target)
  }

  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    self.inner.approx_slow_advance(target)
  }

  fn approx_cost(&self) -> Result<i64> {
    self.inner.approx_cost()
  }
}

impl<S: TwoPhaseIterator, N> ApproximationBitSetAccess for NumericDocValuesScoreScorer<S, N> {
  fn approx_is_bit_iter(&self) -> bool {
    self.inner.approx_is_bit_iter()
  }

  fn approx_get(&self, index: usize) -> Result<bool> {
    self.inner.approx_get(index)
  }

  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.inner.approx_set_doc_id(doc)
  }

  fn approx_bit_set_length(&self) -> Result<usize> {
    self.inner.approx_bit_set_length()
  }
}

impl<S: TwoPhaseIterator, N> TwoPhaseIterator for NumericDocValuesScoreScorer<S, N> {
  fn matches(&mut self) -> Result<bool> {
    self.inner.matches()
  }

  fn match_cost(&self) -> f32 {
    self.inner.match_cost()
  }
}

#[test]
fn test_min_max_docs() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let analyzer = MockAnalyzer::with_automaton(&mut random, mock_tokenizer::KEYWORD.clone(), false);
  let mut iwc = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
  iwc.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
  let iw = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);

  let min_child_docs_per_parent = 2;
  let max_child_docs_per_parent = 16;
  let num_parents = random.random_range(16..=64);
  let mut child_docs_per_parent = vec![0; num_parents];
  for (p, child_count) in child_docs_per_parent.iter_mut().enumerate() {
    let parent_id = p.to_string();
    let mut parent_doc = Document::new();
    parent_doc.add(StringField::from_string(
      "id",
      parent_id.as_str(),
      Store::Yes,
    )?);
    parent_doc.add(StringField::from_string("type", "to", Store::No)?);
    parent_doc.add(SortedDocValuesField::new(
      "join_field",
      BytesRef::from_string(&parent_id),
    ));
    iw.add_document(&mut random, parent_doc)?;
    let num_children = random.random_range(min_child_docs_per_parent..=max_child_docs_per_parent);
    *child_count = num_children;
    for c in 0..num_children {
      let child_id = (p as i32 + c).to_string();
      let mut child_doc = Document::new();
      child_doc.add(StringField::from_string("id", child_id, Store::Yes)?);
      child_doc.add(StringField::from_string("type", "from", Store::No)?);
      child_doc.add(SortedDocValuesField::new(
        "join_field",
        BytesRef::from_string(&parent_id),
      ));
      iw.add_document(&mut random, child_doc)?;
    }
  }
  iw.close(&mut random)?;

  let searcher = new_searcher_with_reader(directory_reader::open(dir.clone())?)?;
  let mut values = Vec::with_capacity(searcher.get_leaf_contexts()?.len());
  for leaf_context in searcher.get_leaf_contexts()? {
    values.push(DocValues::get_sorted(leaf_context.reader(), "join_field")?);
  }
  let ordinal_map = Arc::new(OrdinalMap::build_from_sorted(
    None,
    &mut values,
    PackedInts::DEFAULT,
  )?);
  let from_query = TermQuery::new(Term::from_text("type", "from"));
  let to_query = TermQuery::new(Term::from_text("type", "to"));

  let iters = random.random_range(3..=9);
  for i in 1..=iters {
    let score_mode = JoinScoreMode::values()[random.random_range(0..JoinScoreMode::values().len())];
    let min = random.random_range(min_child_docs_per_parent..max_child_docs_per_parent);
    let max = random.random_range(min..=max_child_docs_per_parent);
    if cfg!(feature = "test_log_verbose") {
      println!("iter={i}");
      println!("scoreMode={score_mode:?}");
      println!("min={min}");
      println!("max={max}");
    }
    let join_query = JoinUtil::create_join_query_global_ordinals_with_min_max(
      "join_field",
      from_query.clone(),
      to_query.clone(),
      &searcher,
      score_mode,
      Some(ordinal_map.clone()),
      min,
      max,
    )?;
    let total_hits = searcher.count(join_query.clone())?;
    let mut expected_count = 0;
    for &num_child_docs in &child_docs_per_parent {
      if num_child_docs >= min && num_child_docs <= max {
        expected_count += 1;
      }
    }
    assert_eq!(expected_count, total_hits);
    check_boost(join_query, &searcher)?;
  }
  searcher.get_index_reader().close()?;
  dir.close()
}

#[test]
fn test_rewrite() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
  let mut doc = Document::new();
  doc.add(SortedDocValuesField::new(
    "join_field",
    BytesRef::from_string("abc"),
  ));
  w.add_document(&mut random, doc)?;
  let mut doc = Document::new();
  doc.add(SortedDocValuesField::new(
    "join_field",
    BytesRef::from_string("abd"),
  ));
  w.add_document(&mut random, doc)?;
  let reader = w.get_reader(&mut random)?;
  let searcher = new_searcher(&mut random, reader)?;
  let ord_map = Arc::new(OrdinalMap::build_from_sorted::<EmptySorted>(
    None,
    &mut [],
    0.0,
  )?);
  {
    let join_query = JoinUtil::create_join_query_global_ordinals_with_min_max(
      "join_field",
      MatchNoDocsQuery::new(),
      MatchNoDocsQuery::new(),
      &searcher,
      *JoinScoreMode::values().choose(&mut random).unwrap(),
      Some(ord_map.clone()),
      0,
      i32::MAX,
    )?;
    searcher.search(join_query, 1)?; // no exception due to missing rewrites
  }
  {
    let join_query = JoinUtil::create_join_query_global_ordinals_with_min_max(
      "join_field",
      MatchNoDocsQuery::new(),
      MatchNoDocsQuery::new(),
      &searcher,
      JoinScoreMode::None,
      Some(ord_map),
      1,
      i32::MAX,
    )?;
    let rewritten = searcher.rewrite(join_query.clone())?;
    // should simplify to GlobalOrdinalsQuery since min is set to 1
    assert!(matches!(rewritten, Query::GlobalOrdinals(_)));
    searcher.search(join_query, 1)?; // no exception due to missing rewrites
  }
  searcher.get_index_reader().close()?;
  w.close(&mut random)?;
  dir.close()
}

// TermsWithScoreCollector.MV.Avg forgets to grow beyond
// TermsWithScoreCollector.INITIAL_ARRAY_SIZE
#[test]
fn test_overflow_terms_with_score_collector() -> Result<()> {
  test_300spartans(&mut random(), true, JoinScoreMode::Avg)
}

#[test]
fn test_overflow_terms_with_score_collector_random() -> Result<()> {
  let mut random = random();
  let multiple_values = random.random();
  let score_mode = JoinScoreMode::values()[random.random_range(0..JoinScoreMode::values().len())];
  test_300spartans(&mut random, multiple_values, score_mode)
}

fn test_300spartans<R: Rng + ?Sized>(
  random: &mut R,
  multiple_values: bool,
  score_mode: JoinScoreMode,
) -> Result<()> {
  let id_field = "id";
  let to_field = "productId";

  let dir = new_directory_shared(random)?;
  let analyzer = MockAnalyzer::new(random);
  let mut iwc = new_index_writer_config_with_analyzer(random, analyzer)?;
  iwc.set_merge_policy(new_log_merge_policy(random)?);
  let w = RandomIndexWriter::with_config(random, dir.clone(), iwc);

  // 0
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    "description",
    "random text",
    Store::No,
  )?);
  doc.add(TextField::from_string("name", "name1", Store::No)?);
  doc.add(TextField::from_string(id_field, "0", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("0"),
  ));
  w.add_document(random, doc)?;

  let mut doc = Document::new();
  doc.add(TextField::from_string("price", "10.0", Store::No)?);

  if multiple_values {
    for i in 0..300 {
      doc.add(SortedSetDocValuesField::new(
        to_field,
        BytesRef::from_string(&i.to_string()),
      ));
    }
  } else {
    doc.add(SortedDocValuesField::new(
      to_field,
      BytesRef::from_string("0"),
    ));
  }
  w.add_document(random, doc)?;

  let index_searcher = new_searcher_with_reader(w.get_reader(random)?)?;
  w.close(random)?;

  // Search for product
  let join_query = JoinUtil::create_join_query(
    to_field,
    multiple_values,
    id_field,
    TermQuery::new(Term::from_text("price", "10.0")),
    &index_searcher,
    score_mode,
  )?;

  let result = index_searcher.search(join_query, 10)?;
  assert_eq!(1, result.total_hits.value());
  assert_eq!(0, result.score_docs[0].doc);

  index_searcher.get_index_reader().close()?;
  dir.close()
}

/// LUCENE-5487: verify a join query inside a SHOULD BQ will still use the join query's optimized
/// BulkScorers
#[test]
fn test_inside_boolean_query() -> Result<()> {
  let mut random = random();
  let id_field = "id";
  let to_field = "productId";

  let dir = new_directory_shared(&mut random)?;
  let analyzer = MockAnalyzer::new(&mut random);
  let mut iwc = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
  iwc.set_merge_policy(new_log_merge_policy(&mut random)?);
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);

  // 0
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    "description",
    "random text",
    Store::No,
  )?);
  doc.add(TextField::from_string("name", "name1", Store::No)?);
  doc.add(TextField::from_string(id_field, "7", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("7"),
  ));
  w.add_document(&mut random, doc)?;

  // 1
  let mut doc = Document::new();
  doc.add(TextField::from_string("price", "10.0", Store::No)?);
  doc.add(TextField::from_string(id_field, "2", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("2"),
  ));
  doc.add(TextField::from_string(to_field, "7", Store::No)?);
  w.add_document(&mut random, doc)?;

  // 2
  let mut doc = Document::new();
  doc.add(TextField::from_string("price", "20.0", Store::No)?);
  doc.add(TextField::from_string(id_field, "3", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("3"),
  ));
  doc.add(TextField::from_string(to_field, "7", Store::No)?);
  w.add_document(&mut random, doc)?;

  // 3
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    "description",
    "more random text",
    Store::No,
  )?);
  doc.add(TextField::from_string("name", "name2", Store::No)?);
  doc.add(TextField::from_string(id_field, "0", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("0"),
  ));
  w.add_document(&mut random, doc)?;
  w.commit(&mut random)?;

  // 4
  let mut doc = Document::new();
  doc.add(TextField::from_string("price", "10.0", Store::No)?);
  doc.add(TextField::from_string(id_field, "5", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("5"),
  ));
  doc.add(TextField::from_string(to_field, "0", Store::No)?);
  w.add_document(&mut random, doc)?;

  // 5
  let mut doc = Document::new();
  doc.add(TextField::from_string("price", "20.0", Store::No)?);
  doc.add(TextField::from_string(id_field, "6", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("6"),
  ));
  doc.add(TextField::from_string(to_field, "0", Store::No)?);
  w.add_document(&mut random, doc)?;

  w.force_merge(&mut random, 1)?;

  let index_searcher = new_searcher_with_reader(w.get_reader(&mut random)?)?;
  w.close(&mut random)?;

  // Search for product
  let join_query = JoinUtil::create_join_query(
    id_field,
    false,
    to_field,
    TermQuery::new(Term::from_text("description", "random")),
    &index_searcher,
    JoinScoreMode::Avg,
  )?;

  let mut bq = Builder::new();
  bq.add(join_query, Occur::Should)?;
  bq.add(TermQuery::new(Term::from_text("id", "3")), Occur::Should)?;

  struct SimpleCollectorImpl {
    saw_five: bool,
  }

  impl LeafCollector for SimpleCollectorImpl {
    type CompetitiveIterator<'a>
      = EmptyDISI
    where
      Self: 'a;

    fn collect<SC: Scorable + ?Sized>(&mut self, doc_id: i32, _scorer: &mut SC) -> Result<()> {
      // Hairy / evil (depends on how BooleanScorer
      // stores temporarily collected docIDs by
      // appending to head of linked list):
      if doc_id == 5 {
        self.saw_five = true;
      } else if doc_id == 1 {
        assert!(
          !self.saw_five,
          "optimized bulkScorer was not used for join query embedded in boolean query!"
        );
      }
      Ok(())
    }
  }

  impl Collector for SimpleCollectorImpl {
    type LeafCollector<'a, IRC>
      = &'a mut Self
    where
      Self: 'a,
      IRC: IndexReaderContext + 'a;

    fn get_leaf_collector<'a, W, IRC, SIM>(
      &'a mut self,
      context: &LeafReaderContext<IRCLeafReader<IRC>>,
      _weight: Option<&W>,
      _searcher: &IndexSearcher<IRC, SIM>,
    ) -> Result<Self::LeafCollector<'a, IRC>>
    where
      SIM: Similarity,
      IRC: IndexReaderContext,
      W: Weight<IRC, SIM> + ?Sized,
      IndexSearcher<IRC, SIM>: Sync,
    {
      SimpleCollector::do_set_next_reader(self, context)?;
      Ok(self)
    }

    fn score_mode(&self) -> ScoreMode {
      ScoreMode::CompleteNoScores
    }
  }

  impl SimpleCollector for SimpleCollectorImpl {}

  impl Display for SimpleCollectorImpl {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
      f.write_str(std::any::type_name::<Self>())
    }
  }

  index_searcher.search_with_collector(bq.build(), &mut SimpleCollectorImpl { saw_five: false })?;

  index_searcher.get_index_reader().close()?;
  dir.close()
}

#[test]
fn test_simple_with_scoring() -> Result<()> {
  let mut random = random();
  let id_field = "id";
  let to_field = "movieId";

  let dir = new_directory_shared(&mut random)?;
  let analyzer = MockAnalyzer::new(&mut random);
  let mut iwc = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
  iwc.set_merge_policy(new_log_merge_policy(&mut random)?);
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);

  // 0
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    "description",
    "A random movie",
    Store::No,
  )?);
  doc.add(TextField::from_string("name", "Movie 1", Store::No)?);
  doc.add(TextField::from_string(id_field, "1", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("1"),
  ));
  w.add_document(&mut random, doc)?;

  // 1
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    "subtitle",
    "The first subtitle of this movie",
    Store::No,
  )?);
  doc.add(TextField::from_string(id_field, "2", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("2"),
  ));
  doc.add(TextField::from_string(to_field, "1", Store::No)?);
  doc.add(SortedDocValuesField::new(
    to_field,
    BytesRef::from_string("1"),
  ));
  w.add_document(&mut random, doc)?;

  // 2
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    "subtitle",
    "random subtitle; random event movie",
    Store::No,
  )?);
  doc.add(TextField::from_string(id_field, "3", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("3"),
  ));
  doc.add(TextField::from_string(to_field, "1", Store::No)?);
  doc.add(SortedDocValuesField::new(
    to_field,
    BytesRef::from_string("1"),
  ));
  w.add_document(&mut random, doc)?;

  // 3
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    "description",
    "A second random movie",
    Store::No,
  )?);
  doc.add(TextField::from_string("name", "Movie 2", Store::No)?);
  doc.add(TextField::from_string(id_field, "4", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("4"),
  ));
  w.add_document(&mut random, doc)?;
  w.commit(&mut random)?;

  // 4
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    "subtitle",
    "a very random event happened during christmas night",
    Store::No,
  )?);
  doc.add(TextField::from_string(id_field, "5", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("5"),
  ));
  doc.add(TextField::from_string(to_field, "4", Store::No)?);
  doc.add(SortedDocValuesField::new(
    to_field,
    BytesRef::from_string("4"),
  ));
  w.add_document(&mut random, doc)?;

  // 5
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    "subtitle",
    "movie end movie test 123 test 123 random",
    Store::No,
  )?);
  doc.add(TextField::from_string(id_field, "6", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("6"),
  ));
  doc.add(TextField::from_string(to_field, "4", Store::No)?);
  doc.add(SortedDocValuesField::new(
    to_field,
    BytesRef::from_string("4"),
  ));
  w.add_document(&mut random, doc)?;

  let index_searcher = new_searcher_with_reader(w.get_reader(&mut random)?)?;
  w.close(&mut random)?;

  // Search for movie via subtitle
  let join_query = JoinUtil::create_join_query(
    to_field,
    false,
    id_field,
    TermQuery::new(Term::from_text("subtitle", "random")),
    &index_searcher,
    JoinScoreMode::Max,
  )?;
  let result = index_searcher.search(join_query.clone(), 10)?;
  assert_eq!(2, result.total_hits.value());
  assert_eq!(0, result.score_docs[0].doc);
  assert_eq!(3, result.score_docs[1].doc);
  check_boost(join_query, &index_searcher)?;

  // Score mode max.
  let join_query = JoinUtil::create_join_query(
    to_field,
    false,
    id_field,
    TermQuery::new(Term::from_text("subtitle", "movie")),
    &index_searcher,
    JoinScoreMode::Max,
  )?;
  let result = index_searcher.search(join_query.clone(), 10)?;
  assert_eq!(2, result.total_hits.value());
  assert_eq!(3, result.score_docs[0].doc);
  assert_eq!(0, result.score_docs[1].doc);
  check_boost(join_query, &index_searcher)?;

  // Score mode total
  let join_query = JoinUtil::create_join_query(
    to_field,
    false,
    id_field,
    TermQuery::new(Term::from_text("subtitle", "movie")),
    &index_searcher,
    JoinScoreMode::Total,
  )?;
  let result = index_searcher.search(join_query.clone(), 10)?;
  assert_eq!(2, result.total_hits.value());
  assert_eq!(0, result.score_docs[0].doc);
  assert_eq!(3, result.score_docs[1].doc);
  check_boost(join_query, &index_searcher)?;

  // Score mode avg
  let join_query = JoinUtil::create_join_query(
    to_field,
    false,
    id_field,
    TermQuery::new(Term::from_text("subtitle", "movie")),
    &index_searcher,
    JoinScoreMode::Avg,
  )?;
  let result = index_searcher.search(join_query.clone(), 10)?;
  assert_eq!(2, result.total_hits.value());
  assert_eq!(3, result.score_docs[0].doc);
  assert_eq!(0, result.score_docs[1].doc);
  check_boost(join_query, &index_searcher)?;

  index_searcher.get_index_reader().close()?;
  dir.close()
}

fn check_boost<IRC, SIM>(query: Query, searcher: &IndexSearcher<IRC, SIM>) -> Result<()>
where
  IRC: IndexReaderContext + Sync + 'static,
  SIM: Similarity,
  IndexSearcher<IRC, SIM>: Sync,
{
  let result = searcher.search(query.clone(), 10)?;
  if result.score_docs.is_empty() {
    return Ok(());
  }
  let boosted_query: Query = BoostQuery::new(query, 10.0)?.into();
  let boosted_result = searcher.search(boosted_query.clone(), 10)?;
  assert!(
    (result.score_docs[0].score * 10.0 - boosted_result.score_docs[0].score).abs() <= 0.000001
  );
  QueryUtils::check_explanations(&boosted_query, searcher)
}

#[test]
fn test_equals() -> Result<()> {
  let mut random = random();
  let num_docs = at_least(&mut random, 50);
  let dir = new_directory_shared(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| {
    let analyzer = MockAnalyzer::new(&mut random);
    let mut iwc = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
    iwc.set_merge_policy(new_log_merge_policy(&mut random)?);
    let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
    let result = catch_unwind(AssertUnwindSafe(|| {
      let multi_valued = random.random();
      let join_field = if multi_valued { "mvField" } else { "svField" };
      for id in 0..num_docs {
        let mut doc = Document::new();
        doc.add(TextField::from_string("id", id.to_string(), Store::No)?);
        doc.add(TextField::from_string(
          "name",
          format!("name{}", id % 7),
          Store::No,
        )?);
        if multi_valued {
          let num_values = 1 + random.random_range(0..2);
          for _ in 0..num_values {
            doc.add(SortedSetDocValuesField::new(
              join_field,
              BytesRef::from_string(&random.random_range(0..13).to_string()),
            ));
          }
        } else {
          doc.add(SortedDocValuesField::new(
            join_field,
            BytesRef::from_string(&random.random_range(0..13).to_string()),
          ));
        }
        w.add_document(&mut random, doc)?;
      }

      let mut score_modes = JoinScoreMode::values().to_vec();
      let score_mode1 = score_modes.remove(random.random_range(0..score_modes.len()));
      let score_mode2 = *score_modes.choose(&mut random).unwrap();

      let x = {
        let r = Arc::new(w.get_reader(&mut random)?);
        let result = catch_unwind(AssertUnwindSafe(|| {
          let index_searcher = new_searcher_with_reader(r.clone())?;
          let x = JoinUtil::create_join_query(
            join_field,
            multi_valued,
            join_field,
            TermQuery::new(Term::from_text("name", "name5")),
            &index_searcher,
            score_mode1,
          )?;
          assert_eq!(
            x,
            JoinUtil::create_join_query(
              join_field,
              multi_valued,
              join_field,
              TermQuery::new(Term::from_text("name", "name5")),
              &index_searcher,
              score_mode1,
            )?,
            "identical calls to createJoinQuery"
          );

          assert_ne!(
            x,
            JoinUtil::create_join_query(
              join_field,
              multi_valued,
              join_field,
              TermQuery::new(Term::from_text("name", "name5")),
              &index_searcher,
              score_mode2,
            )?,
            "score mode ({score_mode1:?} != {score_mode2:?}), but queries are equal"
          );

          assert_ne!(
            x,
            JoinUtil::create_join_query(
              join_field,
              multi_valued,
              "other_field",
              TermQuery::new(Term::from_text("name", "name5")),
              &index_searcher,
              score_mode1,
            )?,
            "from fields (joinField != \"other_field\") but queries equals"
          );

          assert_ne!(
            x,
            JoinUtil::create_join_query(
              "other_field",
              multi_valued,
              join_field,
              TermQuery::new(Term::from_text("name", "name5")),
              &index_searcher,
              score_mode1,
            )?,
            "from fields (\"other_field\" != joinField) but queries equals"
          );

          assert_ne!(
            x,
            JoinUtil::create_join_query(
              "other_field",
              multi_valued,
              join_field,
              TermQuery::new(Term::from_text("name", "name6")),
              &index_searcher,
              score_mode1,
            )?,
            "fromQuery (name:name5 != name:name6) but queries equals"
          );
          Ok(x)
        }));
        IOUtils::use_or_suppress_caught_result(
          result,
          catch_unwind(AssertUnwindSafe(|| r.close())),
        )?
      };

      for i in 0..13 {
        let mut doc = Document::new();
        doc.add(TextField::from_string("id", "new_id", Store::No)?);
        doc.add(TextField::from_string("name", "name5", Store::No)?);
        if multi_valued {
          let num_values = 1 + random.random_range(0..2);
          for _ in 0..num_values {
            doc.add(SortedSetDocValuesField::new(
              join_field,
              BytesRef::from_string(&i.to_string()),
            ));
          }
        } else {
          doc.add(SortedDocValuesField::new(
            join_field,
            BytesRef::from_string(&i.to_string()),
          ));
        }
        w.add_document(&mut random, doc)?;
      }
      let r = Arc::new(w.get_reader(&mut random)?);
      let result = catch_unwind(AssertUnwindSafe(|| {
        let index_searcher = new_searcher_with_reader(r.clone())?;
        assert_ne!(
          x,
          JoinUtil::create_join_query(
            join_field,
            multi_valued,
            join_field,
            TermQuery::new(Term::from_text("name", "name5")),
            &index_searcher,
            score_mode1,
          )?,
          "Query shouldn't be equal, because different index readers "
        );
        Ok(())
      }));
      IOUtils::use_or_suppress_caught_result(result, catch_unwind(AssertUnwindSafe(|| r.close())))
    }));
    IOUtils::use_or_suppress_caught_result(
      result,
      catch_unwind(AssertUnwindSafe(|| w.close(&mut random))),
    )
  }));
  IOUtils::use_or_suppress_caught_result(result, catch_unwind(AssertUnwindSafe(|| dir.close())))
}

#[test]
fn test_equals_global_ordinals_join() -> Result<()> {
  let mut random = random();
  let num_docs = at_least(&mut random, 50);
  let dir = new_directory_shared(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| {
    let analyzer = MockAnalyzer::new(&mut random);
    let mut iwc = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
    iwc.set_merge_policy(new_log_merge_policy(&mut random)?);
    let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
    let result = catch_unwind(AssertUnwindSafe(|| {
      let join_field = "field";
      for id in 0..num_docs {
        let mut doc = Document::new();
        doc.add(TextField::from_string("id", id.to_string(), Store::No)?);
        doc.add(TextField::from_string(
          "name",
          format!("name{}", id % 7),
          Store::No,
        )?);
        doc.add(SortedDocValuesField::new(
          join_field,
          BytesRef::from_string(&random.random_range(0..13).to_string()),
        ));
        w.add_document(&mut random, doc)?;
      }

      let mut score_modes = JoinScoreMode::values().to_vec();
      let score_mode1 = score_modes.remove(random.random_range(0..score_modes.len()));
      let score_mode2 = *score_modes.choose(&mut random).unwrap();

      let x = {
        let r = Arc::new(w.get_reader(&mut random)?);
        let result = catch_unwind(AssertUnwindSafe(|| {
          let context = r.clone().get_context()?;
          let mut values = Vec::with_capacity(context.leaves()?.len());
          for leaf in context.leaves()? {
            let leaf_reader = leaf.reader();
            values.push(DocValues::get_sorted(leaf_reader, join_field)?);
          }
          let ordinal_map = Arc::new(OrdinalMap::build_from_sorted(
            None,
            &mut values,
            PackedInts::DEFAULT,
          )?);
          let index_searcher = IndexSearcher::new(context)?;
          let x = JoinUtil::create_join_query_global_ordinals(
            join_field,
            TermQuery::new(Term::from_text("name", "name5")),
            MatchAllDocsQuery::new(),
            &index_searcher,
            score_mode1,
            Some(ordinal_map.clone()),
          )?;
          assert_eq!(
            x,
            JoinUtil::create_join_query_global_ordinals(
              join_field,
              TermQuery::new(Term::from_text("name", "name5")),
              MatchAllDocsQuery::new(),
              &index_searcher,
              score_mode1,
              Some(ordinal_map.clone()),
            )?,
            "identical calls to createJoinQuery"
          );

          assert_ne!(
            x,
            JoinUtil::create_join_query_global_ordinals(
              join_field,
              TermQuery::new(Term::from_text("name", "name5")),
              MatchAllDocsQuery::new(),
              &index_searcher,
              score_mode2,
              Some(ordinal_map.clone()),
            )?,
            "score mode ({score_mode1:?} != {score_mode2:?}), but queries are equal"
          );
          assert_ne!(
            x,
            JoinUtil::create_join_query_global_ordinals(
              join_field,
              TermQuery::new(Term::from_text("name", "name6")),
              MatchAllDocsQuery::new(),
              &index_searcher,
              score_mode1,
              Some(ordinal_map),
            )?,
            "fromQuery (name:name5 != name:name6) but queries equals"
          );
          Ok(x)
        }));
        IOUtils::use_or_suppress_caught_result(
          result,
          catch_unwind(AssertUnwindSafe(|| r.close())),
        )?
      };

      for i in 0..13 {
        let mut doc = Document::new();
        doc.add(TextField::from_string("id", "new_id", Store::No)?);
        doc.add(TextField::from_string("name", "name5", Store::No)?);
        doc.add(SortedDocValuesField::new(
          join_field,
          BytesRef::from_string(&i.to_string()),
        ));
        w.add_document(&mut random, doc)?;
      }
      let r = Arc::new(w.get_reader(&mut random)?);
      let result = catch_unwind(AssertUnwindSafe(|| {
        let context = r.clone().get_context()?;
        let mut values = Vec::with_capacity(context.leaves()?.len());
        for leaf in context.leaves()? {
          let leaf_reader = leaf.reader();
          values.push(DocValues::get_sorted(leaf_reader, join_field)?);
        }
        let ordinal_map = Arc::new(OrdinalMap::build_from_sorted(
          None,
          &mut values,
          PackedInts::DEFAULT,
        )?);
        let index_searcher = IndexSearcher::new(context)?;
        assert_ne!(
          x,
          JoinUtil::create_join_query_global_ordinals(
            join_field,
            TermQuery::new(Term::from_text("name", "name5")),
            MatchAllDocsQuery::new(),
            &index_searcher,
            score_mode1,
            Some(ordinal_map),
          )?,
          "Query shouldn't be equal, because different index readers "
        );
        Ok(())
      }));
      IOUtils::use_or_suppress_caught_result(result, catch_unwind(AssertUnwindSafe(|| r.close())))
    }));
    IOUtils::use_or_suppress_caught_result(
      result,
      catch_unwind(AssertUnwindSafe(|| w.close(&mut random))),
    )
  }));
  IOUtils::use_or_suppress_caught_result(result, catch_unwind(AssertUnwindSafe(|| dir.close())))
}

#[test]
fn test_equals_numeric_join() -> Result<()> {
  let mut random = random();
  let num_docs = at_least(&mut random, 50);
  let dir = new_directory_shared(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| {
    let analyzer = MockAnalyzer::new(&mut random);
    let mut iwc = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
    iwc.set_merge_policy(new_log_merge_policy(&mut random)?);
    let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
    let result = catch_unwind(AssertUnwindSafe(|| {
      let multi_valued = random.random();
      let join_field = if multi_valued { "mvField" } else { "svField" };
      for id in 0..num_docs {
        let mut doc = Document::new();
        doc.add(TextField::from_string("id", id.to_string(), Store::No)?);
        doc.add(TextField::from_string(
          "name",
          format!("name{}", id % 7),
          Store::No,
        )?);
        if multi_valued {
          let num_values = 1 + random.random_range(0..2);
          for _ in 0..num_values {
            doc.add(IntPoint::new(join_field, [random.random_range(0..13)])?);
            doc.add(SortedNumericDocValuesField::new(
              join_field,
              i64::from(random.random_range(0..13)),
            ));
          }
        } else {
          doc.add(IntPoint::new(join_field, [random.random_range(0..13)])?);
          doc.add(NumericDocValuesField::new(
            join_field,
            i64::from(random.random_range(0..13)),
          ));
        }
        w.add_document(&mut random, doc)?;
      }

      let mut score_modes = JoinScoreMode::values().to_vec();
      let score_mode1 = score_modes.remove(random.random_range(0..score_modes.len()));
      let score_mode2 = score_modes[random.random_range(0..score_modes.len())];

      let x = {
        let r = Arc::new(w.get_reader(&mut random)?);
        let result = catch_unwind(AssertUnwindSafe(|| {
          let index_searcher = new_searcher_with_reader(r.clone())?;
          let x = JoinUtil::create_join_query_numeric(
            join_field,
            multi_valued,
            join_field,
            SortFieldType::Int,
            TermQuery::new(Term::from_text("name", "name5")),
            &index_searcher,
            score_mode1,
          )?;
          assert_eq!(
            x,
            JoinUtil::create_join_query_numeric(
              join_field,
              multi_valued,
              join_field,
              SortFieldType::Int,
              TermQuery::new(Term::from_text("name", "name5")),
              &index_searcher,
              score_mode1,
            )?,
            "identical calls to createJoinQuery"
          );

          assert_ne!(
            x,
            JoinUtil::create_join_query_numeric(
              join_field,
              multi_valued,
              join_field,
              SortFieldType::Int,
              TermQuery::new(Term::from_text("name", "name5")),
              &index_searcher,
              score_mode2,
            )?,
            "score mode ({score_mode1:?} != {score_mode2:?}), but queries are equal"
          );

          assert_ne!(
            x,
            JoinUtil::create_join_query_numeric(
              join_field,
              multi_valued,
              "other_field",
              SortFieldType::Int,
              TermQuery::new(Term::from_text("name", "name5")),
              &index_searcher,
              score_mode1,
            )?,
            "from fields (joinField != \"other_field\") but queries equals"
          );

          assert_ne!(
            x,
            JoinUtil::create_join_query_numeric(
              "other_field",
              multi_valued,
              join_field,
              SortFieldType::Int,
              TermQuery::new(Term::from_text("name", "name5")),
              &index_searcher,
              score_mode1,
            )?,
            "from fields (\"other_field\" != joinField) but queries equals"
          );

          assert_ne!(
            x,
            JoinUtil::create_join_query_numeric(
              "other_field",
              multi_valued,
              join_field,
              SortFieldType::Int,
              TermQuery::new(Term::from_text("name", "name6")),
              &index_searcher,
              score_mode1,
            )?,
            "fromQuery (name:name5 != name:name6) but queries equals"
          );
          Ok(x)
        }));
        IOUtils::use_or_suppress_caught_result(
          result,
          catch_unwind(AssertUnwindSafe(|| r.close())),
        )?
      };

      for i in 14..26 {
        let mut doc = Document::new();
        doc.add(TextField::from_string("id", "new_id", Store::No)?);
        doc.add(TextField::from_string("name", "name5", Store::No)?);
        if multi_valued {
          let num_values = 1 + random.random_range(0..2);
          for _ in 0..num_values {
            doc.add(SortedNumericDocValuesField::new(join_field, i64::from(i)));
            doc.add(IntPoint::new(join_field, [i])?);
          }
        } else {
          doc.add(NumericDocValuesField::new(join_field, i64::from(i)));
          doc.add(IntPoint::new(join_field, [i])?);
        }
        w.add_document(&mut random, doc)?;
      }
      let r = Arc::new(w.get_reader(&mut random)?);
      let result = catch_unwind(AssertUnwindSafe(|| {
        let index_searcher = new_searcher_with_reader(r.clone())?;
        assert_ne!(
          x,
          JoinUtil::create_join_query_numeric(
            join_field,
            multi_valued,
            join_field,
            SortFieldType::Int,
            TermQuery::new(Term::from_text("name", "name5")),
            &index_searcher,
            score_mode1,
          )?,
          "Query shouldn't be equal, because new join values have been indexed"
        );
        Ok(())
      }));
      IOUtils::use_or_suppress_caught_result(result, catch_unwind(AssertUnwindSafe(|| r.close())))
    }));
    IOUtils::use_or_suppress_caught_result(
      result,
      catch_unwind(AssertUnwindSafe(|| w.close(&mut random))),
    )
  }));
  IOUtils::use_or_suppress_caught_result(result, catch_unwind(AssertUnwindSafe(|| dir.close())))
}

#[test]
fn test_single_value_random_join() -> Result<()> {
  let mut random = random();
  let max_index_iter = at_least(&mut random, 1);
  let max_search_iter = at_least(&mut random, 1);
  let number_of_documents_to_index = TestUtil::next_int(&mut random, 87, 764);
  execute_random_join(
    &mut random,
    false,
    max_index_iter,
    max_search_iter,
    number_of_documents_to_index,
  )
}

// This test really takes more time, that is why the number of iterations are smaller.
#[test]
fn test_multi_value_random_join() -> Result<()> {
  let mut random = random();
  let max_index_iter = at_least(&mut random, 1);
  let max_search_iter = at_least(&mut random, 1);
  let number_of_documents_to_index = TestUtil::next_int(&mut random, 11, 57);
  execute_random_join(
    &mut random,
    true,
    max_index_iter,
    max_search_iter,
    number_of_documents_to_index,
  )
}

fn execute_random_join<R: Rng + ?Sized>(
  random: &mut R,
  multiple_values_per_document: bool,
  max_index_iter: i32,
  max_search_iter: i32,
  number_of_documents_to_index: i32,
) -> Result<()> {
  let verbose = cfg!(feature = "test_log_verbose");
  let mut field_types = HashMap::new();
  for index_iter in 1..=max_index_iter {
    if verbose {
      println!("TEST: indexIter={index_iter} numDocs={number_of_documents_to_index}");
    }
    let context = create_context(
      random,
      number_of_documents_to_index,
      multiple_values_per_document,
      false,
      &mut field_types,
    )?;
    let index_searcher = &context.searcher;
    if verbose {
      println!(
        "TEST: got searcher=IndexSearcher({})",
        index_searcher.get_index_reader()
      );
    }
    for search_iter in 1..=max_search_iter {
      if verbose {
        println!("TEST: searchIter={search_iter}");
      }

      let r = random.random_range(0..context.random_unique_values.len());
      let from = context.random_from[r];
      let random_value = &context.random_unique_values[r];
      let expected_result = create_expected_result(
        random_value,
        from,
        index_searcher.get_index_reader(),
        &context,
      )?;

      let actual_query = TermQuery::new(Term::from_text("value", random_value));
      if verbose {
        println!("actualQuery={}", actual_query.to_string("")?);
      }
      let score_mode =
        JoinScoreMode::values()[random.random_range(0..JoinScoreMode::values().len())];
      if verbose {
        println!("scoreMode={score_mode:?}");
      }

      let join_query = {
        // single val can be handled by multiple-vals
        let multi_vals_query = multiple_values_per_document || random.random();
        let from_field = if from { "from" } else { "to" };
        let to_field = if from { "to" } else { "from" };

        let surprise_me = random.random_range(0..2);
        match surprise_me {
          0 => {
            let (num_type, suffix) = if random.random() {
              (SortFieldType::Int, "INT")
            } else if random.random() {
              (SortFieldType::Float, "FLOAT")
            } else if random.random() {
              (SortFieldType::Long, "LONG")
            } else {
              (SortFieldType::Double, "DOUBLE")
            };
            JoinUtil::create_join_query_numeric(
              &format!("{from_field}{suffix}"),
              multi_vals_query,
              &format!("{to_field}{suffix}"),
              num_type,
              actual_query,
              index_searcher,
              score_mode,
            )?
          },
          1 => JoinUtil::create_join_query(
            from_field,
            multi_vals_query,
            to_field,
            actual_query,
            index_searcher,
            score_mode,
          )?,
          _ => {
            return Err(LuceneError::illegal_state(format!(
              "unexpected value {surprise_me}"
            )));
          },
        }
      };
      if verbose {
        println!("joinQuery={}", join_query.to_string("")?);
      }

      // Need to know all documents that have matches. TopDocs doesn't give me that and then I'd
      // be also testing TopDocsCollector...
      let mut actual_result =
        FixedBitSet::new(index_searcher.get_index_reader().max_doc()? as usize);
      let mut top_score_doc_collector =
        TopScoreDocCollectorManager::new(10, i32::MAX as usize)?.new_collector()?;
      let mut bit_set_collector = BitSetCollector::new(&mut actual_result);
      index_searcher.search_with_collector(
        join_query.clone(),
        &mut multi_collector::wrap([
          Some(JoinCollector::BitSet(&mut bit_set_collector)),
          Some(JoinCollector::TopScore(&mut top_score_doc_collector)),
        ])?,
      )?;
      // Asserting bit set...
      assert_bit_set(&expected_result, &actual_result, index_searcher)?;
      // Asserting TopDocs...
      let expected_top_docs = create_expected_top_docs(random_value, from, score_mode, &context);
      let actual_top_docs = top_score_doc_collector.top_docs()?;
      assert_top_docs(
        &expected_top_docs,
        &actual_top_docs,
        score_mode,
        index_searcher,
        &join_query,
      )?;
    }
    context.close()?;
  }
  Ok(())
}

fn assert_bit_set(
  expected_result: &FixedBitSet,
  actual_result: &FixedBitSet,
  index_searcher: &DefaultIndexSearchCR,
) -> Result<()> {
  if cfg!(feature = "test_log_verbose") {
    println!("expected cardinality:{}", expected_result.cardinality());
    let mut iterator = BitSetIterator::new(
      expected_result.clone(),
      expected_result.cardinality() as i64,
    )?;
    let mut doc = iterator.next_doc()?;
    while doc != NO_MORE_DOCS {
      println!(
        "Expected doc[{doc}] with id value {}",
        index_searcher
          .stored_fields()?
          .document(doc)?
          .get("id")?
          .unwrap_or_default()
      );
      doc = iterator.next_doc()?;
    }
    println!("actual cardinality:{}", actual_result.cardinality());
    iterator = BitSetIterator::new(actual_result.clone(), actual_result.cardinality() as i64)?;
    doc = iterator.next_doc()?;
    while doc != NO_MORE_DOCS {
      println!(
        "Actual doc[{doc}] with id value {}",
        index_searcher
          .stored_fields()?
          .document(doc)?
          .get("id")?
          .unwrap_or_default()
      );
      doc = iterator.next_doc()?;
    }
  }
  assert_eq!(expected_result, actual_result);
  Ok(())
}

fn assert_top_docs(
  expected_top_docs: &TopDocs<ScoreDoc>,
  actual_top_docs: &TopDocs<ScoreDoc>,
  score_mode: JoinScoreMode,
  index_searcher: &DefaultIndexSearchCR,
  join_query: &Query,
) -> Result<()> {
  assert_eq!(
    expected_top_docs.total_hits.value(),
    actual_top_docs.total_hits.value()
  );
  assert_eq!(
    expected_top_docs.score_docs.len(),
    actual_top_docs.score_docs.len()
  );
  if score_mode == JoinScoreMode::None {
    return Ok(());
  }

  if cfg!(feature = "test_log_verbose") {
    for (expected, actual) in expected_top_docs
      .score_docs
      .iter()
      .zip(&actual_top_docs.score_docs)
    {
      println!(
        "Expected doc: {} | Actual doc: {}",
        expected.doc, actual.doc
      );
      println!(
        "Expected score: {:.6} | Actual score: {:.6}",
        expected.score, actual.score
      );
    }
  }

  for (expected, actual) in expected_top_docs
    .score_docs
    .iter()
    .zip(&actual_top_docs.score_docs)
  {
    assert_eq!(expected.doc, actual.doc);
    assert_eq!(expected.score, actual.score);
    let explanation = index_searcher.explain(join_query.clone(), expected.doc)?;
    assert_eq!(
      f64::from(expected.score),
      explanation.get_value().to_f64().unwrap()
    );
  }
  Ok(())
}

fn create_context<R: Rng + ?Sized>(
  random: &mut R,
  n_docs: i32,
  multiple_values_per_document: bool,
  global_ordinal_join: bool,
  field_types: &mut HashMap<String, FieldType>,
) -> Result<IndexIterationContext> {
  if global_ordinal_join {
    assert!(
      !multiple_values_per_document,
      "ordinal join doesn't support multiple join values per document"
    );
  }

  let dir = new_directory_shared(random)?;
  let analyzer = MockAnalyzer::with_automaton(random, mock_tokenizer::KEYWORD.clone(), false);
  let mut iwc = new_index_writer_config_with_analyzer(random, analyzer)?;
  iwc.set_merge_policy(new_merge_policy_with_mock_mp(random, false)?);
  let w = RandomIndexWriter::with_config(random, dir.clone(), iwc);

  let mut from_documents = HashMap::<String, Vec<usize>>::new();
  let mut to_documents = HashMap::<String, Vec<usize>>::new();
  let mut random_value_from_docs = HashMap::<String, Vec<usize>>::new();
  let mut random_value_to_docs = HashMap::<String, Vec<usize>>::new();
  let mut from_hits_to_join_score = HashMap::new();
  let mut to_hits_to_join_score = HashMap::new();
  let num_random_values = (n_docs / random.random_range(1..=4)) as usize;
  let mut random_unique_values = Vec::with_capacity(num_random_values);
  let mut track_set = HashSet::new();
  let mut random_from = Vec::with_capacity(num_random_values);
  for _ in 0..num_random_values {
    let unique_random_value = loop {
      // the trick is to generate values which will be ordered similarly for string, ints&longs,
      // positive nums makes it easier
      //
      // Additionally in order to avoid precision loss when joining via a float field we can't
      // generate values higher than 0xFFFFFF, so we can't use Integer#MAX_VALUE as upper bound here:
      let next_int: u32 = random.random_range(0..0xFFFFFF);
      let value = format!("{next_int:08x}");
      debug_assert_eq!(next_int, u32::from_str_radix(&value, 16)?);
      if !value.is_empty() && !track_set.contains(&value) {
        break value;
      }
    };

    // Generate unique values and empty strings aren't allowed.
    track_set.insert(unique_random_value.clone());

    random_from.push(random.random::<bool>());
    random_unique_values.push(unique_random_value);
  }

  let mut random_unique_values_replica = random_unique_values.clone();

  let mut docs = Vec::with_capacity(n_docs as usize);
  for i in 0..n_docs as usize {
    let id = i.to_string();
    let random_i = random.random_range(0..random_unique_values.len());
    let value = &random_unique_values[random_i];
    let mut document = Document::new();
    document.add(new_text_field(random, "id", &id, Store::Yes, field_types)?);
    document.add(new_text_field(
      random,
      "value",
      value,
      Store::No,
      field_types,
    )?);

    let from = random_from[random_i];
    let number_of_link_values = if multiple_values_per_document {
      (2 + random.random_range(0..10)).min(random_unique_values.len())
    } else {
      1
    };
    docs.push(RandomDoc::new(id, number_of_link_values));
    if global_ordinal_join {
      document.add(new_string_field(
        random,
        "type",
        if from { "from" } else { "to" },
        Store::No,
        field_types,
      )?);
    }
    let sub_values = {
      let start = if random_unique_values_replica.len() == number_of_link_values {
        0
      } else {
        random.random_range(0..random_unique_values_replica.len() - number_of_link_values)
      };
      let sub_values = &mut random_unique_values_replica[start..start + number_of_link_values];
      sub_values.shuffle(random);
      sub_values
    };
    for link_value in sub_values.iter() {
      debug_assert!(!docs[i].link_values.contains(link_value));
      docs[i].link_values.push(link_value.clone());
      if from {
        from_documents
          .entry(link_value.clone())
          .or_default()
          .push(i);
        random_value_from_docs
          .entry(value.clone())
          .or_default()
          .push(i);
        add_link_fields(
          random,
          &mut document,
          "from",
          link_value,
          multiple_values_per_document,
          global_ordinal_join,
          field_types,
        )?;
      } else {
        to_documents.entry(link_value.clone()).or_default().push(i);
        random_value_to_docs
          .entry(value.clone())
          .or_default()
          .push(i);
        add_link_fields(
          random,
          &mut document,
          "to",
          link_value,
          multiple_values_per_document,
          global_ordinal_join,
          field_types,
        )?;
      }
    }

    w.add_document(random, &mut document)?;
    if random.random_range(0..10) == 4 {
      w.commit(random)?;
    }
    if cfg!(feature = "test_log_verbose") {
      println!("Added document[{}]: {document}", docs[i].id);
    }
  }

  if random.random() {
    if cfg!(feature = "test_log_verbose") {
      println!("TEST: now force merge");
    }
    w.force_merge(random, 1)?;
  }
  w.close(random)?;

  // Pre-compute all possible hits for all unique random values. On top of this also compute all
  // possible scores for any ScoreMode.
  let top_level_reader = directory_reader::open(dir.clone())?;
  let searcher = new_searcher(random, top_level_reader)?;
  let top_level_reader = searcher.get_index_reader();
  for (i, unique_random_value) in random_unique_values.iter().enumerate() {
    let (from_field, to_field, query_vals) = if random_from[i] {
      ("from", "to", &mut from_hits_to_join_score)
    } else {
      ("to", "from", &mut to_hits_to_join_score)
    };
    let mut join_value_to_join_scores = HashMap::new();
    if multiple_values_per_document {
      searcher.search_with_collector(
        TermQuery::new(Term::from_text("value", unique_random_value)),
        &mut FromCollector::<true> {
          from_field,
          join_value_to_join_scores: &mut join_value_to_join_scores,
        },
      )?;
    } else {
      searcher.search_with_collector(
        TermQuery::new(Term::from_text("value", unique_random_value)),
        &mut FromCollector::<false> {
          from_field,
          join_value_to_join_scores: &mut join_value_to_join_scores,
        },
      )?;
    }

    let mut doc_to_join_score = HashMap::new();
    if multiple_values_per_document {
      if let Some(terms) = get_terms(top_level_reader, to_field)? {
        let mut postings_enum = None;
        let join_values = join_value_to_join_scores.keys().collect::<BTreeSet<_>>();
        for join_value in join_values {
          let mut terms_enum = terms.iterator()?;
          if terms_enum.seek_exact(&BytesRef {
            bytes: join_value.as_slice(),
            offset: 0,
            length: join_value.len(),
          })? {
            let mut postings =
              terms_enum.postings_with_flags(postings_enum.take(), i32::from(NONE))?;
            let join_score = join_value_to_join_scores[join_value];

            let mut doc = postings.next_doc()?;
            while doc != NO_MORE_DOCS {
              // First encountered join value determines the score.
              // Something to keep in mind for many-to-many relations.
              doc_to_join_score.entry(doc).or_insert(join_score);
              doc = postings.next_doc()?;
            }
            postings_enum = Some(postings);
          }
        }
      }
    } else {
      searcher.search_with_collector(
        MatchAllDocsQuery::new(),
        &mut ToCollector {
          to_field,
          join_value_to_join_scores: &join_value_to_join_scores,
          doc_to_join_score: &mut doc_to_join_score,
        },
      )?;
    }
    query_vals.insert(unique_random_value.clone(), doc_to_join_score);
  }

  let ordinal_map = if global_ordinal_join {
    let mut values = Vec::with_capacity(searcher.get_leaf_contexts()?.len());
    for leaf_context in searcher.get_leaf_contexts()? {
      values.push(DocValues::get_sorted(leaf_context.reader(), "join_field")?);
    }
    Some(Arc::new(OrdinalMap::build_from_sorted(
      None,
      &mut values,
      PackedInts::DEFAULT,
    )?))
  } else {
    None
  };

  Ok(IndexIterationContext {
    random_unique_values,
    random_from,
    docs,
    from_documents,
    to_documents,
    random_value_from_docs,
    random_value_to_docs,
    from_hits_to_join_score,
    to_hits_to_join_score,
    ordinal_map,
    searcher,
    dir,
  })
}

struct FromCollector<'a, const MULTI: bool> {
  from_field: &'a str,
  join_value_to_join_scores: &'a mut HashMap<Vec<u8>, JoinScore>,
}

struct FromLeafCollector<'a, DV, const MULTI: bool> {
  terms: DV,
  join_value_to_join_scores: &'a mut HashMap<Vec<u8>, JoinScore>,
}

impl<DV: SortedSetDocValues> LeafCollector for FromLeafCollector<'_, DV, true> {
  type CompetitiveIterator<'a>
    = EmptyDISI
  where
    Self: 'a;

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, scorer: &mut SC) -> Result<()> {
    let doc_term_ords = &mut self.terms;
    if doc > doc_term_ords.doc_id() {
      doc_term_ords.advance(doc)?;
    }
    if doc == doc_term_ords.doc_id() {
      let mut j = 0;
      while j < doc_term_ords.doc_value_count()? {
        let ord = doc_term_ords.next_ord()?;
        let join_value = doc_term_ords.lookup_ord(ord)?;
        let join_score = match self
          .join_value_to_join_scores
          .get_mut(join_value.as_bytes())
        {
          Some(join_score) => join_score,
          None => self
            .join_value_to_join_scores
            .entry(join_value.as_bytes().to_vec())
            .or_default(),
        };
        join_score.add_score(scorer.score()?);
        j += 1;
      }
    }
    Ok(())
  }
}

impl Collector for FromCollector<'_, true> {
  type LeafCollector<'a, IRC>
    = FromLeafCollector<'a, SortedSet<IRCLeafReader<IRC>>, true>
  where
    Self: 'a,
    IRC: IndexReaderContext + 'a;

  fn get_leaf_collector<'a, W, IRC, SIM>(
    &'a mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _weight: Option<&W>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::LeafCollector<'a, IRC>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext,
    W: Weight<IRC, SIM> + ?Sized,
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(FromLeafCollector {
      terms: DocValues::get_sorted_set(context.reader(), self.from_field)?,
      join_value_to_join_scores: self.join_value_to_join_scores,
    })
  }

  fn score_mode(&self) -> ScoreMode {
    ScoreMode::Complete
  }
}

impl<DV: SortedDocValues> LeafCollector for FromLeafCollector<'_, DV, false> {
  type CompetitiveIterator<'a>
    = EmptyDISI
  where
    Self: 'a;

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, scorer: &mut SC) -> Result<()> {
    let join_value = if self.terms.advance_exact(doc)? {
      let ord = self.terms.ord_value()?;
      self.terms.lookup_ord(ord)?
    } else {
      // missing
      return Ok(());
    };

    let join_score = match self
      .join_value_to_join_scores
      .get_mut(join_value.as_bytes())
    {
      Some(join_score) => join_score,
      None => self
        .join_value_to_join_scores
        .entry(join_value.as_bytes().to_vec())
        .or_default(),
    };
    if cfg!(feature = "test_log_verbose") {
      println!(
        "expected val={} expected score={}",
        join_value.utf8_to_string()?,
        scorer.score()?
      );
    }
    join_score.add_score(scorer.score()?);
    Ok(())
  }
}

impl Collector for FromCollector<'_, false> {
  type LeafCollector<'a, IRC>
    = FromLeafCollector<'a, Sorted<IRCLeafReader<IRC>>, false>
  where
    Self: 'a,
    IRC: IndexReaderContext + 'a;

  fn get_leaf_collector<'a, W, IRC, SIM>(
    &'a mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _weight: Option<&W>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::LeafCollector<'a, IRC>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext,
    W: Weight<IRC, SIM> + ?Sized,
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(FromLeafCollector {
      terms: DocValues::get_sorted(context.reader(), self.from_field)?,
      join_value_to_join_scores: self.join_value_to_join_scores,
    })
  }

  fn score_mode(&self) -> ScoreMode {
    ScoreMode::Complete
  }
}

impl<DV, const MULTI: bool> Display for FromLeafCollector<'_, DV, MULTI> {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str(std::any::type_name::<Self>())
  }
}

struct ToCollector<'a> {
  to_field: &'a str,
  join_value_to_join_scores: &'a HashMap<Vec<u8>, JoinScore>,
  doc_to_join_score: &'a mut HashMap<i32, JoinScore>,
}

struct ToLeafCollector<'a, DV> {
  terms: DV,
  doc_base: i32,
  join_value_to_join_scores: &'a HashMap<Vec<u8>, JoinScore>,
  doc_to_join_score: &'a mut HashMap<i32, JoinScore>,
}

impl<DV: SortedDocValues> LeafCollector for ToLeafCollector<'_, DV> {
  type CompetitiveIterator<'a>
    = EmptyDISI
  where
    Self: 'a;

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, _scorer: &mut SC) -> Result<()> {
    let value;
    let join_value = if self.terms.advance_exact(doc)? {
      let ord = self.terms.ord_value()?;
      value = self.terms.lookup_ord(ord)?;
      value.as_bytes()
    } else {
      // missing
      &[]
    };
    let Some(&join_score) = self.join_value_to_join_scores.get(join_value) else {
      return Ok(());
    };
    self
      .doc_to_join_score
      .insert(self.doc_base + doc, join_score);
    Ok(())
  }
}

impl Collector for ToCollector<'_> {
  type LeafCollector<'a, IRC>
    = ToLeafCollector<'a, Sorted<IRCLeafReader<IRC>>>
  where
    Self: 'a,
    IRC: IndexReaderContext + 'a;

  fn get_leaf_collector<'a, W, IRC, SIM>(
    &'a mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _weight: Option<&W>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::LeafCollector<'a, IRC>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext,
    W: Weight<IRC, SIM> + ?Sized,
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(ToLeafCollector {
      terms: DocValues::get_sorted(context.reader(), self.to_field)?,
      doc_base: context.doc_base as i32,
      join_value_to_join_scores: self.join_value_to_join_scores,
      doc_to_join_score: self.doc_to_join_score,
    })
  }

  fn score_mode(&self) -> ScoreMode {
    ScoreMode::CompleteNoScores
  }
}

impl<DV> Display for ToLeafCollector<'_, DV> {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str(std::any::type_name::<Self>())
  }
}

fn add_link_fields<R: Rng + ?Sized>(
  random: &mut R,
  document: &mut Document,
  field_name: &'static str,
  link_value: &str,
  multiple_values_per_document: bool,
  global_ordinal_join: bool,
  field_types: &mut HashMap<String, FieldType>,
) -> Result<()> {
  document.add(new_text_field(
    random,
    field_name,
    link_value,
    Store::No,
    field_types,
  )?);

  let link_int = u32::from_str_radix(link_value, 16)? as i32;
  document.add(IntPoint::new(format!("{field_name}INT"), [link_int])?);
  document.add(FloatPoint::new(
    format!("{field_name}FLOAT"),
    [link_int as f32],
  )?);

  let link_long = (i64::from(link_int) << 32) | i64::from(link_int);
  document.add(LongPoint::new(format!("{field_name}LONG"), [link_long])?);
  document.add(DoublePoint::new(
    format!("{field_name}DOUBLE"),
    [link_long as f64],
  )?);

  if multiple_values_per_document {
    document.add(SortedSetDocValuesField::new(
      field_name,
      BytesRef::from_string(link_value),
    ));
    document.add(SortedNumericDocValuesField::new(
      format!("{field_name}INT"),
      i64::from(link_int),
    ));
    document.add(SortedNumericDocValuesField::new(
      format!("{field_name}FLOAT"),
      i64::from((link_int as f32).to_bits() as i32),
    ));
    document.add(SortedNumericDocValuesField::new(
      format!("{field_name}LONG"),
      link_long,
    ));
    document.add(SortedNumericDocValuesField::new(
      format!("{field_name}DOUBLE"),
      (link_long as f64).to_bits() as i64,
    ));
  } else {
    document.add(SortedDocValuesField::new(
      field_name,
      BytesRef::from_string(link_value),
    ));
    document.add(NumericDocValuesField::new(
      format!("{field_name}INT"),
      i64::from(link_int),
    ));
    document.add(FloatDocValuesField::new(
      format!("{field_name}FLOAT"),
      link_int as f32,
    ));
    document.add(NumericDocValuesField::new(
      format!("{field_name}LONG"),
      link_long,
    ));
    document.add(DoubleDocValuesField::new(
      format!("{field_name}DOUBLE"),
      link_long as f64,
    ));
  }
  if global_ordinal_join {
    document.add(SortedDocValuesField::new(
      "join_field",
      BytesRef::from_string(link_value),
    ));
  }
  Ok(())
}

fn create_expected_top_docs(
  query_value: &str,
  from: bool,
  score_mode: JoinScoreMode,
  context: &IndexIterationContext,
) -> TopDocs<ScoreDoc> {
  let hits_to_join_scores = if from {
    &context.from_hits_to_join_score[query_value]
  } else {
    &context.to_hits_to_join_score[query_value]
  };
  let mut hits = hits_to_join_scores.iter().collect::<Vec<_>>();
  hits.sort_by(|hit1, hit2| {
    let score1 = hit1.1.score(score_mode);
    let score2 = hit2.1.score(score_mode);

    let cmp = CoreHelper::compare_f32(score2, score1);
    if !cmp.is_eq() {
      return cmp;
    }
    hit1.0.cmp(hit2.0)
  });
  let mut score_docs = Vec::with_capacity(10.min(hits.len()));
  for &(doc, hit) in hits.iter().take(10) {
    score_docs.push(ScoreDoc::new(*doc, hit.score(score_mode)));
  }
  TopDocs::new(TotalHits::new(hits.len(), Relation::EqualTo), score_docs)
}

fn create_expected_result(
  query_value: &str,
  from: bool,
  top_level_reader: &DefaultCRReader,
  context: &IndexIterationContext,
) -> Result<FixedBitSet> {
  let (random_value_docs, link_value_documents) = if from {
    (&context.random_value_from_docs, &context.to_documents)
  } else {
    (&context.random_value_to_docs, &context.from_documents)
  };

  let mut expected_result = FixedBitSet::new(top_level_reader.max_doc()? as usize);
  let Some(matching_docs) = random_value_docs.get(query_value) else {
    return Ok(FixedBitSet::new(top_level_reader.max_doc()? as usize));
  };

  for &matching_doc in matching_docs {
    for link_value in &context.docs[matching_doc].link_values {
      let Some(other_matching_docs) = link_value_documents.get(link_value) else {
        continue;
      };

      for &other_side_doc in other_matching_docs {
        let postings_enum = get_term_postings_enum_with_flag(
          top_level_reader,
          "id",
          &BytesRef::from_string(&context.docs[other_side_doc].id),
          0,
        )?;
        debug_assert!(postings_enum.is_some());
        let doc = postings_enum.unwrap().next_doc()?;
        expected_result.set(doc as usize)?;
      }
    }
  }
  Ok(expected_result)
}

struct IndexIterationContext {
  random_unique_values: Vec<String>,
  random_from: Vec<bool>,
  // The four maps refer to the same RandomDoc instances by index.
  docs: Vec<RandomDoc>,
  from_documents: HashMap<String, Vec<usize>>,
  to_documents: HashMap<String, Vec<usize>>,
  random_value_from_docs: HashMap<String, Vec<usize>>,
  random_value_to_docs: HashMap<String, Vec<usize>>,

  from_hits_to_join_score: HashMap<String, HashMap<i32, JoinScore>>,
  to_hits_to_join_score: HashMap<String, HashMap<i32, JoinScore>>,

  ordinal_map: Option<Arc<OrdinalMap>>,

  dir: Arc<DirEnum>,
  searcher: DefaultIndexSearchCR,
}

impl IndexIterationContext {
  fn close(self) -> Result<()> {
    self.searcher.get_index_reader().close()?;
    self.dir.close()
  }
}

struct RandomDoc {
  id: String,
  link_values: Vec<String>,
}

impl RandomDoc {
  fn new(id: String, number_of_link_values: usize) -> Self {
    Self {
      id,
      link_values: Vec::with_capacity(number_of_link_values),
    }
  }
}

#[derive(Clone, Copy)]
struct JoinScore {
  min_score: f32,
  max_score: f32,
  total: f32,
  count: i32,
}

impl Default for JoinScore {
  fn default() -> Self {
    Self {
      min_score: f32::INFINITY,
      max_score: f32::NEG_INFINITY,
      total: 0.0,
      count: 0,
    }
  }
}

impl JoinScore {
  fn add_score(&mut self, score: f32) {
    if score > self.max_score {
      self.max_score = score;
    }
    if score < self.min_score {
      self.min_score = score;
    }
    self.total += score;
    self.count += 1;
  }

  fn score(&self, mode: JoinScoreMode) -> f32 {
    match mode {
      JoinScoreMode::None => 1.0,
      JoinScoreMode::Total => self.total,
      JoinScoreMode::Avg => self.total / self.count as f32,
      JoinScoreMode::Min => self.min_score,
      JoinScoreMode::Max => self.max_score,
    }
  }
}

struct BitSetCollector<'a> {
  bit_set: &'a mut FixedBitSet,
  doc_base: usize,
}

impl<'a> BitSetCollector<'a> {
  fn new(bit_set: &'a mut FixedBitSet) -> Self {
    Self {
      bit_set,
      doc_base: 0,
    }
  }
}

impl LeafCollector for BitSetCollector<'_> {
  type CompetitiveIterator<'a>
    = EmptyDISI
  where
    Self: 'a;

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, _scorer: &mut SC) -> Result<()> {
    self.bit_set.set(self.doc_base + doc as usize)
  }
}

impl SimpleCollector for BitSetCollector<'_> {
  fn do_set_next_reader<LR: LeafReader>(&mut self, context: &LeafReaderContext<LR>) -> Result<()> {
    self.doc_base = context.doc_base;
    Ok(())
  }
}

impl Collector for BitSetCollector<'_> {
  type LeafCollector<'a, IRC>
    = &'a mut Self
  where
    Self: 'a,
    IRC: IndexReaderContext + 'a;

  fn get_leaf_collector<'a, W, IRC, SIM>(
    &'a mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _weight: Option<&W>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::LeafCollector<'a, IRC>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext,
    W: Weight<IRC, SIM> + ?Sized,
    IndexSearcher<IRC, SIM>: Sync,
  {
    SimpleCollector::do_set_next_reader(self, context)?;
    Ok(self)
  }

  fn score_mode(&self) -> ScoreMode {
    ScoreMode::CompleteNoScores
  }
}

impl Display for BitSetCollector<'_> {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str(std::any::type_name::<Self>())
  }
}

// MultiCollector::wrap takes a homogeneous collection of collectors.
enum JoinCollector<'a, A, B> {
  BitSet(&'a mut A),
  TopScore(&'a mut B),
}

impl<A: Collector, B: Collector> Collector for JoinCollector<'_, A, B> {
  type LeafCollector<'a, IRC>
    = LeafCollectorEnum2<A::LeafCollector<'a, IRC>, B::LeafCollector<'a, IRC>>
  where
    Self: 'a,
    IRC: IndexReaderContext + 'a;

  fn get_leaf_collector<'a, W, IRC, SIM>(
    &'a mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    weight: Option<&W>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::LeafCollector<'a, IRC>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext,
    W: Weight<IRC, SIM> + ?Sized,
    IndexSearcher<IRC, SIM>: Sync,
  {
    match self {
      Self::BitSet(collector) => collector
        .get_leaf_collector(context, weight, searcher)
        .map(LeafCollectorEnum2::A),
      Self::TopScore(collector) => collector
        .get_leaf_collector(context, weight, searcher)
        .map(LeafCollectorEnum2::B),
    }
  }

  fn score_mode(&self) -> ScoreMode {
    match self {
      Self::BitSet(collector) => collector.score_mode(),
      Self::TopScore(collector) => collector.score_mode(),
    }
  }

  fn set_weight<W, IRC, SIM>(&self, weight: Option<&W>) -> Result<()>
  where
    SIM: Similarity,
    IRC: IndexReaderContext,
    W: Weight<IRC, SIM> + ?Sized,
  {
    match self {
      Self::BitSet(collector) => collector.set_weight(weight),
      Self::TopScore(collector) => collector.set_weight(weight),
    }
  }
}
