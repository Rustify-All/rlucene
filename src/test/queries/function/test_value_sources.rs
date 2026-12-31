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
use crate::core::document::field::Store;
use crate::core::document::sorted_doc_values_field::SortedDocValuesField;
use crate::core::document::string_field::StringField;
use crate::core::document::text_field::TextField;
use crate::core::index::BytesRef;
use crate::core::index::index_reader::Identity;
use crate::core::index::term::Term;
use crate::core::search::approximation_disi::{ApproximationBitSetAccess, ApproximationDISI};
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions,
};
use crate::core::search::double_values_source::DoubleValuesSourceEnum;
use crate::core::search::explanation::Explanation;
use crate::core::search::field_value_hit_queue::TopFieldScoreDoc;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{
  Query, QueryBase, QueryRef, QueryWeight, QueryWeightSs, QueryWeightSsScorer,
};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::scorable::{FixedScore, Scorable};
use crate::core::search::score_doc::ScoreDoc;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer::{Scorer, TwoPhaseState};
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::classic_similarity;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::sort::Sort;
use crate::core::search::sort_field::{SortField, SortFieldType};
use crate::core::search::term_query::TermQuery;
use crate::core::search::top_docs::TopDocsLike;
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::search::weight::{DefaultScorerSupplier, Weight};
use crate::core::util::accountable::Accountable;
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::number::format_java_float;
use crate::queries::function::function_score_query::FunctionScoreQuery;
use crate::queries::function::function_values::FloatRange;
use crate::queries::function::value_source::WrappedDoubleValuesSource;
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::check_hits::CheckHits;
use crate::test_framework::core::search::similarity::search_similarity;
use crate::test_framework::core::util::DefaultIndexSearchCRShared;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config_with_analyzer, new_log_merge_policy, new_searcher,
  new_searcher_with_reader_and_similarity, random,
};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, LazyLock};

use crate::core::document::numeric_doc_values_field::NumericDocValuesField;
use crate::core::document::sorted_numeric_doc_values_field::SortedNumericDocValuesField;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::sorted_numeric_selector::SortedNumericSelectorType;
use crate::core::util::numeric_utils::NumericUtils;
use crate::queries::function::docvalues::float_doc_values::FloatDocValues;
use crate::queries::function::function_query::FunctionQuery;
use crate::queries::function::function_values::FunctionValues;
use crate::queries::function::value_source::ValueSource;
use crate::queries::function::valuesource::bytes_ref_field_source::BytesRefFieldSource;
use crate::queries::function::valuesource::const_value_source::ConstValueSource;
use crate::queries::function::valuesource::div_float_function::DivFloatFunction;
use crate::queries::function::valuesource::doc_freq_value_source::DocFreqValueSource;
use crate::queries::function::valuesource::double_const_value_source::DoubleConstValueSource;
use crate::queries::function::valuesource::double_field_source::DoubleFieldSource;
use crate::queries::function::valuesource::float_field_source::FloatFieldSource;
use crate::queries::function::valuesource::idf_value_source::IDFValueSource;
use crate::queries::function::valuesource::if_function::IfFunction;
use crate::queries::function::valuesource::int_field_source::IntFieldSource;
use crate::queries::function::valuesource::join_doc_freq_value_source::JoinDocFreqValueSource;
use crate::queries::function::valuesource::linear_float_function::LinearFloatFunction;
use crate::queries::function::valuesource::literal_value_source::LiteralValueSource;
use crate::queries::function::valuesource::long_field_source::LongFieldSource;
use crate::queries::function::valuesource::max_doc_value_source::MaxDocValueSource;
use crate::queries::function::valuesource::max_float_function::MaxFloatFunction;
use crate::queries::function::valuesource::min_float_function::MinFloatFunction;
use crate::queries::function::valuesource::multi_bool_function::{
  MultiBoolFunction, MultiBoolFunctionSource,
};
use crate::queries::function::valuesource::multi_function::{
  all_exists, all_exists_two, any_exists, any_exists_two,
};
use crate::queries::function::valuesource::multi_valued_double_field_source::MultiValuedDoubleFieldSource;
use crate::queries::function::valuesource::multi_valued_float_field_source::MultiValuedFloatFieldSource;
use crate::queries::function::valuesource::multi_valued_int_field_source::MultiValuedIntFieldSource;
use crate::queries::function::valuesource::multi_valued_long_field_source::MultiValuedLongFieldSource;
use crate::queries::function::valuesource::norm_value_source::NormValueSource;
use crate::queries::function::valuesource::num_docs_value_source::NumDocsValueSource;
use crate::queries::function::valuesource::pow_float_function::PowFloatFunction;
use crate::queries::function::valuesource::product_float_function::ProductFloatFunction;
use crate::queries::function::valuesource::range_map_float_function::RangeMapFloatFunction;
use crate::queries::function::valuesource::reciprocal_float_function::ReciprocalFloatFunction;
use crate::queries::function::valuesource::scale_float_function::ScaleFloatFunction;
use crate::queries::function::valuesource::sum_float_function::SumFloatFunction;
use crate::queries::function::valuesource::sum_total_term_freq_value_source::SumTotalTermFreqValueSource;
use crate::queries::function::valuesource::term_freq_value_source::TermFreqValueSource;
use crate::queries::function::valuesource::tf_value_source::TFValueSource;
use crate::queries::function::valuesource::total_term_freq_value_source::TotalTermFreqValueSource;
use std::fmt::{self, Display, Formatter};

// TODO: Add a separate doc values test.
/// Basic tests for function queries.
#[allow(dead_code)] // for quick search
struct TestValueSources;

static SEARCHER: LazyLock<DefaultIndexSearchCRShared> =
  LazyLock::new(|| TestValueSources::before_class().expect("create the ValueSources test index"));

static BOGUS_FLOAT_VS: LazyLock<FloatFieldSource> =
  LazyLock::new(|| FloatFieldSource::new("bogus_field"));
