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

use super::one_time_interval_source::OneTimeIntervalSource;
use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::index::index_reader::IndexReader;
use crate::core::search::boost_query::BoostQuery;
use crate::core::search::query::{Query, QueryBase};
use crate::core::store::directory::DirEnum;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::queries::intervals::{IntervalQuery, Intervals, IntervalsSourceEnum};
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::check_hits::CheckHits;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config_with_analyzer, new_log_merge_policy, new_searcher,
  new_text_field, random,
};
use crate::test_framework::core::util::{DefaultCRReaderShared, DefaultIndexSearchCRShared};
use rand::Rng;
use std::collections::HashMap;
use std::sync::Arc;

struct TestIntervalQuery {
  searcher: DefaultIndexSearchCRShared,
  reader: DefaultCRReaderShared,
  directory: Arc<DirEnum>,
}

const FIELD: &str = "field";

impl TestIntervalQuery {
  fn set_up<R: Rng + ?Sized>(rng: &mut R) -> Result<Self> {
    let directory = new_directory_shared(rng)?;
    let analyzer = MockAnalyzer::new(rng);
    let mut config = new_index_writer_config_with_analyzer(rng, analyzer)?;
    config.set_merge_policy(new_log_merge_policy(rng)?);
    let writer = RandomIndexWriter::with_config(rng, directory.clone(), config);
    let mut field_to_type = HashMap::new();
    for doc_field in DOC_FIELDS {
      let mut doc = Document::new();
      doc.add(new_text_field(
        rng,
        FIELD,
        doc_field,
        Store::Yes,
        &mut field_to_type,
      )?);
      writer.add_document(rng, doc)?;
    }
    let reader = Arc::new(writer.get_reader(rng)?);
    writer.close(rng)?;
    let searcher = new_searcher(rng, reader.clone())?;
    Ok(Self {
      searcher,
      reader,
      directory,
    })
  }

  fn tear_down(&self) -> Result<()> {
    self.reader.close()?;
    self.directory.close()
  }
}

const DOC_FIELDS: [&str; 13] = [
  "w1 w2 w3 w4 w5",
  "w1 w3 w2 w3",
  "w1 xx w2 w4 yy w3",
  "w1 w3 xx w2 yy w3",
  "w2 w1",
  "w2 w1 w3 w2 w4",
  "coordinate genome mapping research",
  "coordinate genome research",
  "greater new york",
  "x x x x x intend x x x message x x x message x x x addressed x x",
  "issue with intervals queries from search engine. So it's a big issue for us as we need to do ordered searches. Thank you to help us concerning that issue",
  "場外好朋友",
  "alice bob alice alice carl alice bob alice carl",
];

