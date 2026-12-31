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

use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{AnalyzerTokenStreams, TokenStream};
use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::document::field_type::FieldType;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::term::Term;
use crate::core::search::boolean_clause::{BooleanClause, Occur};
use crate::core::search::query::Query;
use crate::core::search::term_query::TermQuery;
use crate::core::store::directory::DirEnum;
use crate::core::util::array_util::ArrayUtil;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::close::{Closeable, CloseableRef};
use crate::core::util::error::lucene_error::Result;
use crate::core::util::io_utils::IOUtils;
use crate::queries::mlt::more_like_this::MoreLikeThis;
use crate::queries::mlt::more_like_this_query::MoreLikeThisQuery;
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::analysis::mock_token_filter::{EMPTY_STOPSET, MockTokenFilter};
use crate::test_framework::core::analysis::mock_tokenizer::{KEYWORD, MockTokenizer, WHITESPACE};
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::query_utils::QueryUtils;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_searcher, new_text_field, random, random_from_seed,
};
use crate::test_framework::core::util::{DefaultCRReaderShared, DefaultIndexSearchCRShared};
use parking_lot::Mutex;
use rand::{Rng, RngExt, rngs::StdRng};
use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

const SHOP_TYPE: &str = "type";
const FOR_SALE: &str = "weSell";
const NOT_FOR_SALE: &str = "weDontSell";
const MIN_DOC_FREQ: i32 = 0;
const MIN_WORD_LEN: i32 = 1;
const MIN_TERM_FREQ: i32 = 1;

struct TestMoreLikeThis {
  directory: Arc<DirEnum>,
  reader: DefaultCRReaderShared,
  searcher: DefaultIndexSearchCRShared,
  mlt: MoreLikeThis<DefaultCRReaderShared>,
  mlt_analyzer: MockAnalyzer,
  analyzer: MockAnalyzer,
  field_to_type: HashMap<String, FieldType>,
}

impl TestMoreLikeThis {
  fn set_up<R: Rng + ?Sized>(random: &mut R) -> Result<Self> {
    let directory = new_directory_shared(random)?;
    let writer = RandomIndexWriter::new(random, directory.clone())?;
    let mut field_to_type = HashMap::new();

    // Add a series of documents with specific information for MoreLikeThis.
    Self::add_doc(&writer, random, "text", "lucene", &mut field_to_type)?;
    Self::add_doc(
      &writer,
      random,
      "text",
      "lucene release",
      &mut field_to_type,
    )?;
    Self::add_doc(&writer, random, "text", "apache", &mut field_to_type)?;
    Self::add_doc(&writer, random, "text", "apache lucene", &mut field_to_type)?;

    // Repeat with another set of terms, increasing their frequencies across fields.
    Self::add_doc(&writer, random, "text", "lucene2", &mut field_to_type)?;
    Self::add_doc(
      &writer,
      random,
      "text",
      "lucene2 release2",
      &mut field_to_type,
    )?;
    Self::add_doc(&writer, random, "text", "apache2", &mut field_to_type)?;
    Self::add_doc(
      &writer,
      random,
      "text",
      "apache2 lucene2",
      &mut field_to_type,
    )?;

    Self::add_doc(&writer, random, "text2", "lucene2", &mut field_to_type)?;
    Self::add_doc(
      &writer,
      random,
      "text2",
      "lucene2 release2",
      &mut field_to_type,
    )?;
    Self::add_doc(&writer, random, "text2", "apache2", &mut field_to_type)?;
    Self::add_doc(
      &writer,
      random,
      "text2",
      "apache2 lucene2",
      &mut field_to_type,
    )?;

    let reader = Arc::new(writer.get_reader(random)?);
    writer.close(random)?;
    let searcher = new_searcher(random, reader.clone())?;
    let analyzer = MockAnalyzer::with_automaton(random, WHITESPACE.clone(), false);
    let (mlt, mlt_analyzer) = Self::get_default_more_like_this(reader.clone(), random);
    Ok(Self {
      directory,
      reader,
      searcher,
      mlt,
      mlt_analyzer,
      analyzer,
      field_to_type,
    })
  }

