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
use crate::analysis::common::analysis_impl::util::char_array_iterator::CharArrayIterator;
use crate::core::util::error::lucene_error::LuceneErrorKind;
use crate::test_framework::core::util::lucene_test_case::random;
use crate::test_framework::core::util::test_util::TestUtil;
use icu_segmenter::{SentenceSegmenter, WordSegmenter};
#[allow(dead_code)] // for quick search
struct TestCharArrayIterator;

#[test]
fn test_word_instance() {
  do_tests(CharArrayIterator::new_word_instance());
}

#[test]
fn test_consume_word_instance() {
  let bi = WordSegmenter::new_dictionary();
  let mut rng = random();
  for _ in 0..10000 {
    let text: Vec<_> = TestUtil::random_unicode_string(&mut rng)
      .encode_utf16()
      .collect();
    let mut ci = CharArrayIterator::new_word_instance();
    ci.set_text(&text, 0, text.len());
    consume(bi.segment_utf16(ci.text()));
  }
}

#[test]
fn test_sentence_instance() {
  do_tests(CharArrayIterator::new_sentence_instance());
}

#[test]
fn test_consume_sentence_instance() {
  let bi = SentenceSegmenter::new();
  let mut rng = random();
  for _ in 0..10000 {
    let text: Vec<_> = TestUtil::random_unicode_string(&mut rng)
      .encode_utf16()
      .collect();
    let mut ci = CharArrayIterator::new_sentence_instance();
    ci.set_text(&text, 0, text.len());
    consume(bi.segment_utf16(ci.text()));
  }
}

fn do_tests(ci: CharArrayIterator<'_>) {
  const DONE: u16 = CharArrayIterator::DONE;
  let text = b"testing".map(u16::from);
  let mut ci = ci;
  ci.set_text(&text, 0, 7);
  assert_eq!(0, ci.get_begin_index());
  assert_eq!(7, ci.get_end_index());
  assert_eq!(0, ci.get_index());
  assert_eq!(u16::from(b't'), ci.current());
  assert_eq!(u16::from(b'e'), ci.next());
  assert_eq!(u16::from(b'g'), ci.last());
  assert_eq!(u16::from(b'n'), ci.previous());
  assert_eq!(u16::from(b't'), ci.first());
  assert_eq!(DONE, ci.previous());

  ci.set_text(&text, 0, 7);
  ci.next();
  assert_eq!(u16::from(b't'), ci.first());
  assert_eq!(ci.get_begin_index(), ci.get_index());
  ci.set_text(&[], 0, 0);
  assert_eq!(DONE, ci.first());

  ci.set_text(&text, 0, 7);
  assert_eq!(u16::from(b'g'), ci.last());
  assert_eq!(ci.get_index(), ci.get_end_index() - 1);
  ci.set_text(&[], 0, 0);
  assert_eq!(DONE, ci.last());
  assert_eq!(ci.get_end_index(), ci.get_index());

  ci.set_text(&text, 0, 7);
  assert_eq!(u16::from(b't'), ci.current());
  ci.last();
  ci.next();
  assert_eq!(DONE, ci.current());

  ci.set_text(&text[..2], 0, 2);
  assert_eq!(u16::from(b'e'), ci.next());
  assert_eq!(1, ci.get_index());
  assert_eq!(DONE, ci.next());
  assert_eq!(ci.get_end_index(), ci.get_index());

  ci.set_text(&text[..4], 0, 4);
  let e = ci.set_index(5).expect_err("out of bounds");
  assert!(matches!(e.kind(), LuceneErrorKind::IllegalArgument(_)));

  ci.set_text(&text, 0, text.len());
  ci.next();
  let mut ci2 = ci.clone();
  assert_eq!(ci.get_index(), ci2.get_index());
  assert_eq!(ci.next(), ci2.next());
  assert_eq!(ci.last(), ci2.last());
}

fn consume<I: Iterator<Item = usize>>(bi: I) {
  for _ in bi {}
}