static BOGUS_DOUBLE_VS: LazyLock<DoubleFieldSource> =
  LazyLock::new(|| DoubleFieldSource::new("bogus_field"));
static BOGUS_INT_VS: LazyLock<IntFieldSource> =
  LazyLock::new(|| IntFieldSource::new("bogus_field"));
static BOGUS_LONG_VS: LazyLock<LongFieldSource> =
  LazyLock::new(|| LongFieldSource::new("bogus_field"));
const DOCUMENTS: [[&str; 13]; 2] = [
  // id, double, float, int, long, string, text, three values for floatMv and doubleMv,
  // then three values for intMv and longMv.
  [
    "0",
    "3.63",
    "5.2",
    "35",
    "4343",
    "test",
    "this is a test test test",
    "2.13",
    "3.69",
    "0.11",
    "1",
    "7",
    "5",
  ],
  [
    "1",
    "5.65",
    "9.3",
    "54",
    "1954",
    "bar",
    "second test",
    "12.79",
    "123.456",
    "0.01",
    "12",
    "900",
    "3",
  ],
];

impl TestValueSources {
  fn before_class() -> Result<DefaultIndexSearchCRShared> {
    let mut random = random();
    let dir = new_directory_shared(&mut random)?;
    let analyzer = MockAnalyzer::new(&mut random);
    let mut iw_config = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
    iw_config.set_merge_policy(new_log_merge_policy(&mut random)?);
    let iw = RandomIndexWriter::with_config(&mut random, dir, iw_config);
    for doc in DOCUMENTS {
      let mut document = Document::new();
      document.add(StringField::from_string("id", doc[0], Store::No)?);
      document.add(SortedDocValuesField::new(
        "id",
        BytesRef::from_string(doc[0]),
      ));
      document.add(NumericDocValuesField::new(
        "double",
        doc[1].parse::<f64>().unwrap().to_bits() as i64,
      ));
      document.add(NumericDocValuesField::new(
        "float",
        i64::from(doc[2].parse::<f32>().unwrap().to_bits() as i32),
      ));
      document.add(NumericDocValuesField::new(
        "int",
        i64::from(doc[3].parse::<i32>()?),
      ));
      document.add(NumericDocValuesField::new("long", doc[4].parse::<i64>()?));
      document.add(StringField::from_string("string", doc[5], Store::No)?);
      document.add(SortedDocValuesField::new(
        "string",
        BytesRef::from_string(doc[5]),
      ));
      document.add(TextField::from_string("text", doc[6], Store::No)?);
      document.add(SortedNumericDocValuesField::new(
        "floatMv",
        i64::from(NumericUtils::float_to_sortable_int(
          doc[7].parse::<f32>().unwrap(),
        )),
      ));
      document.add(SortedNumericDocValuesField::new(
        "floatMv",
        i64::from(NumericUtils::float_to_sortable_int(
          doc[8].parse::<f32>().unwrap(),
        )),
      ));
      document.add(SortedNumericDocValuesField::new(
        "floatMv",
        i64::from(NumericUtils::float_to_sortable_int(
          doc[9].parse::<f32>().unwrap(),
        )),
      ));
      document.add(SortedNumericDocValuesField::new(
        "doubleMv",
        NumericUtils::double_to_sortable_long(doc[7].parse::<f64>().unwrap()),
      ));
      document.add(SortedNumericDocValuesField::new(
        "doubleMv",
        NumericUtils::double_to_sortable_long(doc[8].parse::<f64>().unwrap()),
      ));
      document.add(SortedNumericDocValuesField::new(
        "doubleMv",
        NumericUtils::double_to_sortable_long(doc[9].parse::<f64>().unwrap()),
      ));
      document.add(SortedNumericDocValuesField::new(
        "intMv",
        doc[10].parse::<i64>()?,
      ));
      document.add(SortedNumericDocValuesField::new(
        "intMv",
        doc[11].parse::<i64>()?,
      ));
      document.add(SortedNumericDocValuesField::new(
        "intMv",
        doc[12].parse::<i64>()?,
      ));
      document.add(SortedNumericDocValuesField::new(
        "longMv",
        doc[10].parse::<i64>()?,
      ));
      document.add(SortedNumericDocValuesField::new(
        "longMv",
        doc[11].parse::<i64>()?,
      ));
      document.add(SortedNumericDocValuesField::new(
        "longMv",
        doc[12].parse::<i64>()?,
      ));
      iw.add_document(&mut random, document)?;
    }

    let reader = iw.get_reader(&mut random)?;
    let searcher = new_searcher(&mut random, Arc::new(reader))?;
    iw.close(&mut random)?;
    Ok(searcher)
  }
}

#[test]
fn test_const() -> Result<()> {
  let vs = ConstValueSource::new(0.3);
  assert_hits(&SEARCHER, FunctionQuery::new(vs), [0.3, 0.3])?;
  assert_all_exist(&SEARCHER, &vs)
}

#[test]
fn test_div() -> Result<()> {
  let vs = DivFloatFunction::new(ConstValueSource::new(10.0), ConstValueSource::new(5.0));
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [2.0, 2.0])?;
  assert_all_exist(&SEARCHER, &vs)?;
  let vs = DivFloatFunction::new(ConstValueSource::new(10.0), BOGUS_FLOAT_VS.clone());
  assert_none_exist(&SEARCHER, &vs)?;
  let vs = DivFloatFunction::new(BOGUS_FLOAT_VS.clone(), ConstValueSource::new(10.0));
  assert_none_exist(&SEARCHER, &vs)
}

#[test]
fn test_doc_freq() -> Result<()> {
  let vs = DocFreqValueSource::new("bogus", "bogus", "text", BytesRef::from_string("test"));
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [2.0, 2.0])?;
  assert_all_exist(&SEARCHER, &vs)
}

#[test]
fn test_double_const() -> Result<()> {
  let vs = DoubleConstValueSource::new(0.3);
  assert_hits(&SEARCHER, FunctionQuery::new(vs), [0.3, 0.3])?;
  assert_all_exist(&SEARCHER, &vs)
}