  fn get_default_more_like_this<R: Rng + ?Sized>(
    reader: DefaultCRReaderShared,
    random: &mut R,
  ) -> (MoreLikeThis<DefaultCRReaderShared>, MockAnalyzer) {
    let mut mlt = MoreLikeThis::new(reader);
    let analyzer = MockAnalyzer::with_automaton(random, WHITESPACE.clone(), false);
    mlt.set_min_doc_freq(MIN_DOC_FREQ);
    mlt.set_min_term_freq(MIN_TERM_FREQ);
    mlt.set_min_word_len(MIN_WORD_LEN);
    (mlt, analyzer)
  }

  fn tear_down(&mut self) -> Result<()> {
    self.analyzer.close()?;
    self.reader.close()?;
    self.directory.close()?;
    self.field_to_type.clear();
    Ok(())
  }

  fn add_doc<R: Rng + ?Sized>(
    writer: &RandomIndexWriter<DirEnum>,
    random: &mut R,
    field_name: &str,
    text: &str,
    field_to_type: &mut HashMap<String, FieldType>,
  ) -> Result<()> {
    let mut doc = Document::new();
    doc.add(new_text_field(
      random,
      field_name,
      text,
      Store::Yes,
      field_to_type,
    )?);
    writer.add_document(random, doc)?;
    Ok(())
  }

  fn add_doc_with_values<R: Rng + ?Sized>(
    writer: &RandomIndexWriter<DirEnum>,
    random: &mut R,
    field_name: &str,
    texts: &[String],
    field_to_type: &mut HashMap<String, FieldType>,
  ) -> Result<()> {
    let mut doc = Document::new();
    for text in texts {
      doc.add(new_text_field(
        random,
        field_name,
        text.as_str(),
        Store::Yes,
        field_to_type,
      )?);
    }
    writer.add_document(random, doc)?;
    Ok(())
  }
}

#[test]
fn test_small_sample_from_corpus() -> Result<()> {
  let mut random = random();
  let mut test = TestMoreLikeThis::set_up(&mut random)?;
  // Add a series of documents with terms of decreasing document frequency.
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;
  for _ in 0..1980 {
    let mut doc = Document::new();
    doc.add(new_text_field(
      &mut random,
      "text",
      "filler",
      Store::Yes,
      &mut test.field_to_type,
    )?);
    writer.add_document(&mut random, doc)?;
  }
  for _ in 0..18 {
    let mut doc = Document::new();
    doc.add(new_text_field(
      &mut random,
      "one_percent",
      "all",
      Store::Yes,
      &mut test.field_to_type,
    )?);
    writer.add_document(&mut random, doc)?;
  }
  for _ in 0..2 {
    let mut doc = Document::new();
    doc.add(new_text_field(
      &mut random,
      "one_percent",
      "all",
      Store::Yes,
      &mut test.field_to_type,
    )?);
    doc.add(new_text_field(
      &mut random,
      "one_percent",
      "tenth",
      Store::Yes,
      &mut test.field_to_type,
    )?);
    writer.add_document(&mut random, doc)?;
  }
  let reader = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;

  // Configure MoreLikeThis for the sampled field.
  let mut mlt = MoreLikeThis::new(reader.clone());
  let mut analyzer = MockAnalyzer::with_automaton(&mut random, WHITESPACE.clone(), false);
  mlt.set_max_query_terms(3);
  mlt.set_min_doc_freq(1);
  mlt.set_min_term_freq(1);
  mlt.set_min_word_len(1);
  mlt.set_field_names(Some(vec!["one_percent".to_string()]));

  let Query::Boolean(query) = mlt.like_readers(
    "one_percent",
    [ReaderEnum::from("tenth tenth all")],
    Some(&analyzer),
  )?
  else {
    panic!("expected a BooleanQuery");
  };
  let clauses = query.clauses();
  assert_eq!(2, clauses.len());
  let Query::Term(term) = &clauses[0].query else {
    panic!("expected a TermQuery");
  };
  assert_eq!("all", term.get_term().text()?);
  let Query::Term(term) = &clauses[1].query else {
    panic!("expected a TermQuery");
  };
  assert_eq!("tenth", term.get_term().text()?);

  let Query::Boolean(query) = mlt.like_readers(
    "one_percent",
    [ReaderEnum::from("tenth all all")],
    Some(&analyzer),
  )?
  else {
    panic!("expected a BooleanQuery");
  };
  let clauses = query.clauses();
  assert_eq!(2, clauses.len());
  let Query::Term(term) = &clauses[0].query else {
    panic!("expected a TermQuery");
  };
  assert_eq!("all", term.get_term().text()?);
  let Query::Term(term) = &clauses[1].query else {
    panic!("expected a TermQuery");
  };
  assert_eq!("tenth", term.get_term().text()?);

  // Close the reader, directory, and analyzer.
  reader.close()?;
  dir.close()?;
  analyzer.close()?;
  test.tear_down()
}

