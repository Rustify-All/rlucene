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
use crate::core::analysis::reader::StringReader;
use crate::core::document::document::Document;
use crate::core::document::text_field::TextField;
use crate::core::index::bytes_ref::{BytesRef, BytesRefValue};
use crate::core::index::index_reader::IndexReader;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::postings_enum::{ALL, PostingsEnum};
use crate::core::index::term::Term;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
use crate::core::search::query::QueryBase;
use crate::core::search::score_mode::ScoreMode;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::queries::span::span_collector::SpanCollector;
use crate::queries::span::span_near_query::SpanNearQuery;
use crate::queries::span::span_term_query::SpanTermQuery;
use crate::queries::span::span_weight::Postings;
use crate::queries::span::spans::{NO_MORE_POSITIONS, Spans};
use crate::test_framework::core::analysis::mock_payload_analyzer::MockPayloadAnalyzer;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::lucene_test_case::{
  get_only_leaf_reader, new_directory_shared, new_searcher, random,
};

#[allow(dead_code)] // for quick search
struct TestPayloadSpanPositions;

#[derive(Default)]
struct PayloadSpanCollector {
  payloads: Vec<BytesRef<Vec<u8>>>,
}

impl SpanCollector for PayloadSpanCollector {
  fn collect_leaf<P: PostingsEnum>(
    &mut self,
    postings: &mut P,
    _position: i32,
    _term: &Term,
  ) -> Result<()> {
    if let Some(payload) = postings.get_payload()? {
      self.payloads.push(payload.into_owned());
    }
    Ok(())
  }

  fn reset(&mut self) {
    self.payloads.clear();
  }
}

#[test]
fn test_payloads_pos0() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let writer =
    RandomIndexWriter::with_analyzer(&mut random, dir.clone(), MockPayloadAnalyzer::new())?;
  let mut doc = Document::new();
  doc.add(TextField::from_reader(
    "content",
    StringReader::new("a a b c d e a f g h i j a b k k"),
  )?);
  writer.add_document(&mut random, doc)?;

  let reader_from_writer = writer.get_reader(&mut random)?;
  let r = get_only_leaf_reader(&reader_from_writer)?;
  let mut tp = r
    .postings_with_flag(&Term::from_text("content", "a"), ALL as i32)?
    .expect("expected postings for a");

  assert_ne!(NO_MORE_DOCS, tp.next_doc()?);
  // "a" occurs 4 times
  assert_eq!(4, tp.freq()?);
  assert_eq!(0, tp.next_position()?);
  assert_eq!(1, tp.next_position()?);
  assert_eq!(3, tp.next_position()?);
  assert_eq!(6, tp.next_position()?);

  // Only one doc has "a".
  assert_eq!(NO_MORE_DOCS, tp.next_doc()?);

  let searcher = new_searcher(&mut random, get_only_leaf_reader(&reader_from_writer)?)?;
  let stq1 = SpanTermQuery::new(Term::from_text("content", "a"));
  let stq2 = SpanTermQuery::new(Term::from_text("content", "k"));
  let sqs = [stq1.into(), stq2.into()];
  let snq = SpanNearQuery::new(sqs, 30, false)?;

  let mut count = 0;
  let mut saw_zero = false;
  if cfg!(feature = "test_log_verbose") {
    println!("\ngetPayloadSpans test");
  }
  let mut collector = PayloadSpanCollector::default();
  let mut pspans = snq
    .clone()
    .create_weight(&searcher, &ScoreMode::CompleteNoScores, 1.0)?
    .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Payloads)?
    .expect("expected payload spans");
  while pspans.next_doc()? != NO_MORE_DOCS {
    while pspans.next_start_position()? != NO_MORE_POSITIONS {
      if cfg!(feature = "test_log_verbose") {
        println!(
          "doc {}: span {} to {}",
          pspans.doc_id(),
          pspans.start_position(),
          pspans.end_position()
        );
      }
      collector.reset();
      pspans.collect(&mut collector)?;
      saw_zero |= pspans.start_position() == 0;
      for payload in &collector.payloads {
        count += 1;
        if cfg!(feature = "test_log_verbose") {
          println!("  payload: {}", Term::get_string(payload)?);
        }
      }
    }
  }
  assert!(saw_zero);
  assert_eq!(8, count);

  // println!("\ngetSpans test");
  let mut spans = snq
    .create_weight(&searcher, &ScoreMode::CompleteNoScores, 1.0)?
    .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Positions)?
    .expect("expected spans");
  count = 0;
  saw_zero = false;
  while spans.next_doc()? != NO_MORE_DOCS {
    while spans.next_start_position()? != NO_MORE_POSITIONS {
      count += 1;
      saw_zero |= spans.start_position() == 0;
      // println!("{} - {} - {}", spans.doc_id(), spans.start_position(), spans.end_position());
    }
  }
  assert_eq!(4, count);
  assert!(saw_zero);

  writer.close(&mut random)?;
  reader_from_writer.close()?;
  dir.close()
}