#[test]
fn test_double() -> Result<()> {
  let vs = DoubleFieldSource::new("double");
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [3.63, 5.65])?;
  assert_all_exist(&SEARCHER, &vs)?;
  assert_none_exist(&SEARCHER, &*BOGUS_DOUBLE_VS)
}

#[test]
fn test_double_multi_valued() -> Result<()> {
  let vs = MultiValuedDoubleFieldSource::new("doubleMv", SortedNumericSelectorType::Max);
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [3.69, 123.456])?;
  assert_all_exist(&SEARCHER, &vs)?;

  let vs = MultiValuedDoubleFieldSource::new("doubleMv", SortedNumericSelectorType::Min);
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [0.11, 0.01])?;
  assert_all_exist(&SEARCHER, &vs)
}

#[test]
fn test_float() -> Result<()> {
  let vs = FloatFieldSource::new("float");
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [5.2, 9.3])?;
  assert_all_exist(&SEARCHER, &vs)?;
  assert_none_exist(&SEARCHER, &*BOGUS_FLOAT_VS)
}

#[test]
fn test_float_multi_valued() -> Result<()> {
  let vs = MultiValuedFloatFieldSource::new("floatMv", SortedNumericSelectorType::Max);
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [3.69, 123.456])?;
  assert_all_exist(&SEARCHER, &vs)?;

  let vs = MultiValuedFloatFieldSource::new("floatMv", SortedNumericSelectorType::Min);
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [0.11, 0.01])?;
  assert_all_exist(&SEARCHER, &vs)
}

#[test]
fn test_idf() -> Result<()> {
  // Use the same reader with ClassicSimilarity without changing the shared searcher.
  let searcher = new_searcher_with_reader_and_similarity(
    SEARCHER.get_index_reader().clone(),
    search_similarity(classic_similarity::new()),
  )?;
  let vs = IDFValueSource::new("bogus", "bogus", "text", BytesRef::from_string("test"));
  assert_hits(&searcher, FunctionQuery::new(vs.clone()), [1.0, 1.0])?;
  assert_all_exist(&searcher, &vs)
}

#[test]
fn test_if() -> Result<()> {
  let vs = IfFunction::new(
    BytesRefFieldSource::new("id"),
    ConstValueSource::new(1.0), // match
    ConstValueSource::new(2.0),
  );
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [1.0, 1.0])?;
  assert_all_exist(&SEARCHER, &vs)?;

  // The literal exists, so even "false" selects the true branch.
  let vs = IfFunction::new(
    LiteralValueSource::new("false"),
    ConstValueSource::new(1.0), // match
    ConstValueSource::new(2.0),
  );
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [1.0, 1.0])?;
  assert_all_exist(&SEARCHER, &vs)?;

  // A missing condition selects the false branch.
  let vs = IfFunction::new(
    BOGUS_FLOAT_VS.clone(),
    ConstValueSource::new(1.0),
    ConstValueSource::new(2.0), // match
  );
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [2.0, 2.0])?;
  assert_all_exist(&SEARCHER, &vs)?;

  // The selected value may itself be missing.
  let vs = IfFunction::new(
    BytesRefFieldSource::new("id"),
    BOGUS_FLOAT_VS.clone(), // match
    ConstValueSource::new(1.0),
  );
  assert_none_exist(&SEARCHER, &vs)
}

#[test]
fn test_int() -> Result<()> {
  let vs = IntFieldSource::new("int");
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [35.0, 54.0])?;
  assert_all_exist(&SEARCHER, &vs)?;
  assert_none_exist(&SEARCHER, &*BOGUS_INT_VS)
}

#[test]
fn test_int_multi_valued() -> Result<()> {
  let vs = MultiValuedIntFieldSource::new("intMv", SortedNumericSelectorType::Max);
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [7.0, 900.0])?;
  assert_all_exist(&SEARCHER, &vs)?;

  let vs = MultiValuedIntFieldSource::new("intMv", SortedNumericSelectorType::Min);
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [1.0, 3.0])?;
  assert_all_exist(&SEARCHER, &vs)
}

#[test]
fn test_join_doc_freq() -> Result<()> {
  assert_hits(
    &SEARCHER,
    FunctionQuery::new(JoinDocFreqValueSource::new("string", "text")),
    [2.0, 0.0],
  )?;

  // TODO: What should the rules be for exists()?
  Ok(())
}

#[test]
fn test_linear_float() -> Result<()> {
  let vs = LinearFloatFunction::new(ConstValueSource::new(2.0), 3.0, 1.0);
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [7.0, 7.0])?;
  assert_all_exist(&SEARCHER, &vs)?;
  let vs = LinearFloatFunction::new(BOGUS_FLOAT_VS.clone(), 3.0, 1.0);
  assert_none_exist(&SEARCHER, &vs)
}

#[test]
fn test_long() -> Result<()> {
  let vs = LongFieldSource::new("long");
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [4343.0, 1954.0])?;
  assert_all_exist(&SEARCHER, &vs)?;
  assert_none_exist(&SEARCHER, &*BOGUS_LONG_VS)
}

#[test]
fn test_long_multi_valued() -> Result<()> {
  let vs = MultiValuedLongFieldSource::new("longMv", SortedNumericSelectorType::Max);
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [7.0, 900.0])?;
  assert_all_exist(&SEARCHER, &vs)?;

  let vs = MultiValuedLongFieldSource::new("longMv", SortedNumericSelectorType::Min);
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [1.0, 3.0])?;
  assert_all_exist(&SEARCHER, &vs)
}

#[test]
fn test_max_doc() -> Result<()> {
  let vs = MaxDocValueSource::new();
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [2.0, 2.0])?;
  assert_all_exist(&SEARCHER, &vs)
}

