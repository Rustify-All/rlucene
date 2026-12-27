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

/*
 * Code adopted from ASL-licensed Elasticsearch.
 * https://github.com/elastic/elasticsearch/blob/7.10/server/src/test/java/org/elasticsearch/index/query/IntervalBuilderTests.java
 *
 * Licensed to Elasticsearch under one or more contributor
 * license agreements. See the NOTICE file distributed with
 * this work for additional information regarding copyright
 * ownership. Elasticsearch licenses this file to you under
 * the Apache License, Version 2.0 (the "License"); you may
 * not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *    http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing,
 * software distributed under the License is distributed on an
 * "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF ANY
 * KIND, either express or implied.  See the License for the
 * specific language governing permissions and limitations
 * under the License.
 */

use crate::core::analysis::caching_token_filter::CachingTokenFilter;
use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::index::directory_reader;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::queries::intervals::{IntervalBuilder, Intervals, IntervalsSource, IntervalsSourceEnum};
use crate::test_framework::core::analysis::{canned_token_stream::CannedTokenStream, token};
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_string_field, random,
};
use std::collections::HashMap;
use std::sync::Arc;
#[allow(dead_code)] // for quick search
struct TestIntervalBuilder;

#[test]
fn test_simple_term() -> Result<()> {
  let ts = CannedTokenStream::new(vec![token::with_range(Some("term1"), 1, 2)?]);

  let source = IntervalBuilder::analyze_text(&mut CachingTokenFilter::new(ts), -1, true)?;
  let expected = Intervals::term("term1");

  assert_eq!(IntervalsSourceEnum::from(expected), source);
  Ok(())
}

#[test]
fn test_ordered() -> Result<()> {
  let ts = CannedTokenStream::new(vec![
    token::with_range(Some("term1"), 1, 2)?,
    token::with_range(Some("term2"), 3, 4)?,
    token::with_range(Some("term3"), 5, 6)?,
  ]);

  let source = IntervalBuilder::analyze_text(&mut CachingTokenFilter::new(ts), -1, true)?;
  let expected = Intervals::ordered([
    Intervals::term("term1"),
    Intervals::term("term2"),
    Intervals::term("term3"),
  ])?;

  assert_eq!(expected, source);
  Ok(())
}

#[test]
fn test_unordered() -> Result<()> {
  let ts = CannedTokenStream::new(vec![
    token::with_range(Some("term1"), 1, 2)?,
    token::with_range(Some("term2"), 3, 4)?,
    token::with_range(Some("term3"), 5, 6)?,
  ]);

  let source = IntervalBuilder::analyze_text(&mut CachingTokenFilter::new(ts), -1, false)?;
  let expected = Intervals::unordered([
    Intervals::term("term1"),
    Intervals::term("term2"),
    Intervals::term("term3"),
  ]);

  assert_eq!(expected, source);
  Ok(())
}

#[test]
fn test_phrase() -> Result<()> {
  let ts = CannedTokenStream::new(vec![
    token::with_range(Some("term1"), 1, 2)?,
    token::with_range(Some("term2"), 3, 4)?,
    token::with_range(Some("term3"), 5, 6)?,
  ]);

  let source = IntervalBuilder::analyze_text(&mut CachingTokenFilter::new(ts), 0, true)?;
  let expected = Intervals::phrase([
    Intervals::term("term1"),
    Intervals::term("term2"),
    Intervals::term("term3"),
  ])?;

  assert_eq!(expected, source);
  Ok(())
}

#[test]
fn test_phrase_with_stopword() -> Result<()> {
  let ts = CannedTokenStream::new(vec![
    token::with_pos_inc("term1", 1, 1, 2)?,
    token::with_pos_inc("term3", 2, 5, 6)?,
  ]);

  let source = IntervalBuilder::analyze_text(&mut CachingTokenFilter::new(ts), 0, true)?;
  let expected = Intervals::phrase([
    IntervalsSourceEnum::from(Intervals::term("term1")),
    Intervals::extend(Intervals::term("term3"), 1, 0).into(),
  ])?;

  assert_eq!(expected, source);
  Ok(())
}

#[test]
fn test_empty_token_stream() -> Result<()> {
  let ts = CannedTokenStream::new(vec![]);
  let source = IntervalBuilder::analyze_text(&mut CachingTokenFilter::new(ts), 0, true)?;
  assert_eq!(
    IntervalsSourceEnum::from(Intervals::no_intervals("No terms in analyzed text")),
    source
  );
  Ok(())
}

#[test]
fn test_simple_synonyms() -> Result<()> {
  let ts = CannedTokenStream::new(vec![
    token::with_range(Some("term1"), 1, 2)?,
    token::with_range(Some("term2"), 3, 4)?,
    token::with_pos_inc("term4", 0, 3, 4)?,
    token::with_range(Some("term3"), 5, 6)?,
  ]);

  let source = IntervalBuilder::analyze_text(&mut CachingTokenFilter::new(ts), -1, true)?;
  let expected = Intervals::ordered([
    Intervals::term("term1").into(),
    Intervals::or([Intervals::term("term2"), Intervals::term("term4")]),
    Intervals::term("term3").into(),
  ])?;

  assert_eq!(expected, source);
  Ok(())
}