#[test]
fn test_boost_factor() -> Result<()> {
  let mut test = TestMoreLikeThis::set_up(&mut random())?;
  let original_values = test.get_original_values()?;
  test.mlt.set_field_names(Some(vec!["text".to_string()]));
  test.mlt.set_boost(true);

  // Each term boost is multiplied by this factor.
  let boost_factor = 5.0;
  test.mlt.set_boost_factor(boost_factor);

  let Query::Boolean(query) = test.mlt.like_readers(
    "text",
    [ReaderEnum::from("lucene release")],
    Some(&test.mlt_analyzer),
  )?
  else {
    panic!("expected a BooleanQuery");
  };
  let clauses = query.clauses();
  assert_eq!(original_values.len(), clauses.len());
  for clause in clauses {
    let Query::Boost(bq) = &clause.query else {
      panic!("expected a BoostQuery");
    };
    let Query::Term(tq) = bq.get_query() else {
      panic!("expected a TermQuery");
    };
    let term = tq.get_term();
    let text = term.text()?;
    let term_boost = original_values
      .get(text.as_ref())
      .unwrap_or_else(|| panic!("expected term {text}"));
    let total_boost = term_boost * boost_factor;
    assert!(
      (total_boost - bq.get_boost()).abs() <= 0.0001,
      "expected boost {total_boost} for term {text}, got {}",
      bq.get_boost()
    );
  }
  test.tear_down()
}

impl TestMoreLikeThis {
  fn get_original_values(&mut self) -> Result<HashMap<String, f32>> {
    let mut original_values = HashMap::new();
    self.mlt.set_field_names(Some(vec!["text".to_string()]));
    self.mlt.set_boost(true);
    let Query::Boolean(query) = self.mlt.like_readers(
      "text",
      [ReaderEnum::from("lucene release")],
      Some(&self.mlt_analyzer),
    )?
    else {
      panic!("expected a BooleanQuery");
    };
    for clause in query.clauses() {
      let Query::Boost(bq) = &clause.query else {
        panic!("expected a BoostQuery");
      };
      let Query::Term(tq) = bq.get_query() else {
        panic!("expected a TermQuery");
      };
      original_values.insert(tq.get_term().text()?.into_owned(), bq.get_boost());
    }
    Ok(original_values)
  }
}

// LUCENE-3326
#[test]
fn test_multi_fields() -> Result<()> {
  let mut test = TestMoreLikeThis::set_up(&mut random())?;
  test
    .mlt
    .set_field_names(Some(vec!["text".to_string(), "foobar".to_string()]));
  test.mlt.like_readers(
    "foobar",
    [ReaderEnum::from("this is a test")],
    Some(&test.mlt_analyzer),
  )?;
  test.tear_down()
}

// LUCENE-5725
#[test]
fn test_multi_values() -> Result<()> {
  let mut random = random();
  let mut test = TestMoreLikeThis::set_up(&mut random)?;
  let analyzer = MockAnalyzer::with_automaton(&mut random, KEYWORD.clone(), false);
  test.mlt.set_field_names(Some(vec!["text".to_string()]));

  let Query::Boolean(query) = test.mlt.like_readers(
    "text",
    ["lucene", "lucene release", "apache", "apache lucene"].map(ReaderEnum::from),
    Some(&analyzer),
  )?
  else {
    panic!("expected a BooleanQuery");
  };
  let clauses = query.clauses();
  assert_eq!(2, clauses.len());
  for clause in clauses {
    let Query::Term(term) = &clause.query else {
      panic!("expected a TermQuery");
    };
    assert!(
      [
        Term::from_text("text", "lucene"),
        Term::from_text("text", "apache"),
      ]
      .contains(term.get_term().as_ref())
    );
  }
  test.tear_down()
}