#[test]
fn test_max_float() -> Result<()> {
  let vs = MaxFloatFunction::new([
    ConstValueSource::new(1.0).into(),
    ConstValueSource::new(2.0).into(),
  ]);
  assert_all_exist(&SEARCHER, &vs)?;
  assert_hits(&SEARCHER, FunctionQuery::new(vs), [2.0, 2.0])?;

  // As long as one value exists, the max exists.
  let vs = MaxFloatFunction::new([
    BOGUS_FLOAT_VS.clone().into(),
    ConstValueSource::new(2.0).into(),
  ]);
  assert_all_exist(&SEARCHER, &vs)?;
  assert_hits(&SEARCHER, FunctionQuery::new(vs), [2.0, 2.0])?;

  let vs = MaxFloatFunction::new([
    BOGUS_FLOAT_VS.clone().into(),
    ConstValueSource::new(2.0).into(),
    BOGUS_DOUBLE_VS.clone().into(),
  ]);
  assert_all_exist(&SEARCHER, &vs)?;
  assert_hits(&SEARCHER, FunctionQuery::new(vs), [2.0, 2.0])?;

  // If none exist, the max does not exist.
  let vs = MaxFloatFunction::new([
    BOGUS_FLOAT_VS.clone().into(),
    BOGUS_INT_VS.clone().into(),
    BOGUS_DOUBLE_VS.clone().into(),
  ]);
  assert_none_exist(&SEARCHER, &vs)?;
  assert_hits(&SEARCHER, FunctionQuery::new(vs), [0.0, 0.0])?;

  // Return zero even when a missing value would yield a nonzero score.
  let vs = MaxFloatFunction::new([SumFloatFunction::new([
    BOGUS_FLOAT_VS.clone().into(),
    ConstValueSource::new(42.0).into(),
  ])
  .into()]);
  assert_none_exist(&SEARCHER, &vs)?;
  assert_hits(&SEARCHER, FunctionQuery::new(vs), [0.0, 0.0])?;
  Ok(())
}

#[test]
fn test_min_float() -> Result<()> {
  let vs = MinFloatFunction::new([
    ConstValueSource::new(1.0).into(),
    ConstValueSource::new(2.0).into(),
  ]);
  assert_all_exist(&SEARCHER, &vs)?;
  assert_hits(&SEARCHER, FunctionQuery::new(vs), [1.0, 1.0])?;

  // As long as one value exists, the min exists.
  let vs = MinFloatFunction::new([
    BOGUS_FLOAT_VS.clone().into(),
    ConstValueSource::new(2.0).into(),
  ]);
  assert_all_exist(&SEARCHER, &vs)?;
  assert_hits(&SEARCHER, FunctionQuery::new(vs), [2.0, 2.0])?;

  let vs = MinFloatFunction::new([
    BOGUS_FLOAT_VS.clone().into(),
    ConstValueSource::new(2.0).into(),
    BOGUS_DOUBLE_VS.clone().into(),
  ]);
  assert_all_exist(&SEARCHER, &vs)?;
  assert_hits(&SEARCHER, FunctionQuery::new(vs), [2.0, 2.0])?;

  // If none exist, the min does not exist.
  let vs = MinFloatFunction::new([
    BOGUS_FLOAT_VS.clone().into(),
    BOGUS_INT_VS.clone().into(),
    BOGUS_DOUBLE_VS.clone().into(),
  ]);
  assert_none_exist(&SEARCHER, &vs)?;
  assert_hits(&SEARCHER, FunctionQuery::new(vs), [0.0, 0.0])?;

  // Return zero even when a missing value would yield a nonzero score.
  let vs = MinFloatFunction::new([SumFloatFunction::new([
    BOGUS_FLOAT_VS.clone().into(),
    ConstValueSource::new(42.0).into(),
  ])
  .into()]);
  assert_none_exist(&SEARCHER, &vs)?;
  assert_hits(&SEARCHER, FunctionQuery::new(vs), [0.0, 0.0])?;
  Ok(())
}

#[test]
fn test_norm() -> Result<()> {
  // No norm field, so this is independent of the indexed similarity.
  let searcher = new_searcher_with_reader_and_similarity(
    SEARCHER.get_index_reader().clone(),
    search_similarity(classic_similarity::new()),
  )?;
  let vs = NormValueSource::new("byte");
  assert_hits(&searcher, FunctionQuery::new(vs.clone()), [1.0, 1.0])?;

  // The value source exists regardless of the presence of norms.
  assert_all_exist(&searcher, &vs)?;

  let vs = NormValueSource::new("text");
  assert_all_exist(&searcher, &vs)
}

#[test]
fn test_num_docs() -> Result<()> {
  let vs = NumDocsValueSource::new();
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [2.0, 2.0])?;
  assert_all_exist(&SEARCHER, &vs)
}

#[test]
fn test_pow() -> Result<()> {
  let vs = PowFloatFunction::new(ConstValueSource::new(2.0), ConstValueSource::new(3.0));
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [8.0, 8.0])?;
  assert_all_exist(&SEARCHER, &vs)?;
  let vs = PowFloatFunction::new(BOGUS_FLOAT_VS.clone(), ConstValueSource::new(3.0));
  assert_none_exist(&SEARCHER, &vs)?;
  let vs = PowFloatFunction::new(ConstValueSource::new(3.0), BOGUS_FLOAT_VS.clone());
  assert_none_exist(&SEARCHER, &vs)
}

#[test]
fn test_product() -> Result<()> {
  let vs = ProductFloatFunction::new([
    ConstValueSource::new(2.0).into(),
    ConstValueSource::new(3.0).into(),
  ]);
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [6.0, 6.0])?;
  assert_all_exist(&SEARCHER, &vs)?;
  let vs = ProductFloatFunction::new([
    BOGUS_FLOAT_VS.clone().into(),
    ConstValueSource::new(3.0).into(),
  ]);
  assert_none_exist(&SEARCHER, &vs)
}

#[test]
#[ignore = "requires QueryValueSource"]
fn test_query_wraped_func_wraped_query() {}