#[test]
fn test_simple_synonyms_with_gap() -> Result<()> {
  // term1 [] term2/term3/term4 term5
  let ts = CannedTokenStream::new(vec![
    token::with_range(Some("term1"), 1, 2)?,
    token::with_pos_inc("term2", 2, 3, 4)?,
    token::with_pos_inc("term3", 0, 3, 4)?,
    token::with_pos_inc("term4", 0, 3, 4)?,
    token::with_range(Some("term5"), 5, 6)?,
  ]);

  let source = IntervalBuilder::analyze_text(&mut CachingTokenFilter::new(ts), -1, true)?;
  let expected = Intervals::ordered([
    IntervalsSourceEnum::from(Intervals::term("term1")),
    Intervals::extend(
      Intervals::or([
        Intervals::term("term2"),
        Intervals::term("term3"),
        Intervals::term("term4"),
      ]),
      1,
      0,
    )
    .into(),
    Intervals::term("term5").into(),
  ])?;
  assert_eq!(expected, source);
  Ok(())
}

#[test]
fn test_graph_synonyms() -> Result<()> {
  // term1 term2:2/term3 term4 term5
  let ts = CannedTokenStream::new(vec![
    token::with_range(Some("term1"), 1, 2)?,
    token::with_all("term2", 1, 3, 4, 2)?,
    token::with_pos_inc("term3", 0, 3, 4)?,
    token::with_range(Some("term4"), 5, 6)?,
    token::with_range(Some("term5"), 6, 7)?,
  ]);

  let source = IntervalBuilder::analyze_text(&mut CachingTokenFilter::new(ts), -1, true)?;
  let expected = Intervals::ordered([
    Intervals::term("term1").into(),
    Intervals::or([
      Intervals::term("term2").into(),
      Intervals::phrase_terms(["term3", "term4"])?,
    ]),
    Intervals::term("term5").into(),
  ])?;

  assert_eq!(expected, source);
  Ok(())
}

#[test]
fn test_graph_synonyms_with_gaps() -> Result<()> {
  // term1 [] term2:4/term3 [] [] term4 term5
  let ts = CannedTokenStream::new(vec![
    token::with_range(Some("term1"), 1, 2)?,
    token::with_all("term2", 2, 3, 4, 4)?,
    token::with_pos_inc("term3", 0, 3, 4)?,
    token::with_pos_inc("term4", 3, 5, 6)?,
    token::with_range(Some("term5"), 6, 7)?,
  ]);

  let source = IntervalBuilder::analyze_text(&mut CachingTokenFilter::new(ts), -1, true)?;
  let expected = Intervals::ordered([
    Intervals::term("term1").into(),
    Intervals::or([
      Intervals::extend(Intervals::term("term2"), 1, 0).into(),
      Intervals::phrase([
        Intervals::extend(Intervals::term("term3"), 1, 0),
        Intervals::extend(Intervals::term("term4"), 2, 0),
      ])?,
    ]),
    Intervals::term("term5").into(),
  ])?;

  assert_eq!(expected, source);
  Ok(())
}

#[test]
fn test_graph_terminates_on_gap() -> Result<()> {
  // term1 term2:2/term3 term4 [] term5
  let ts = CannedTokenStream::new(vec![
    token::with_range(Some("term1"), 1, 2)?,
    token::with_all("term2", 1, 2, 3, 2)?,
    token::with_pos_inc("term3", 0, 2, 3)?,
    token::with_range(Some("term4"), 2, 3)?,
    token::with_pos_inc("term5", 2, 6, 7)?,
  ]);

  let source = IntervalBuilder::analyze_text(&mut CachingTokenFilter::new(ts), -1, true)?;
  let expected = Intervals::ordered([
    Intervals::term("term1").into(),
    Intervals::or([
      Intervals::term("term2").into(),
      Intervals::phrase_terms(["term3", "term4"])?,
    ]),
    Intervals::extend(Intervals::term("term5"), 1, 0).into(),
  ])?;
  assert_eq!(expected, source);
  Ok(())
}

#[test]
fn test_empty_intervals() -> Result<()> {
  let ts = CannedTokenStream::new(vec![]);
  let source = IntervalBuilder::analyze_text(&mut CachingTokenFilter::new(ts), -1, true)?;

  let mut rng = random();
  let directory = new_directory_shared(&mut rng)?;
  let w = RandomIndexWriter::new(&mut rng, directory.clone())?;
  let mut doc = Document::new();
  doc.add(new_string_field(
    &mut rng,
    "field",
    "value",
    Store::No,
    &mut HashMap::new(),
  )?);
  w.add_document(&mut rng, doc)?;
  w.close(&mut rng)?;
  let reader = Arc::new(directory_reader::open(directory.clone())?);
  let context = reader.clone().get_context()?;
  let ctx = &context.leaves()?[0];

  let it = source.intervals("field", ctx)?;
  assert!(it.is_none());

  reader.close()?;
  directory.close()?;
  Ok(())
}