#[test]
fn test_seed_document_map_min_term_frequency_set_should_build_query_according_to_correct_term_frequencies()
-> Result<()> {
  let mut test = TestMoreLikeThis::set_up(&mut random())?;
  test.mlt.set_min_term_freq(3);
  let mlt_field1 = "text";
  let mlt_field2 = "text2";
  test
    .mlt
    .set_field_names(Some(vec![mlt_field1.to_string(), mlt_field2.to_string()]));

  let text_value = "apache apache lucene lucene lucene";
  let seed_document = HashMap::from([
    (mlt_field1.to_string(), vec![Some(text_value)]),
    (mlt_field2.to_string(), vec![Some(text_value)]),
  ]);

  let Query::Boolean(query) = test
    .mlt
    .like_filtered_document(&seed_document, Some(&test.mlt_analyzer))?
  else {
    panic!("expected a BooleanQuery");
  };
  let clauses = query.clauses();
  assert_eq!(1, clauses.len());
  for clause in clauses {
    let Query::Term(term) = &clause.query else {
      panic!("expected a TermQuery");
    };
    assert_eq!(
      &Term::from_text(mlt_field1, "lucene"),
      term.get_term().as_ref()
    );
  }
  test.analyzer.close()?;
  test.tear_down()
}

#[test]
fn test_seed_document_map_min_term_frequency_set_mlt_field_set_should_build_query_according_to_correct_term_frequencies_and_field()
-> Result<()> {
  let mut test = TestMoreLikeThis::set_up(&mut random())?;
  test.mlt.set_min_term_freq(3);
  let mlt_field = "text";
  test.mlt.set_field_names(Some(vec![mlt_field.to_string()]));

  let sample_field2 = "text2";
  let text_value1 = "apache apache lucene lucene";
  let text_value2 = "apache2 apache2 lucene2 lucene2 lucene2";
  let seed_document = HashMap::from([
    (mlt_field.to_string(), vec![Some(text_value1)]),
    (sample_field2.to_string(), vec![Some(text_value2)]),
  ]);

  let Query::Boolean(query) = test
    .mlt
    .like_filtered_document(&seed_document, Some(&test.mlt_analyzer))?
  else {
    panic!("expected a BooleanQuery");
  };
  let clauses = query.clauses();
  let unexpected_terms = HashSet::from([
    // These terms are below the term frequency threshold.
    Term::from_text(mlt_field, "apache"),
    Term::from_text(mlt_field, "lucene"),
    Term::from_text(mlt_field, "apache2"),
    // This term is from the other input field.
    Term::from_text(mlt_field, "lucene2"),
  ]);
  // Verify that the query excludes all unexpected terms.
  for clause in clauses {
    let Query::Term(term) = &clause.query else {
      panic!("expected a TermQuery");
    };
    assert!(
      !unexpected_terms.contains(term.get_term().as_ref()),
      "unexpected term {:?}",
      term.get_term()
    );
  }
  assert_eq!(0, clauses.len());
  test.analyzer.close()?;
  test.tear_down()
}

#[test]
fn test_seed_document_map_query_fields_set_should_build_query_from_specified_fieldnames_only()
-> Result<()> {
  let mut test = TestMoreLikeThis::set_up(&mut random())?;
  test.mlt.set_min_term_freq(2);
  let mlt_field = "text";
  test.mlt.set_field_names(Some(vec![mlt_field.to_string()]));

  let not_mlt_field = "text2";
  let text_value1 = "apache apache lucene lucene";
  let text_value2 = "apache2 apache2 lucene2 lucene2 lucene2";
  let seed_document = HashMap::from([
    (mlt_field.to_string(), vec![Some(text_value1)]),
    (not_mlt_field.to_string(), vec![Some(text_value2)]),
  ]);

  let expected_terms = HashSet::from([
    Term::from_text(mlt_field, "apache"),
    Term::from_text(mlt_field, "lucene"),
  ]);
  let unexpected_terms = HashSet::from([
    Term::from_text(mlt_field, "apache2"),
    Term::from_text(mlt_field, "lucene2"),
    Term::from_text(not_mlt_field, "apache2"),
    Term::from_text(not_mlt_field, "lucene2"),
  ]);

  let Query::Boolean(query) = test
    .mlt
    .like_filtered_document(&seed_document, Some(&test.mlt_analyzer))?
  else {
    panic!("expected a BooleanQuery");
  };
  let clauses = query.clauses();
  let mut clause_terms = HashSet::new();
  for clause in clauses {
    let Query::Term(term) = &clause.query else {
      panic!("expected a TermQuery");
    };
    clause_terms.insert(term.get_term());
  }

  assert_eq!(2, clauses.len());
  // Verify that the query excludes all unexpected terms.
  for clause in clauses {
    let Query::Term(term) = &clause.query else {
      panic!("expected a TermQuery");
    };
    assert!(
      !unexpected_terms.contains(term.get_term().as_ref()),
      "unexpected term {:?}",
      term.get_term()
    );
  }
  // Verify that the query includes every expected term.
  for expected_term in expected_terms {
    assert!(
      clause_terms.contains(&expected_term),
      "missing term {expected_term:?}"
    );
  }
  test.tear_down()
}