// Intended coverage for the ignored test below. The value should exist only
// for documents matching the term query. A TF source supplies the expected result
// by testing whether TF is positive. When all documents match, exists is
// true for every document. When none match, it is false for every document.
// For a nonmatch object_val returns the default (5.0), while a match returns
// the query score even when a default (2.0) is configured.
#[test]
#[ignore = "requires QueryValueSource with two-phase scoring"]
fn test_query() {}

#[test]
fn test_range_map() -> Result<()> {
  assert_hits(
    &SEARCHER,
    FunctionQuery::new(RangeMapFloatFunction::new(
      FloatFieldSource::new("float"),
      5.0,
      6.0,
      1.0,
      Some(0.0),
    )),
    [1.0, 0.0],
  )?;
  assert_hits(
    &SEARCHER,
    FunctionQuery::new(RangeMapFloatFunction::with_sources(
      FloatFieldSource::new("float"),
      5.0,
      6.0,
      SumFloatFunction::new([
        ConstValueSource::new(1.0).into(),
        ConstValueSource::new(2.0).into(),
      ]),
      Some(ConstValueSource::new(11.0).into()),
    )),
    [3.0, 11.0],
  )?;
  // TODO: What should the rules be for exists()? Source exists and in range and target
  // exists, or source outside range and default exists?
  Ok(())
}

#[test]
fn test_reciprocal() -> Result<()> {
  let vs = ReciprocalFloatFunction::new(ConstValueSource::new(2.0), 3.0, 1.0, 4.0);
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [0.1, 0.1])?;
  assert_all_exist(&SEARCHER, &vs)?;
  let vs = ReciprocalFloatFunction::new(BOGUS_FLOAT_VS.clone(), 3.0, 1.0, 4.0);
  assert_none_exist(&SEARCHER, &vs)
}

#[test]
fn test_scale() -> Result<()> {
  let vs = ScaleFloatFunction::new(IntFieldSource::new("int"), 0.0, 1.0);
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [0.0, 1.0])?;
  assert_all_exist(&SEARCHER, &vs)?;
  let vs = ScaleFloatFunction::new(BOGUS_INT_VS.clone(), 0.0, 1.0);
  assert_none_exist(&SEARCHER, &vs)
}

#[test]
fn test_sum_float() -> Result<()> {
  let vs = SumFloatFunction::new([
    ConstValueSource::new(1.0).into(),
    ConstValueSource::new(2.0).into(),
  ]);
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [3.0, 3.0])?;
  assert_all_exist(&SEARCHER, &vs)?;
  let vs = SumFloatFunction::new([
    BOGUS_FLOAT_VS.clone().into(),
    ConstValueSource::new(2.0).into(),
  ]);
  assert_none_exist(&SEARCHER, &vs)
}

#[test]
fn test_sum_total_term_freq() -> Result<()> {
  let vs = SumTotalTermFreqValueSource::new("text");
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [8.0, 8.0])?;
  assert_all_exist(&SEARCHER, &vs)
}

#[test]
fn test_term_freq() -> Result<()> {
  let vs = TermFreqValueSource::new("bogus", "bogus", "text", BytesRef::from_string("test"));
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [3.0, 1.0])?;
  assert_all_exist(&SEARCHER, &vs)?;

  let vs = TermFreqValueSource::new("bogus", "bogus", "string", BytesRef::from_string("bar"));
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [0.0, 1.0])?;
  assert_all_exist(&SEARCHER, &vs)?;

  // Regardless of whether norms exist, the value source exists and returns 0.
  let vs = TermFreqValueSource::new("bogus", "bogus", "bogus", BytesRef::from_string("bogus"));
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [0.0, 0.0])?;
  assert_all_exist(&SEARCHER, &vs)
}

#[test]
fn test_multi_bool_function() -> Result<()> {
  // Verify `to_string` and `description`.
  let value_sources = vec![
    ConstValueSource::new(4.1).into(),
    ConstValueSource::new(1.2).into(),
    DoubleFieldSource::new("some_double").into(),
  ];
  #[derive(Clone, Eq, PartialEq, Hash)]
  struct Test;
  impl MultiBoolFunction for Test {
    fn name() -> &'static str {
      "test"
    }
    fn func<V: FunctionValues>(_doc: i32, _values: &mut [V]) -> Result<bool> {
      Ok(false)
    }
  }
  let vs = MultiBoolFunctionSource::<Test>::new(value_sources);
  assert_eq!(
    "test(const(4.1),const(1.2),double(some_double))",
    vs.description()
  );
  let leaf = &SEARCHER.get_leaf_contexts()?[0];
  let mut fv = vs.get_values(&SEARCHER, leaf)?;
  // The document ID does not matter here.
  assert_eq!(
    "test(const(4.1),const(1.2),double(some_double)=0.0)",
    fv.to_string(1)?
  );
  Ok(())
}

#[test]
fn test_tf() -> Result<()> {
  // TF uses the posting frequency and ClassicSimilarity without consulting indexed norms.
  let searcher = new_searcher_with_reader_and_similarity(
    SEARCHER.get_index_reader().clone(),
    search_similarity(classic_similarity::new()),
  )?;

  let vs = TFValueSource::new("bogus", "bogus", "text", BytesRef::from_string("test"));
  assert_hits(
    &searcher,
    FunctionQuery::new(vs.clone()),
    [3.0_f64.sqrt() as f32, 1.0_f64.sqrt() as f32],
  )?;
  assert_all_exist(&searcher, &vs)?;

  let vs = TFValueSource::new("bogus", "bogus", "string", BytesRef::from_string("bar"));
  assert_hits(&searcher, FunctionQuery::new(vs.clone()), [0.0, 1.0])?;
  assert_all_exist(&searcher, &vs)?;

  // Even when the field is missing, the value exists and is zero.
  let vs = TFValueSource::new("bogus", "bogus", "bogus", BytesRef::from_string("bogus"));
  assert_hits(&searcher, FunctionQuery::new(vs.clone()), [0.0, 0.0])?;
  assert_all_exist(&searcher, &vs)
}