impl TestIntervalQuery {
  fn check_hits<R: Rng + ?Sized>(
    &self,
    rng: &mut R,
    query: IntervalQuery,
    results: &[i32],
  ) -> Result<()> {
    CheckHits::check_hits(rng, query.into(), FIELD, &self.searcher, results)
  }
}
#[test]
fn test_phrase_query() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  test.check_hits(
    &mut rng,
    IntervalQuery::new(
      FIELD,
      Intervals::phrase([Intervals::term("w1"), Intervals::term("w2")])?,
    )?,
    &[0],
  )?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_ordered_near_query_width3() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  test.check_hits(
    &mut rng,
    IntervalQuery::new(
      FIELD,
      Intervals::maxwidth(
        3,
        Intervals::ordered([Intervals::term("w1"), Intervals::term("w2")])?,
      ),
    )?,
    &[0, 1, 2, 5],
  )?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_ordered_near_query_width4() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  test.check_hits(
    &mut rng,
    IntervalQuery::new(
      FIELD,
      Intervals::maxwidth(
        4,
        Intervals::ordered([Intervals::term("w1"), Intervals::term("w2")])?,
      ),
    )?,
    &[0, 1, 2, 3, 5],
  )?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_ordered_near_query_gaps1() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  test.check_hits(
    &mut rng,
    IntervalQuery::new(
      FIELD,
      Intervals::maxgaps(
        1,
        Intervals::ordered([Intervals::term("w1"), Intervals::term("w2")])?,
      )?,
    )?,
    &[0, 1, 2, 5],
  )?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_ordered_near_query_gaps2() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  test.check_hits(
    &mut rng,
    IntervalQuery::new(
      FIELD,
      Intervals::maxgaps(
        2,
        Intervals::ordered([Intervals::term("w1"), Intervals::term("w2")])?,
      )?,
    )?,
    &[0, 1, 2, 3, 5],
  )?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_nested_ordered_near_query() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  // Require w1 before the ordered pair w2, w3. Only the inner pair has a width limit of three.
  let q = IntervalQuery::new(
    FIELD,
    Intervals::ordered([
      IntervalsSourceEnum::from(Intervals::term("w1")),
      Intervals::maxwidth(
        3,
        Intervals::ordered([Intervals::term("w2"), Intervals::term("w3")])?,
      )
      .into(),
    ])?,
  )?;

  test.check_hits(&mut rng, q, &[0, 1, 3])?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_unordered_query() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  let q = IntervalQuery::new(
    FIELD,
    Intervals::unordered([Intervals::term("w1"), Intervals::term("w3")]),
  )?;
  test.check_hits(&mut rng, q, &[0, 1, 2, 3, 5])?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_non_overlapping_query() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  let q = IntervalQuery::new(
    FIELD,
    Intervals::non_overlapping(
      Intervals::unordered([Intervals::term("w1"), Intervals::term("w3")]),
      Intervals::unordered([Intervals::term("w2"), Intervals::term("w4")]),
    ),
  )?;
  test.check_hits(&mut rng, q, &[1, 3, 5])?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_field_in_to_string() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  let field_w1 = IntervalQuery::new(FIELD, Intervals::term("w1"))?;
  assert!(field_w1.to_string("")?.contains(FIELD));
  let field2 = format!("{FIELD}2");
  let f2w1 = IntervalQuery::new(field2.clone(), Intervals::term("w1"))?;
  assert!(f2w1.to_string("")?.contains(&format!("{field2}:")));
  assert!(
    !f2w1.to_string(&field2)?.contains(&field2),
    "suppress default field"
  );

  let explain = test.searcher.explain(
    IntervalQuery::new(
      FIELD,
      Intervals::ordered([Intervals::term("w1"), Intervals::term("w2")])?,
    )?,
    test.searcher.search(field_w1, 1)?.score_docs[0].doc,
  )?;
  assert!(explain.to_string().contains(FIELD));

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_null_constructor_args() {
  // Both required constructor arguments are non-nullable Rust values.
}