#[test]
fn test_more_like_this_query() -> Result<()> {
  // Check the basic query contracts, including equality and hashing.
  let mut random = random();
  let mut test = TestMoreLikeThis::set_up(&mut random)?;

  let query = MoreLikeThisQuery::new(
    ["this", "is", "a", "test"]
      .into_iter()
      .map(str::to_owned)
      .collect(),
    vec!["text".to_string()],
    "text",
  );
  QueryUtils::check_from_searcher(&mut random, query, &test.searcher)?;
  test.tear_down()
}

#[test]
fn test_top_n() -> Result<()> {
  let mut random = random();
  let mut test = TestMoreLikeThis::set_up(&mut random)?;
  let num_docs = 100;
  let top_n = 25;

  // Add a series of documents with terms of decreasing document frequency.
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;
  for index in 0..num_docs {
    TestMoreLikeThis::add_doc_with_values(
      &writer,
      &mut random,
      "text",
      &TestMoreLikeThis::generate_str_seq(0, index + 1),
      &mut test.field_to_type,
    )?;
  }
  let reader = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;

  // Configure MoreLikeThis to keep only the top N terms.
  (test.mlt, test.mlt_analyzer) =
    TestMoreLikeThis::get_default_more_like_this(reader.clone(), &mut random);
  test.mlt.set_max_query_terms(top_n as i32);
  test.mlt.set_field_names(Some(vec!["text".to_string()]));

  // Generate the MoreLikeThis query from text containing all indexed terms.
  let mut like_text = String::new();
  for text in TestMoreLikeThis::generate_str_seq(0, num_docs) {
    like_text.push_str(&text);
    like_text.push(' ');
  }
  let Query::Boolean(query) = test.mlt.like_readers(
    "text",
    [ReaderEnum::from(like_text)],
    Some(&test.mlt_analyzer),
  )?
  else {
    panic!("expected a BooleanQuery");
  };

  // The best terms are the top N by IDF.
  let clauses = query.clauses();
  assert_eq!(top_n, clauses.len());
  let expected_terms = TestMoreLikeThis::generate_str_seq(num_docs - top_n, top_n)
    .into_iter()
    .map(|text| Term::from_text("text", text))
    .collect::<Vec<_>>();
  for clause in clauses {
    let Query::Term(term) = &clause.query else {
      panic!("expected a TermQuery");
    };
    assert!(expected_terms.contains(term.get_term().as_ref()));
  }

  // Close the reader, directory, and analyzer.
  reader.close()?;
  dir.close()?;
  test.analyzer.close()?;
  test.tear_down()
}

impl TestMoreLikeThis {
  fn generate_str_seq(from: usize, size: usize) -> Vec<String> {
    (from..from + size).map(|value| value.to_string()).collect()
  }

  fn add_shop_doc<R: Rng + ?Sized>(
    &mut self,
    writer: &RandomIndexWriter<DirEnum>,
    random: &mut R,
    shop_type: &str,
    we_sell: &[&str],
    we_dont_sell: &[&str],
    is_input: bool,
  ) -> Result<()> {
    let mut doc = Document::new();
    doc.add(new_text_field(
      random,
      SHOP_TYPE,
      shop_type,
      Store::Yes,
      &mut self.field_to_type,
    )?);
    for &item in we_sell {
      doc.add(new_text_field(
        random,
        FOR_SALE,
        item,
        Store::Yes,
        &mut self.field_to_type,
      )?);
    }
    for &item in we_dont_sell {
      doc.add(new_text_field(
        random,
        NOT_FOR_SALE,
        item,
        Store::Yes,
        &mut self.field_to_type,
      )?);
    }
    if is_input {
      doc.add(
        crate::core::document::string_field::StringField::from_string(
          "_mlt_input",
          "yes",
          Store::No,
        )?,
      );
    }
    writer.add_document(random, doc)?;
    Ok(())
  }
}