#[test]
fn test_total_term_freq() -> Result<()> {
  let vs = TotalTermFreqValueSource::new("bogus", "bogus", "text", BytesRef::from_string("test"));
  assert_hits(&SEARCHER, FunctionQuery::new(vs.clone()), [4.0, 4.0])?;
  assert_all_exist(&SEARCHER, &vs)
}

#[test]
fn test_multi_function_helper_equivilence() -> Result<()> {
  // The two-argument versions should give the same results as the array versions.
  // The actual document and index are irrelevant here.
  let leaf = &SEARCHER.get_leaf_contexts()?[0];
  let mut all_vs = ALL_EXIST_VS;
  let mut none_vs = NONE_EXIST_VS;
  all_vs.create_weight(&SEARCHER)?;
  none_vs.create_weight(&SEARCHER)?;
  let mut all = all_vs.get_values(&SEARCHER, leaf)?;
  let mut none = none_vs.get_values(&SEARCHER, leaf)?;
  let mut other_all = all;
  let mut other_none = none;

  // Quick sanity checks of explicit results.
  assert!(all_exists_two(1, &mut all, &mut other_all)?);
  assert!(all_exists(1, &mut [all, all])?);
  assert!(any_exists_two(1, &mut all, &mut none)?);
  assert!(any_exists(1, &mut [all, none])?);
  assert!(!all_exists_two(1, &mut all, &mut none)?);
  assert!(!all_exists(1, &mut [all, none])?);
  assert!(!any_exists_two(1, &mut none, &mut other_none)?);
  assert!(!any_exists(1, &mut [none, none])?);

  // Verify all permutations. A redundant third argument must not change the
  // result, even if the slice implementation later special-cases length two.
  for mut first in [all, none] {
    for mut second in [all, none] {
      assert_eq!(
        all_exists_two(1, &mut first, &mut second)?,
        all_exists(1, &mut [first, second])?
      );
      assert_eq!(
        any_exists_two(1, &mut first, &mut second)?,
        any_exists(1, &mut [first, second])?
      );
      assert_eq!(
        all_exists_two(1, &mut first, &mut second)?,
        all_exists(1, &mut [first, second, second])?
      );
      assert_eq!(
        any_exists_two(1, &mut first, &mut second)?,
        any_exists(1, &mut [first, second, second])?
      );
    }
  }
  Ok(())
}

#[derive(Clone, Debug)]
pub struct AssertScoreComputedOnceQuery {
  inner: Box<Query>,
  id: Identity,
}

impl AssertScoreComputedOnceQuery {
  fn new(query: Query) -> Self {
    Self {
      inner: Box::new(query),
      id: Identity::new(),
    }
  }
}

impl QueryBase for AssertScoreComputedOnceQuery {
  type Weight<IRC: IndexReaderContext + 'static, SIM: Similarity> =
    AssertScoreComputedOnceWeight<IRC, SIM>;

  fn to_string(&self, field: &str) -> Result<String> {
    self.inner.to_string(field)
  }

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(AssertScoreComputedOnceWeight(
      self.inner.create_weight(searcher, score_mode, boost)?,
    ))
  }

  fn rewrite<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Query>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(
      self
        .inner
        .rewrite(searcher)?
        .filter(|q| q.identity() != self.inner.identity())
        .map(|q| Self::new(q).into()),
    )
  }

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    self.inner.visit(visitor)
  }
}

impl PartialEq for AssertScoreComputedOnceQuery {
  fn eq(&self, _other: &Self) -> bool {
    panic!("UnsupportedOperationException")
  }
}
impl Eq for AssertScoreComputedOnceQuery {}
impl Hash for AssertScoreComputedOnceQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.inner.hash(state)
  }
}
impl HasIdentity for AssertScoreComputedOnceQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}
impl Accountable for AssertScoreComputedOnceQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    self.inner.ram_bytes_used()
  }
}

pub struct AssertScoreComputedOnceWeight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
  QueryWeight<IRC, SIM>,
);

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> SegmentCacheable<IRC>
  for AssertScoreComputedOnceWeight<IRC, SIM>
{
  fn is_cacheable(&self, ctx: &LeafReaderContext<IRC::LeafReader>) -> Result<bool> {
    self.0.is_cacheable(ctx)
  }
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> Weight<IRC, SIM>
  for AssertScoreComputedOnceWeight<IRC, SIM>
{
  type ScorerSupplier = QueryWeightSs<IRC, SIM>;

  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRC::LeafReader>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let Some(inner) = self.0.scorer(context, searcher)? else {
      return Ok(None);
    };
    let scorer = AssertScoreComputedOnceScorer {
      inner,
      last_doc_id: -1,
    };
    Ok(Some(
      DefaultScorerSupplier::new(QueryWeightSsScorer::<IRC, SIM>::for_test(scorer)).into(),
    ))
  }

  fn explain(
    &self,
    context: &LeafReaderContext<IRC::LeafReader>,
    doc: i32,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Explanation>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    self.0.explain(context, doc, searcher)
  }

  fn get_query(&self) -> QueryRef<'_> {
    self.0.get_query()
  }
}

struct AssertScoreComputedOnceScorer<S> {
  inner: S,
  last_doc_id: i32,
}

impl<S> FixedScore for AssertScoreComputedOnceScorer<S> {}

impl<S: Scorer> Scorable for AssertScoreComputedOnceScorer<S> {
  type Child<'a>
    = S::Child<'a>
  where
    Self: 'a;

  fn score(&mut self) -> Result<f32> {
    assert_ne!(
      self.last_doc_id,
      self.doc_id(),
      "shouldn't re-compute score"
    );
    self.last_doc_id = self.doc_id();
    self.inner.score()
  }

  fn cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(self)
  }
}

impl<S: Scorer> Scorer for AssertScoreComputedOnceScorer<S> {
  fn scoring_doc_id(&mut self) -> Result<i32> {
    self.inner.scoring_doc_id()
  }
  fn get_max_score(&mut self, up_to: i32) -> Result<f32> {
    self.inner.get_max_score(up_to)
  }
  fn has_two_phase_iterator(&self) -> TwoPhaseState {
    self.inner.has_two_phase_iterator()
  }
}