#[test]
fn test_not_within_query() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  let q = IntervalQuery::new(
    FIELD,
    Intervals::not_within(Intervals::term("w1"), 1, Intervals::term("w2")),
  )?;
  test.check_hits(&mut rng, q, &[1, 2, 3])?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_not_containing_query() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  let q = IntervalQuery::new(
    FIELD,
    Intervals::not_containing(
      Intervals::unordered([Intervals::term("w1"), Intervals::term("w2")]),
      Intervals::term("w3"),
    )?,
  )?;
  test.check_hits(&mut rng, q, &[0, 2, 4, 5])?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_containing_query() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  let q = IntervalQuery::new(
    FIELD,
    Intervals::containing(
      Intervals::unordered([Intervals::term("w1"), Intervals::term("w2")]),
      Intervals::term("w3"),
    )?,
  )?;
  test.check_hits(&mut rng, q, &[1, 3, 5])?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_contained_by_query() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  let q = IntervalQuery::new(
    FIELD,
    Intervals::contained_by(
      Intervals::term("w3"),
      Intervals::unordered([Intervals::term("w1"), Intervals::term("w2")]),
    )?,
  )?;
  test.check_hits(&mut rng, q, &[1, 3, 5])?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_not_contained_by_query() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  let q = IntervalQuery::new(
    FIELD,
    Intervals::not_contained_by(
      Intervals::term("w2"),
      Intervals::unordered([Intervals::term("w1"), Intervals::term("w4")]),
    )?,
  )?;
  test.check_hits(&mut rng, q, &[1, 3, 4, 5])?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_non_existent_terms() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  let q = IntervalQuery::new(
    FIELD,
    Intervals::ordered([Intervals::term("w0"), Intervals::term("w2")])?,
  )?;
  test.check_hits(&mut rng, q, &[])?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_nested_or() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  let q = IntervalQuery::new(
    FIELD,
    Intervals::phrase([
      Intervals::term("coordinate").into(),
      Intervals::or([
        Intervals::phrase_terms(["genome", "mapping"])?,
        Intervals::term("genome").into(),
      ]),
      Intervals::term("research").into(),
    ])?,
  )?;
  test.check_hits(&mut rng, q, &[6, 7])?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_nested_or_with_gaps() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  let q = IntervalQuery::new(
    FIELD,
    Intervals::phrase([
      Intervals::term("coordinate").into(),
      Intervals::or([
        IntervalsSourceEnum::from(Intervals::term("genome")),
        Intervals::extend(Intervals::term("mapping"), 1, 0).into(),
      ]),
      Intervals::term("research").into(),
    ])?,
  )?;
  test.check_hits(&mut rng, q, &[6, 7])?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_nested_or_within_difference() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  let q = IntervalQuery::new(
    FIELD,
    Intervals::phrase([
      Intervals::term("coordinate").into(),
      Intervals::not_containing(
        Intervals::or([
          Intervals::phrase_terms(["genome", "mapping"])?,
          Intervals::term("genome").into(),
        ]),
        Intervals::term("wibble"),
      )?,
      Intervals::term("research").into(),
    ])?,
  )?;
  test.check_hits(&mut rng, q, &[6, 7])?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_nested_or_within_conjunction_filter() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  let q = IntervalQuery::new(
    FIELD,
    Intervals::phrase([
      Intervals::term("coordinate").into(),
      Intervals::containing(
        Intervals::or([
          Intervals::phrase_terms(["genome", "mapping"])?,
          Intervals::term("genome").into(),
        ]),
        Intervals::term("genome"),
      )?,
      Intervals::term("research").into(),
    ])?,
  )?;
  test.check_hits(&mut rng, q, &[6, 7])?;

  let q = IntervalQuery::new(
    FIELD,
    Intervals::phrase([
      Intervals::term("greater").into(),
      Intervals::or([
        Intervals::phrase_terms(["new", "york"])?,
        Intervals::term("york").into(),
      ]),
    ])?,
  )?;
  test.check_hits(&mut rng, q, &[8])?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_unordered() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  let q = IntervalQuery::new(
    FIELD,
    Intervals::unordered([
      Intervals::term("w1").into(),
      Intervals::ordered([Intervals::term("w3"), Intervals::term("yy")])?,
    ]),
  )?;
  test.check_hits(&mut rng, q, &[3])?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_unordered_no_overlaps() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  let q = IntervalQuery::new(
    FIELD,
    Intervals::maxgaps(
      3,
      Intervals::unordered_no_overlaps(
        Intervals::term("addressed"),
        Intervals::maxgaps(
          5,
          Intervals::unordered_no_overlaps(
            Intervals::term("message"),
            Intervals::maxgaps(
              3,
              Intervals::unordered([Intervals::term("intend"), Intervals::term("message")]),
            )?,
          )?,
        )?,
      )?,
    )?,
  )?;
  test.check_hits(&mut rng, q, &[9])?;

  let q = IntervalQuery::new(
    FIELD,
    Intervals::unordered_no_overlaps(
      Intervals::term("w2"),
      Intervals::or([Intervals::term("w2"), Intervals::term("w3")]),
    )?,
  )?;
  test.check_hits(&mut rng, q, &[0, 1, 2, 3, 5])?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_nested_or_in_unordered_max_gaps() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  let q = IntervalQuery::new(
    FIELD,
    Intervals::maxgaps(
      1,
      Intervals::unordered([
        Intervals::or([
          Intervals::term("coordinate").into(),
          Intervals::phrase_terms(["coordinate", "genome"])?,
        ]),
        Intervals::term("research").into(),
      ]),
    )?,
  )?;
  test.check_hits(&mut rng, q, &[6, 7])?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_unordered_with_no_gap() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  let q = IntervalQuery::new(
    FIELD,
    Intervals::maxgaps(
      0,
      Intervals::unordered([
        Intervals::term("w3").into(),
        Intervals::unordered([Intervals::term("w1"), Intervals::term("w5")]),
      ]),
    )?,
  )?;
  test.check_hits(&mut rng, q, &[0])?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_ordered_with_gaps() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  let q = IntervalQuery::new(
    FIELD,
    Intervals::maxgaps(
      1,
      Intervals::ordered([
        Intervals::term("issue"),
        Intervals::term("search"),
        Intervals::term("ordered"),
      ])?,
    )?,
  )?;
  test.check_hits(&mut rng, q, &[])?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_ordered_with_gaps2() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  let q = IntervalQuery::new(
    FIELD,
    Intervals::maxgaps(
      1,
      Intervals::ordered([
        Intervals::term("alice"),
        Intervals::term("bob"),
        Intervals::term("carl"),
      ])?,
    )?,
  )?;
  test.check_hits(&mut rng, q, &[12])?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_ordered_with_no_gap() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  let q = IntervalQuery::new(
    FIELD,
    Intervals::maxgaps(
      0,
      Intervals::ordered([
        Intervals::ordered([Intervals::term("w1"), Intervals::term("w4")])?,
        Intervals::term("w5").into(),
      ])?,
    )?,
  )?;
  test.check_hits(&mut rng, q, &[0])?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_nested_or_in_contained_by() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  let q = IntervalQuery::new(
    FIELD,
    Intervals::contained_by(
      Intervals::term("genome"),
      Intervals::or([
        Intervals::term("coordinate").into(),
        Intervals::ordered([Intervals::term("coordinate"), Intervals::term("research")])?,
      ]),
    )?,
  )?;
  test.check_hits(&mut rng, q, &[6, 7])?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_defined_gaps() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  let q = IntervalQuery::new(
    FIELD,
    Intervals::phrase([
      IntervalsSourceEnum::from(Intervals::term("w1")),
      Intervals::extend(Intervals::term("w2"), 1, 0).into(),
    ])?,
  )?;
  test.check_hits(&mut rng, q, &[1, 2, 5])?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_scoring() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  let source = Intervals::ordered([
    Intervals::or([Intervals::term("w1"), Intervals::term("w2")]),
    Intervals::term("w3").into(),
  ])?;
  let q: Query = IntervalQuery::new(FIELD, source.clone())?.into();
  let td = test.searcher.search(q.clone(), 10)?;
  assert_eq!(5, td.total_hits.value());
  assert_eq!(1, td.score_docs[0].doc);
  assert_eq!(3, td.score_docs[1].doc);
  assert_eq!(0, td.score_docs[2].doc);
  assert_eq!(5, td.score_docs[3].doc);
  assert_eq!(2, td.score_docs[4].doc);

  let boost_q = BoostQuery::new(q, 2.0)?;
  let boost_td = test.searcher.search(boost_q, 10)?;
  assert_eq!(5, boost_td.total_hits.value());
  for i in 0..5 {
    assert_eq!(td.score_docs[i].score * 2.0, boost_td.score_docs[i].score);
  }

  // Changing the pivot should preserve the ranking.
  let q1 = IntervalQuery::with_pivot(FIELD, source.clone(), 2.0)?;
  let td1 = test.searcher.search(q1, 10)?;
  assert_eq!(5, td1.total_hits.value());
  assert_eq!(0.5, td1.score_docs[0].score); // freq=pivot
  for i in 0..5 {
    assert_eq!(td.score_docs[i].doc, td1.score_docs[i].doc);
  }

  // Increasing the exponent raises scores for documents with sloppy frequency
  // above the pivot and lowers scores for those below it.
  let q2 = IntervalQuery::with_pivot_and_exponent(FIELD, source.clone(), 1.2, 2.0)?;
  let td2 = test.searcher.search(q2, 10)?;
  assert_eq!(5, td2.total_hits.value());
  for i in 0..5 {
    assert_eq!(td.score_docs[i].doc, td2.score_docs[i].doc);
    if i < 2 {
      assert!(td.score_docs[i].score < td2.score_docs[i].score);
    } else {
      assert!(td.score_docs[i].score > td2.score_docs[i].score);
    }
  }

  // Reject negative values for both the pivot and the exponent.
  let e = IntervalQuery::with_pivot(FIELD, source.clone(), -1.0).unwrap_err();
  assert!(matches!(e.kind(), LuceneErrorKind::IllegalArgument(_)));
  let e = IntervalQuery::with_pivot_and_exponent(FIELD, source, 1.0, -1.0).unwrap_err();
  assert!(matches!(e.kind(), LuceneErrorKind::IllegalArgument(_)));

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_advance_behavior() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  let q = IntervalQuery::new(
    FIELD,
    Intervals::containing(
      Intervals::term("w1"),
      IntervalsSourceEnum::OneTime(Box::new(OneTimeIntervalSource)),
    )?,
  )?;
  test.check_hits(&mut rng, q, &[0, 1, 2, 3])?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_unicode_prefix() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  let q = IntervalQuery::new(FIELD, Intervals::prefix("場")?)?;
  test.check_hits(&mut rng, q, &[11])?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_extend_disjunctions() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  let q = IntervalQuery::new(
    FIELD,
    Intervals::or([
      Intervals::term("XXX").into(),
      Intervals::containing(
        Intervals::extend(Intervals::term("message"), 0, 10),
        Intervals::term("intend"),
      )?,
    ]),
  )?;
  test.check_hits(&mut rng, q, &[])?;

  test.tear_down()?;
  Ok(())
}