// <https://issues.apache.org/jira/browse/LUCENE-7161>
#[test]
fn test_multi_field_should_return_per_field_boolean_query() -> Result<()> {
  let mut random = random();
  let mut test = TestMoreLikeThis::set_up(&mut random)?;
  let test_result = catch_unwind(AssertUnwindSafe(|| {
    let mut reader = None;
    let dir = new_directory_shared(&mut random)?;
    let mut analyzer = MockAnalyzer::with_automaton(&mut random, WHITESPACE.clone(), false);
    let result = catch_unwind(AssertUnwindSafe(|| {
      let max_query_terms = 25;

      let it_shop_item_for_sale = [
        "watch",
        "ipod",
        "asrock",
        "imac",
        "macbookpro",
        "monitor",
        "keyboard",
        "mouse",
        "speakers",
      ];
      let it_shop_item_not_for_sale = ["tie", "trousers", "shoes", "skirt", "hat"];

      let clothes_shop_item_for_sale = ["tie", "trousers", "shoes", "skirt", "hat"];
      let clothes_shop_item_not_for_sale = [
        "watch",
        "ipod",
        "asrock",
        "imac",
        "macbookpro",
        "monitor",
        "keyboard",
        "mouse",
        "speakers",
      ];

      // Add a series of shop documents.
      let writer = RandomIndexWriter::new(&mut random, dir.clone())?;
      for _ in 0..300 {
        test.add_shop_doc(
          &writer,
          &mut random,
          "it",
          &it_shop_item_for_sale,
          &it_shop_item_not_for_sale,
          false,
        )?;
      }
      for _ in 0..300 {
        test.add_shop_doc(
          &writer,
          &mut random,
          "clothes",
          &clothes_shop_item_for_sale,
          &clothes_shop_item_not_for_sale,
          false,
        )?;
      }
      // The input document is a clothes shop.
      test.add_shop_doc(
        &writer,
        &mut random,
        "clothes",
        &clothes_shop_item_for_sale,
        &clothes_shop_item_not_for_sale,
        true,
      )?;
      let mlt_reader = reader
        .insert(Arc::new(writer.get_reader(&mut random)?))
        .clone();
      writer.close(&mut random)?;

      // A merge may change document IDs, so look up the input in the final reader.
      let searcher = crate::core::search::index_searcher::from_reader(mlt_reader.clone())?;
      let hits = searcher.search(TermQuery::new(Term::from_text("_mlt_input", "yes")), 2)?;
      assert_eq!(1, hits.score_docs.len());
      let input_doc_id = hits.score_docs[0].doc;

      // Configure MoreLikeThis to extract terms from both shop fields.
      let (mut mlt, mlt_analyzer) =
        TestMoreLikeThis::get_default_more_like_this(mlt_reader, &mut random);
      mlt.set_max_query_terms(max_query_terms);
      mlt.set_field_names(Some(vec![FOR_SALE.to_string(), NOT_FOR_SALE.to_string()]));

      // Generate the MoreLikeThis query using the clothes-shop document.
      let Query::Boolean(query) = mlt.like(input_doc_id, Some(&mlt_analyzer))? else {
        panic!("expected a BooleanQuery");
      };
      let clauses = query.clauses();
      let mut expected_clauses = Vec::new();
      for item in clothes_shop_item_for_sale {
        expected_clauses.push(BooleanClause::new(
          TermQuery::new(Term::from_text(FOR_SALE, item)),
          Occur::Should,
        ));
      }
      for item in clothes_shop_item_not_for_sale {
        expected_clauses.push(BooleanClause::new(
          TermQuery::new(Term::from_text(NOT_FOR_SALE, item)),
          Occur::Should,
        ));
      }
      for clause in expected_clauses {
        assert!(clauses.contains(&clause));
      }
      Ok(())
    }));

    // Clean up the reader, directory, and analyzer even if the test fails.
    let close_result = catch_unwind(AssertUnwindSafe(|| {
      if let Some(reader) = reader {
        reader.close()?;
      }
      dir.close()?;
      analyzer.close()
    }));
    IOUtils::finally_caught_result(result, close_result)
  }));
  let tear_down_result = catch_unwind(AssertUnwindSafe(|| test.tear_down()));
  IOUtils::use_or_suppress_caught_result(test_result, tear_down_result)
}

