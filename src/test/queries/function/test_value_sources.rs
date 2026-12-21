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
use crate::core::search::field_value_hit_queue::TopFieldScoreDoc;
use crate::core::search::query::Query;
use crate::core::search::score_doc::ScoreDoc;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::sort::Sort;
use crate::core::search::sort_field::{SortField, SortFieldType};
use crate::core::search::top_docs::TopDocsLike;
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::function_values::FloatRange;
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::check_hits::CheckHits;
use crate::test_framework::core::util::DefaultIndexSearchCRShared;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config_with_analyzer, new_log_merge_policy, new_searcher,
  random,
};
use std::sync::{Arc, LazyLock};

use crate::core::document::numeric_doc_values_field::NumericDocValuesField;
use crate::core::document::sorted_numeric_doc_values_field::SortedNumericDocValuesField;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::sorted_numeric_selector::SortedNumericSelectorType;
use crate::core::util::mutable::mutable_value_float::MutableValueFloat;
use crate::core::util::numeric_utils::NumericUtils;
use crate::queries::function::docvalues::float_doc_values::FloatDocValues;
use crate::queries::function::function_query::FunctionQuery;
use crate::queries::function::function_values::FunctionValues;
use crate::queries::function::value_source::ValueSource;
use crate::queries::function::valuesource::const_value_source::ConstValueSource;
use crate::queries::function::valuesource::double_const_value_source::DoubleConstValueSource;
use crate::queries::function::valuesource::double_field_source::DoubleFieldSource;
use crate::queries::function::valuesource::float_field_source::FloatFieldSource;
use crate::queries::function::valuesource::int_field_source::IntFieldSource;
use crate::queries::function::valuesource::long_field_source::LongFieldSource;
use crate::queries::function::valuesource::multi_valued_double_field_source::MultiValuedDoubleFieldSource;
use crate::queries::function::valuesource::multi_valued_float_field_source::MultiValuedFloatFieldSource;
use crate::queries::function::valuesource::multi_valued_int_field_source::MultiValuedIntFieldSource;
use crate::queries::function::valuesource::multi_valued_long_field_source::MultiValuedLongFieldSource;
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
  // id, double, float, int, long, string, text, double MV (x3), int MV (x3)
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
#[ignore = "requires DivFloatFunction"]
fn test_div() {}

#[test]
#[ignore = "requires DocFreqValueSource"]
fn test_doc_freq() {}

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
#[ignore = "requires IDFValueSource"]
fn test_idf() {}

#[test]
#[ignore = "requires IfFunction"]
fn test_if() {}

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
#[ignore = "requires JoinDocFreqValueSource"]
fn test_join_doc_freq() {}

#[test]
#[ignore = "requires LinearFloatFunction"]
fn test_linear_float() {}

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
#[ignore = "requires MaxDocValueSource"]
fn test_max_doc() {}

#[test]
#[ignore = "requires MaxFloatFunction and SumFloatFunction"]
fn test_max_float() {}

#[test]
#[ignore = "requires MinFloatFunction and SumFloatFunction"]
fn test_min_float() {}

#[test]
#[ignore = "requires NormValueSource"]
fn test_norm() {}

#[test]
#[ignore = "requires NumDocsValueSource"]
fn test_num_docs() {}

#[test]
#[ignore = "requires PowFloatFunction"]
fn test_pow() {}

#[test]
#[ignore = "requires ProductFloatFunction"]
fn test_product() {}

#[test]
#[ignore = "requires QueryValueSource"]
fn test_query_wraped_func_wraped_query() {}

#[test]
#[ignore = "requires QueryValueSource with two-phase scoring and a custom MultiFloatFunction"]
fn test_query() {}

#[test]
#[ignore = "requires RangeMapFloatFunction and SumFloatFunction"]
fn test_range_map() {}

#[test]
#[ignore = "requires ReciprocalFloatFunction"]
fn test_reciprocal() {}

#[test]
#[ignore = "requires ScaleFloatFunction"]
fn test_scale() {}

#[test]
#[ignore = "requires SumFloatFunction"]
fn test_sum_float() {}

#[test]
#[ignore = "requires SumTotalTermFreqValueSource"]
fn test_sum_total_term_freq() {}

#[test]
#[ignore = "requires TermFreqValueSource"]
fn test_term_freq() {}

#[test]
#[ignore = "requires MultiBoolFunction"]
fn test_multi_bool_function() {}

#[test]
#[ignore = "requires TFValueSource"]
fn test_tf() {}

#[test]
#[ignore = "requires TotalTermFreqValueSource"]
fn test_total_term_freq() {}

#[test]
#[ignore = "requires MultiFunction"]
fn test_multi_function_helper_equivilence() {}

#[test]
#[ignore = "requires ValueSource.asDoubleValuesSource and WrappedDoubleValuesSource"]
fn test_wrapping_as_double_values() {}

/// Tests the "scorer" entry in the ValueSource context.
#[test]
#[ignore = "requires ValueSource.asDoubleValuesSource with access to the current scorer"]
fn test_scorer_context() {}

#[test]
#[ignore = "requires ValueSource.fromDoubleValuesSource and ValueSource.asDoubleValuesSource"]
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
    let mut expected_vals = expected.get_values(leaf)?;
    let mut actual_vals = actual.get_values(leaf)?;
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

/// Test value source with a constant result for exists(doc).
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
  fn get_values<LR: LeafReader>(
    &self,
    _reader_context: &LeafReaderContext<LR>,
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
  type Value = MutableValueFloat;
  type RangeMatcher = FloatRange;

  fn get_range_scorer<LR: LeafReader>(
    self,
    reader_context: &LeafReaderContext<LR>,
    lower_val: Option<&str>,
    upper_val: Option<&str>,
    include_lower: bool,
    include_upper: bool,
  ) -> Result<ValueSourceScorer<Self, Self::RangeMatcher>> {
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
const ALL_EXIST_VS: ExistsValueSource = ExistsValueSource(true);
const NONE_EXIST_VS: ExistsValueSource = ExistsValueSource(false);