#[test]
fn test_equality() -> Result<()> {
  let mut rng = random();
  let test = TestIntervalQuery::set_up(&mut rng)?;

  assert_eq!(
    IntervalQuery::new("f", Intervals::regexp(".*foo")?)?,
    IntervalQuery::new("f", Intervals::regexp(".*foo")?)?
  );
  assert_eq!(
    IntervalQuery::new("f", Intervals::prefix_with_max_expansions("p", 1)?)?,
    IntervalQuery::new("f", Intervals::prefix_with_max_expansions("p", 1)?)?
  );
  assert_eq!(
    IntervalQuery::new("f", Intervals::fuzzy_term("kot", 1)?)?,
    IntervalQuery::new("f", Intervals::fuzzy_term("kot", 1)?)?
  );
  assert_eq!(
    IntervalQuery::new("f", Intervals::wildcard("*.txt")?)?,
    IntervalQuery::new("f", Intervals::wildcard("*.txt")?)?
  );
  assert_eq!(
    IntervalQuery::new(
      "f",
      Intervals::range(Some("cold"), Some("hot"), true, true)?
    )?,
    IntervalQuery::new(
      "f",
      Intervals::range(Some("cold"), Some("hot"), true, true)?
    )?
  );

  test.tear_down()?;
  Ok(())
}