#[test]
fn test_custom_frequency() -> Result<()> {
  let mut random = random();
  let mut test = TestMoreLikeThis::set_up(&mut random)?;
  // The analyzer reads a delimited term frequency such as "foo|2 bar|3".
  let analyzer = CustomFrequencyAnalyzer {
    stored_value: AnalyzerStoredValue::new(),
    random: Mutex::new(random),
  };
  test.mlt.set_field_names(Some(vec!["text".to_string()]));
  test.mlt.set_boost(true);

  let Query::Boolean(query) = test.mlt.like_readers(
    "text",
    [ReaderEnum::from("lucene|10 release|1")],
    Some(&analyzer),
  )?
  else {
    panic!("expected a BooleanQuery");
  };
  let mut boost10 = 0.0;
  for clause in query.clauses() {
    let Query::Boost(boost) = &clause.query else {
      panic!("expected a BoostQuery");
    };
    let Query::Term(term) = boost.get_query() else {
      panic!("expected a TermQuery");
    };
    if term.get_term().text()? == "lucene" {
      boost10 += f64::from(boost.get_boost());
    }
  }

  let Query::Boolean(query) = test.mlt.like_readers(
    "text",
    [ReaderEnum::from("lucene|1 release|1")],
    Some(&analyzer),
  )?
  else {
    panic!("expected a BooleanQuery");
  };
  let mut boost1 = 0.0;
  for clause in query.clauses() {
    let Query::Boost(boost) = &clause.query else {
      panic!("expected a BoostQuery");
    };
    let Query::Term(term) = boost.get_query() else {
      panic!("expected a TermQuery");
    };
    if term.get_term().text()? == "lucene" {
      boost1 += f64::from(boost.get_boost());
    }
  }

  // The custom frequencies should give "lucene|10" a higher boost than "lucene|1".
  assert!(
    boost10 > boost1,
    "{boost10} should be greater than {boost1}"
  );
  test.tear_down()
}

struct CustomFrequencyAnalyzer {
  stored_value: AnalyzerStoredValue,
  random: Mutex<StdRng>,
}

impl Analyzer for CustomFrequencyAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let random = random_from_seed(self.random.lock().random());
    let tokenizer = MockTokenizer::with_automaton(random, WHITESPACE.clone(), false, 100);
    let filter = MockTokenFilter::new(tokenizer, EMPTY_STOPSET.clone());
    let input = self.add_custom_token_filter(filter);
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(input)),
      None,
    ))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

impl CustomFrequencyAnalyzer {
  fn add_custom_token_filter<T: TokenStream<Attrs = Attributes>>(
    &self,
    mut input: T,
  ) -> CustomFrequencyTokenFilter<T> {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm, AttributeKey::TermFrequency]);
    CustomFrequencyTokenFilter {
      base: TokenFilterBase::new(input),
    }
  }
}

crate::impl_analyzer_close!(CustomFrequencyAnalyzer);

struct CustomFrequencyTokenFilter<T> {
  base: TokenFilterBase<T>,
}

impl<T: TokenStream<Attrs = Attributes>> Closeable for CustomFrequencyTokenFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

impl<T: TokenStream<Attrs = Attributes>> TokenStream for CustomFrequencyTokenFilter<T> {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    if !self.base.input.increment_token()? {
      return Ok(false);
    }

    let attributes = self.get_attribute_source_mut();
    let length = attributes.length()?;
    if let Some(separator) = attributes.buffer()?[..length]
      .iter()
      .position(|&c| c == '|')
    {
      attributes.set_length(separator)?;
      let offset = separator + 1;
      let frequency = ArrayUtil::parse_int_default(attributes.buffer()?, offset, length - offset)?;
      attributes.set_term_frequency(frequency)?;
    }
    Ok(true)
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()
  }

  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    self.base.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.base.get_attribute_source_mut()
  }
}

impl<T: TokenStream<Attrs = Attributes>> TokenFilter for CustomFrequencyTokenFilter<T> {}

// TODO: Add tests for MoreLikeThisQuery.
