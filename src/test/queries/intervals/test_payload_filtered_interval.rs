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
use crate::core::analysis::token_stream::TokenStream;
use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::live_index_writer_config::LiveIndexWriterConfig;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::matches_iterator::MatchesIterator;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::queries::intervals::{
  IntervalIterator, Intervals, IntervalsSource, IntervalsSourceEnum, NO_MORE_INTERVALS,
};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, SIMPLE};
use crate::test_framework::core::analysis::simple_payload_filter::SimplePayloadFilter;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config_with_analyzer, new_log_merge_policy,
  new_text_field, random,
};
use crate::test_framework::core::util::test_util::TestUtil;
use std::collections::HashMap;
use std::sync::Arc;
#[allow(dead_code)] // for quick search
struct TestPayloadFilteredInterval;

#[test]
fn test_payload_filtered_interval() -> Result<()> {
  struct SimplePayloadAnalyzer {
    stored_value: AnalyzerStoredValue,
  }
  impl Analyzer for SimplePayloadAnalyzer {
    fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
      let tok = MockTokenizer::with_default_max_token_length(random(), SIMPLE.clone(), true);
      Ok(TokenStreamComponents::new(
        Box::new(SimplePayloadFilter::new(tok))
          as Box<dyn TokenStream<Attrs = Attributes> + Send + Sync>,
        None,
      ))
    }

    fn stored_value(&self) -> &AnalyzerStoredValue {
      &self.stored_value
    }
  }
  crate::impl_analyzer_close!(SimplePayloadAnalyzer);
  let analyzer: Box<dyn Analyzer> = Box::new(SimplePayloadAnalyzer {
    stored_value: AnalyzerStoredValue::new(),
  });
  let mut rng = random();
  let directory = new_directory_shared(&mut rng)?;
  let mut config = new_index_writer_config_with_analyzer(&mut rng, analyzer)?;
  config.set_max_buffered_docs(TestUtil::next_int(&mut rng, 100, 1000));
  config.set_merge_policy(new_log_merge_policy(&mut rng)?);
  let writer = RandomIndexWriter::with_config(&mut rng, directory.clone(), config);

  let mut doc = Document::new();
  doc.add(new_text_field(
    &mut rng,
    "field",
    "a sentence with words repeated words words quite often words",
    Store::No,
    &mut HashMap::new(),
  )?);
  writer.add_document(&mut rng, doc)?;
  let reader = Arc::new(writer.get_reader(&mut rng)?);
  writer.close(&mut rng)?;

  // SimplePayloadFilter stores the UTF-8 bytes of "pos: n" at position n.
  // Exclude "pos: 5" and keep the occurrences of "words" at 3, 6, and 9.
  let source = Intervals::term_with_payload("words", |b| {
    !String::from_utf8_lossy(b.expect("SimplePayloadFilter emits a payload for each term"))
      .ends_with('5')
  });
  assert_eq!("PAYLOAD_FILTERED(words)", source.to_string());

  let context = reader.clone().get_context()?;
  let mut it = source
    .intervals("field", &context.leaves()?[0])?
    .expect("intervals");
  assert_eq!(0, it.next_doc()?);
  assert_eq!(3, it.next_interval()?);
  assert_eq!(6, it.next_interval()?);
  assert_eq!(9, it.next_interval()?);
  assert_eq!(NO_MORE_INTERVALS, it.next_interval()?);

  let mut mi = source
    .matches("field", &context.leaves()?[0], 0)?
    .expect("matches");
  assert!(mi.next()?);
  assert_eq!(3, mi.start_position()?);
  assert!(mi.next()?);
  assert_eq!(6, mi.start_position()?);
  assert!(mi.next()?);
  assert_eq!(9, mi.start_position()?);
  assert!(!mi.next()?);

  reader.close()?;
  directory.close()
}

#[test]
fn test_payload_filtered_term_intervals_source_equals() {
  let interval = Intervals::term_with_payload("test", |_| true);
  let same_interval = Intervals::term_with_payload("test", |_| true);
  let different_interval = Intervals::term("test");

  assert_eq!(interval, same_interval);
  let interval = IntervalsSourceEnum::from(interval);
  assert_ne!(interval, IntervalsSourceEnum::from(different_interval));
  assert_ne!(Some(interval), None);
}