impl<S> DocIdSetIteratorExtensions for AssertScoreComputedOnceScorer<S> {}
impl<S> BitSetIteratorAccess for AssertScoreComputedOnceScorer<S> {}
impl<S: Scorer> DocIdSetIterator for AssertScoreComputedOnceScorer<S> {
  fn doc_id(&self) -> i32 {
    self.inner.doc_id()
  }
  fn next_doc(&mut self) -> Result<i32> {
    self.inner.next_doc()
  }
  fn advance(&mut self, target: i32) -> Result<i32> {
    self.inner.advance(target)
  }
  fn cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(&self.inner)
  }
}

impl<S: TwoPhaseIterator> ApproximationDISI for AssertScoreComputedOnceScorer<S> {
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

impl<S: TwoPhaseIterator> ApproximationBitSetAccess for AssertScoreComputedOnceScorer<S> {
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

impl<S: TwoPhaseIterator> TwoPhaseIterator for AssertScoreComputedOnceScorer<S> {
  fn matches(&mut self) -> Result<bool> {
    self.inner.matches()
  }

  fn match_cost(&self) -> f32 {
    self.inner.match_cost()
  }
}

#[test]
fn test_wrapping_as_double_values() -> Result<()> {
  let q = FunctionScoreQuery::boost_by_value(
    AssertScoreComputedOnceQuery::new(TermQuery::new(Term::from_text("text", "test")).into())
      .into(),
    DoubleFieldSource::new("double")
      .as_double_values_source()
      .into(),
  );

  let top_field_docs = SEARCHER.search(q.clone(), 1)?;
  assert!(!top_field_docs.score_docs().is_empty());

  // The query must not cache the searcher. Destructure the entire source:
  // the Rust wrapper owns only its input, even after a search.
  let DoubleValuesSourceEnum::MultiplicativeBoost(source1) = q.get_source() else {
    panic!("expected a multiplicative boost")
  };
  let DoubleValuesSourceEnum::Wrapped(source2) = source1.boost.as_ref() else {
    panic!("expected a wrapped double values source")
  };
  let WrappedDoubleValuesSource { inner } = source2.as_ref();
  assert_eq!(inner, &DoubleFieldSource::new("double").into());
  Ok(())
}

// Test sources for the raw score and the non-linear boost-order check.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ScoreValueSource {
  Raw(Identity),
  LogPlusFour(Identity),
}

impl ValueSource for ScoreValueSource {
  type Values<LR: LeafReader> = ScoreValues;

  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    _searcher: &IndexSearcher<IRC, SIM>,
    _reader_context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<ScoreValues> {
    Ok(ScoreValues {
      score: None,
      log_plus_four: matches!(self, Self::LogPlusFour(_)),
    })
  }

  fn description(&self) -> String {
    match self {
      Self::Raw(_) => "score".into(),
      Self::LogPlusFour(_) => "ln(score + 4)".into(),
    }
  }
}

impl Hash for ScoreValueSource {
  fn hash<H: Hasher>(&self, state: &mut H) {
    // A constant hash is sufficient for this test.
    0.hash(state);
  }
}

impl Display for ScoreValueSource {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}

pub struct ScoreValues {
  score: Option<f32>,
  log_plus_four: bool,
}

impl FloatDocValues for ScoreValues {
  fn float_val(values: &mut Self, _doc: i32) -> Result<f32> {
    Ok(
      values
        .score
        .expect("expected a scorer in the ValueSource context"),
    )
  }
}

impl FunctionValues for ScoreValues {
  type Object = f32;
  type RangeScorer = ValueSourceScorer<Self, FloatRange>;

  fn set_scorer<S: Scorable + ?Sized>(&mut self, scorer: &mut S) -> Result<()> {
    let raw = scorer.score()?;
    self.score = Some(if self.log_plus_four {
      (f64::from(raw) + 4.0).ln() as f32
    } else {
      raw
    });
    Ok(())
  }

  fn byte_val(&mut self, doc: i32) -> Result<i8> {
    Ok(self.float_val(doc)? as i32 as i8)
  }

  fn short_val(&mut self, doc: i32) -> Result<i16> {
    Ok(self.float_val(doc)? as i32 as i16)
  }

  fn float_val(&mut self, doc: i32) -> Result<f32> {
    FloatDocValues::float_val(self, doc)
  }

  fn int_val(&mut self, doc: i32) -> Result<i32> {
    Ok(self.float_val(doc)? as i32)
  }

  fn long_val(&mut self, doc: i32) -> Result<i64> {
    Ok(self.float_val(doc)? as i64)
  }

  fn bool_val(&mut self, doc: i32) -> Result<bool> {
    Ok(self.float_val(doc)? != 0.0)
  }

  fn double_val(&mut self, doc: i32) -> Result<f64> {
    Ok(f64::from(self.float_val(doc)?))
  }

  fn str_val(&mut self, doc: i32) -> Result<Option<String>> {
    Ok(Some(format_java_float(self.float_val(doc)?)))
  }

  fn object_val(&mut self, doc: i32) -> Result<Option<f32>> {
    Ok(Some(self.float_val(doc)?))
  }

  fn to_string(&mut self, doc: i32) -> Result<String> {
    Ok(format!("score={}", format_java_float(self.float_val(doc)?)))
  }

  fn get_value_filler(&mut self) -> impl crate::queries::function::function_values::ValueFiller {
    FloatDocValues::get_value_filler(self)
  }

  fn get_range_scorer<LR: LeafReader>(
    self,
    reader_context: &LeafReaderContext<LR>,
    lower_val: Option<&str>,
    upper_val: Option<&str>,
    include_lower: bool,
    include_upper: bool,
  ) -> Result<Self::RangeScorer> {
    FloatRange::get_range_scorer(
      self,
      reader_context,
      lower_val,
      upper_val,
      include_lower,
      include_upper,
    )
  }
}

/// Tests the "scorer" entry in the ValueSource context.
#[test]
fn test_scorer_context() -> Result<()> {
  let plain_q = TermQuery::new(Term::from_text("text", "test"));
  let orig_score = SEARCHER.search(plain_q.clone(), 1)?.score_docs()[0].score;

  // Boost the score by the value source (which is the score), thus score^2.
  let score_squared_q = FunctionScoreQuery::boost_by_value(
    plain_q.into(),
    ScoreValueSource::Raw(Identity::new())
      .as_double_values_source()
      .into(),
  );
  let top_field_docs = SEARCHER.search(score_squared_q, 1)?;
  assert!(!top_field_docs.score_docs().is_empty());
  assert!((orig_score * orig_score - top_field_docs.score_docs()[0].score).abs() <= 0.00001);
  Ok(())
}

#[test]
#[ignore = "requires ValueSource.fromDoubleValuesSource"]
fn test_building_from_double_values() {}

/// Asserts that the value source exists for every document.
fn assert_all_exist<V: ValueSource + Clone, SIM: Similarity>(
  searcher: &DefaultIndexSearchCRShared<SIM>,
  vs: &V,
) -> Result<()> {
  assert_exists(searcher, &ALL_EXIST_VS, vs)
}
/// Asserts that the value source exists for no document.
fn assert_none_exist<V: ValueSource + Clone, SIM: Similarity>(
  searcher: &DefaultIndexSearchCRShared<SIM>,
  vs: &V,
) -> Result<()> {
  assert_exists(searcher, &NONE_EXIST_VS, vs)
}
/// Compares exists(doc) on each leaf, including documents missing the field.
fn assert_exists<E: ValueSource + Clone, A: ValueSource + Clone, SIM: Similarity>(
  searcher: &DefaultIndexSearchCRShared<SIM>,
  expected: &E,
  actual: &A,
) -> Result<()> {
  let mut expected = expected.clone();
  let mut actual = actual.clone();
  expected.create_weight(searcher)?;
  actual.create_weight(searcher)?;
  for leaf in searcher.get_leaf_contexts()? {
    let mut expected_vals = expected.get_values(searcher, leaf)?;
    let mut actual_vals = actual.get_values(searcher, leaf)?;
    for i in 0..leaf.reader().max_doc()? {
      assert_eq!(
        expected_vals.exists(i)?,
        actual_vals.exists(i)?,
        "{expected} ?= {actual} -> {i}"
      );
    }
  }
  Ok(())
}

fn assert_hits<SIM: Similarity>(
  searcher: &DefaultIndexSearchCRShared<SIM>,
  query: FunctionQuery,
  scores: [f32; 2],
) -> Result<()> {
  let q: Query = query.into();
  let mut expected = Vec::with_capacity(scores.len());
  let mut expected_docs = Vec::with_capacity(scores.len());
  for (i, score) in scores.into_iter().enumerate() {
    expected_docs.push(i as i32);
    expected.push(TopFieldScoreDoc::Score(ScoreDoc::new(i as i32, score)));
  }
  let docs = searcher.search_with_sort_score(
    q.clone(),
    DOCUMENTS.len(),
    Sort::with_fields([SortField::new(Some("id"), SortFieldType::String)?])?,
    true,
  )?;
  CheckHits::check_hits(&mut random(), q.clone(), "", searcher, &expected_docs)?;
  CheckHits::check_hits_query(&q, &expected, docs.score_docs(), &expected_docs)?;
  CheckHits::check_explanations(&q, "", searcher)?;

  Ok(())
}

/// Test value source with a constant result for `exists(doc)`.
/// See [`ALL_EXIST_VS`] and [`NONE_EXIST_VS`].
#[derive(Clone, Eq, PartialEq, Hash)]
struct ExistsValueSource(bool);
impl Display for ExistsValueSource {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}
impl ValueSource for ExistsValueSource {
  type Values<LR: LeafReader> = ExistsValues;
  fn description(&self) -> String {
    if self.0 {
      "ALL_EXIST".into()
    } else {
      "NONE_EXIST".into()
    }
  }
  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    _searcher: &IndexSearcher<IRC, SIM>,
    _reader_context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<ExistsValues> {
    Ok(ExistsValues(self.0))
  }
}
#[derive(Clone, Copy)]
struct ExistsValues(bool);
impl FloatDocValues for ExistsValues {
  fn float_val(values: &mut Self, _doc: i32) -> Result<f32> {
    Ok(if values.0 { 1.0 } else { 0.0 })
  }
}
impl FunctionValues for ExistsValues {
  type Object = f32;
  type RangeScorer = ValueSourceScorer<Self, FloatRange>;

  fn get_range_scorer<LR: LeafReader>(
    self,
    reader_context: &LeafReaderContext<LR>,
    lower_val: Option<&str>,
    upper_val: Option<&str>,
    include_lower: bool,
    include_upper: bool,
  ) -> Result<Self::RangeScorer> {
    FloatRange::get_range_scorer(
      self,
      reader_context,
      lower_val,
      upper_val,
      include_lower,
      include_upper,
    )
  }
  fn float_val(&mut self, doc: i32) -> Result<f32> {
    FloatDocValues::float_val(self, doc)
  }
  fn exists(&mut self, _doc: i32) -> Result<bool> {
    Ok(self.0)
  }
  fn object_val(&mut self, doc: i32) -> Result<Option<f32>> {
    Ok(self.0.then_some(self.float_val(doc)?))
  }
  fn to_string(&mut self, doc: i32) -> Result<String> {
    Ok(format!(
      "{}={}",
      ExistsValueSource(self.0),
      self.float_val(doc)?
    ))
  }
}
/// An [`ExistsValueSource`] that reports a value for every document.
const ALL_EXIST_VS: ExistsValueSource = ExistsValueSource(true);
/// An [`ExistsValueSource`] that reports no value for any document.
const NONE_EXIST_VS: ExistsValueSource = ExistsValueSource(false);
