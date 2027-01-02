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
use crate::analysis::common::analysis_impl::core::{
  keyword_tokenizer::KeywordTokenizer, whitespace_tokenizer::WhitespaceTokenizer,
};
use crate::analysis::common::analysis_impl::shingle::shingle_filter::ShingleFilter;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::token_attributes::type_attribute::DEFAULT_TYPE;
use crate::core::analysis::token_stream::{AnalyzerTokenStreams, TokenStream};
use crate::core::index::index_writer::MAX_TERM_LENGTH;
use crate::core::util::attribute_source::AttributeSource;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_token_stream_contents1, check_one_term, check_random_data,
};
use crate::test_framework::core::analysis::canned_token_stream::CannedTokenStream;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::analysis::token::{Token, with_pos_inc};
use crate::test_framework::core::util::lucene_test_case::{random, random_multiplier};
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestShingleFilter;
fn test_token_fixture() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please", 0, 6)?,
    create_token("divide", 7, 13)?,
    create_token("this", 14, 18)?,
    create_token("sentence", 19, 27)?,
    create_token("into", 28, 32)?,
    create_token("shingles", 33, 39)?,
  ])
}
const UNIGRAM_ONLY_POSITION_INCREMENTS: &[i32] = &[1, 1, 1, 1, 1, 1];
const UNIGRAM_ONLY_TYPES: &[&str] = &["word", "word", "word", "word", "word", "word"];
fn bi_gram_tokens() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please", 0, 6)?,
    create_token("please divide", 0, 13)?,
    create_token("divide", 7, 13)?,
    create_token("divide this", 7, 18)?,
    create_token("this", 14, 18)?,
    create_token("this sentence", 14, 27)?,
    create_token("sentence", 19, 27)?,
    create_token("sentence into", 19, 32)?,
    create_token("into", 28, 32)?,
    create_token("into shingles", 28, 39)?,
    create_token("shingles", 33, 39)?,
  ])
}
const BI_GRAM_POSITION_INCREMENTS: &[i32] = &[1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1];
const BI_GRAM_TYPES: &[&str] = &[
  "word", "shingle", "word", "shingle", "word", "shingle", "word", "shingle", "word", "shingle",
  "word",
];
fn bi_gram_tokens_with_holes() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please", 0, 6)?,
    create_token("please divide", 0, 13)?,
    create_token("divide", 7, 13)?,
    create_token("divide _", 7, 19)?,
    create_token("_ sentence", 19, 27)?,
    create_token("sentence", 19, 27)?,
    create_token("sentence _", 19, 33)?,
    create_token("_ shingles", 33, 39)?,
    create_token("shingles", 33, 39)?,
  ])
}
const BI_GRAM_POSITION_INCREMENTS_WITH_HOLES: &[i32] = &[1, 0, 1, 0, 1, 1, 0, 1, 1];
const BI_GRAM_TYPES_WITH_HOLES: &[&str] = &[
  "word", "shingle", "word", "shingle", "shingle", "word", "shingle", "shingle", "word",
];
fn bi_gram_tokens_without_unigrams() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please divide", 0, 13)?,
    create_token("divide this", 7, 18)?,
    create_token("this sentence", 14, 27)?,
    create_token("sentence into", 19, 32)?,
    create_token("into shingles", 28, 39)?,
  ])
}
const BI_GRAM_POSITION_INCREMENTS_WITHOUT_UNIGRAMS: &[i32] = &[1, 1, 1, 1, 1];
const BI_GRAM_TYPES_WITHOUT_UNIGRAMS: &[&str] =
  &["shingle", "shingle", "shingle", "shingle", "shingle"];
fn bi_gram_tokens_with_holes_without_unigrams() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please divide", 0, 13)?,
    create_token("divide _", 7, 19)?,
    create_token("_ sentence", 19, 27)?,
    create_token("sentence _", 19, 33)?,
    create_token("_ shingles", 33, 39)?,
  ])
}
const BI_GRAM_POSITION_INCREMENTS_WITH_HOLES_WITHOUT_UNIGRAMS: &[i32] = &[1, 1, 1, 1, 1, 1];
fn test_single_token() -> Result<Vec<Token>> {
  Ok(vec![create_token("please", 0, 6)?])
}
fn single_token() -> Result<Vec<Token>> {
  Ok(vec![create_token("please", 0, 6)?])
}
const SINGLE_TOKEN_INCREMENTS: &[i32] = &[1];
const SINGLE_TOKEN_TYPES: &[&str] = &["word"];
fn empty_token_array() -> Result<Vec<Token>> {
  Ok(vec![])
}
const EMPTY_TOKEN_INCREMENTS_ARRAY: &[i32] = &[];
const EMPTY_TOKEN_TYPES_ARRAY: &[&str] = &[];
fn tri_gram_tokens() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please", 0, 6)?,
    create_token("please divide", 0, 13)?,
    create_token("please divide this", 0, 18)?,
    create_token("divide", 7, 13)?,
    create_token("divide this", 7, 18)?,
    create_token("divide this sentence", 7, 27)?,
    create_token("this", 14, 18)?,
    create_token("this sentence", 14, 27)?,
    create_token("this sentence into", 14, 32)?,
    create_token("sentence", 19, 27)?,
    create_token("sentence into", 19, 32)?,
    create_token("sentence into shingles", 19, 39)?,
    create_token("into", 28, 32)?,
    create_token("into shingles", 28, 39)?,
    create_token("shingles", 33, 39)?,
  ])
}
const TRI_GRAM_POSITION_INCREMENTS: &[i32] = &[1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 1];
const TRI_GRAM_TYPES: &[&str] = &[
  "word", "shingle", "shingle", "word", "shingle", "shingle", "word", "shingle", "shingle", "word",
  "shingle", "shingle", "word", "shingle", "word",
];
fn tri_gram_tokens_without_unigrams() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please divide", 0, 13)?,
    create_token("please divide this", 0, 18)?,
    create_token("divide this", 7, 18)?,
    create_token("divide this sentence", 7, 27)?,
    create_token("this sentence", 14, 27)?,
    create_token("this sentence into", 14, 32)?,
    create_token("sentence into", 19, 32)?,
    create_token("sentence into shingles", 19, 39)?,
    create_token("into shingles", 28, 39)?,
  ])
}
const TRI_GRAM_POSITION_INCREMENTS_WITHOUT_UNIGRAMS: &[i32] = &[1, 0, 1, 0, 1, 0, 1, 0, 1];
const TRI_GRAM_TYPES_WITHOUT_UNIGRAMS: &[&str] = &[
  "shingle", "shingle", "shingle", "shingle", "shingle", "shingle", "shingle", "shingle", "shingle",
];
fn four_gram_tokens() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please", 0, 6)?,
    create_token("please divide", 0, 13)?,
    create_token("please divide this", 0, 18)?,
    create_token("please divide this sentence", 0, 27)?,
    create_token("divide", 7, 13)?,
    create_token("divide this", 7, 18)?,
    create_token("divide this sentence", 7, 27)?,
    create_token("divide this sentence into", 7, 32)?,
    create_token("this", 14, 18)?,
    create_token("this sentence", 14, 27)?,
    create_token("this sentence into", 14, 32)?,
    create_token("this sentence into shingles", 14, 39)?,
    create_token("sentence", 19, 27)?,
    create_token("sentence into", 19, 32)?,
    create_token("sentence into shingles", 19, 39)?,
    create_token("into", 28, 32)?,
    create_token("into shingles", 28, 39)?,
    create_token("shingles", 33, 39)?,
  ])
}
const FOUR_GRAM_POSITION_INCREMENTS: &[i32] =
  &[1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 1, 0, 1];
const FOUR_GRAM_TYPES: &[&str] = &[
  "word", "shingle", "shingle", "shingle", "word", "shingle", "shingle", "shingle", "word",
  "shingle", "shingle", "shingle", "word", "shingle", "shingle", "word", "shingle", "word",
];
fn four_gram_tokens_without_unigrams() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please divide", 0, 13)?,
    create_token("please divide this", 0, 18)?,
    create_token("please divide this sentence", 0, 27)?,
    create_token("divide this", 7, 18)?,
    create_token("divide this sentence", 7, 27)?,
    create_token("divide this sentence into", 7, 32)?,
    create_token("this sentence", 14, 27)?,
    create_token("this sentence into", 14, 32)?,
    create_token("this sentence into shingles", 14, 39)?,
    create_token("sentence into", 19, 32)?,
    create_token("sentence into shingles", 19, 39)?,
    create_token("into shingles", 28, 39)?,
  ])
}
const FOUR_GRAM_POSITION_INCREMENTS_WITHOUT_UNIGRAMS: &[i32] =
  &[1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 1];
const FOUR_GRAM_TYPES_WITHOUT_UNIGRAMS: &[&str] = &[
  "shingle", "shingle", "shingle", "shingle", "shingle", "shingle", "shingle", "shingle",
  "shingle", "shingle", "shingle", "shingle",
];
fn tri_gram_tokens_min_tri_gram() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please", 0, 6)?,
    create_token("please divide this", 0, 18)?,
    create_token("divide", 7, 13)?,
    create_token("divide this sentence", 7, 27)?,
    create_token("this", 14, 18)?,
    create_token("this sentence into", 14, 32)?,
    create_token("sentence", 19, 27)?,
    create_token("sentence into shingles", 19, 39)?,
    create_token("into", 28, 32)?,
    create_token("shingles", 33, 39)?,
  ])
}
const TRI_GRAM_POSITION_INCREMENTS_MIN_TRI_GRAM: &[i32] = &[1, 0, 1, 0, 1, 0, 1, 0, 1, 1];
const TRI_GRAM_TYPES_MIN_TRI_GRAM: &[&str] = &[
  "word", "shingle", "word", "shingle", "word", "shingle", "word", "shingle", "word", "word",
];
fn tri_gram_tokens_without_unigrams_min_tri_gram() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please divide this", 0, 18)?,
    create_token("divide this sentence", 7, 27)?,
    create_token("this sentence into", 14, 32)?,
    create_token("sentence into shingles", 19, 39)?,
  ])
}
const TRI_GRAM_POSITION_INCREMENTS_WITHOUT_UNIGRAMS_MIN_TRI_GRAM: &[i32] = &[1, 1, 1, 1];
const TRI_GRAM_TYPES_WITHOUT_UNIGRAMS_MIN_TRI_GRAM: &[&str] =
  &["shingle", "shingle", "shingle", "shingle"];
fn four_gram_tokens_min_tri_gram() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please", 0, 6)?,
    create_token("please divide this", 0, 18)?,
    create_token("please divide this sentence", 0, 27)?,
    create_token("divide", 7, 13)?,
    create_token("divide this sentence", 7, 27)?,
    create_token("divide this sentence into", 7, 32)?,
    create_token("this", 14, 18)?,
    create_token("this sentence into", 14, 32)?,
    create_token("this sentence into shingles", 14, 39)?,
    create_token("sentence", 19, 27)?,
    create_token("sentence into shingles", 19, 39)?,
    create_token("into", 28, 32)?,
    create_token("shingles", 33, 39)?,
  ])
}
const FOUR_GRAM_POSITION_INCREMENTS_MIN_TRI_GRAM: &[i32] = &[1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 1, 1];
const FOUR_GRAM_TYPES_MIN_TRI_GRAM: &[&str] = &[
  "word", "shingle", "shingle", "word", "shingle", "shingle", "word", "shingle", "shingle", "word",
  "shingle", "word", "word",
];
fn four_gram_tokens_without_unigrams_min_tri_gram() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please divide this", 0, 18)?,
    create_token("please divide this sentence", 0, 27)?,
    create_token("divide this sentence", 7, 27)?,
    create_token("divide this sentence into", 7, 32)?,
    create_token("this sentence into", 14, 32)?,
    create_token("this sentence into shingles", 14, 39)?,
    create_token("sentence into shingles", 19, 39)?,
  ])
}
const FOUR_GRAM_POSITION_INCREMENTS_WITHOUT_UNIGRAMS_MIN_TRI_GRAM: &[i32] = &[1, 0, 1, 0, 1, 0, 1];
const FOUR_GRAM_TYPES_WITHOUT_UNIGRAMS_MIN_TRI_GRAM: &[&str] = &[
  "shingle", "shingle", "shingle", "shingle", "shingle", "shingle", "shingle",
];
fn four_gram_tokens_min_four_gram() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please", 0, 6)?,
    create_token("please divide this sentence", 0, 27)?,
    create_token("divide", 7, 13)?,
    create_token("divide this sentence into", 7, 32)?,
    create_token("this", 14, 18)?,
    create_token("this sentence into shingles", 14, 39)?,
    create_token("sentence", 19, 27)?,
    create_token("into", 28, 32)?,
    create_token("shingles", 33, 39)?,
  ])
}
const FOUR_GRAM_POSITION_INCREMENTS_MIN_FOUR_GRAM: &[i32] = &[1, 0, 1, 0, 1, 0, 1, 1, 1];
const FOUR_GRAM_TYPES_MIN_FOUR_GRAM: &[&str] = &[
  "word", "shingle", "word", "shingle", "word", "shingle", "word", "word", "word",
];
fn four_gram_tokens_without_unigrams_min_four_gram() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please divide this sentence", 0, 27)?,
    create_token("divide this sentence into", 7, 32)?,
    create_token("this sentence into shingles", 14, 39)?,
  ])
}
const FOUR_GRAM_POSITION_INCREMENTS_WITHOUT_UNIGRAMS_MIN_FOUR_GRAM: &[i32] = &[1, 1, 1];
const FOUR_GRAM_TYPES_WITHOUT_UNIGRAMS_MIN_FOUR_GRAM: &[&str] = &["shingle", "shingle", "shingle"];
fn bi_gram_tokens_no_separator() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please", 0, 6)?,
    create_token("pleasedivide", 0, 13)?,
    create_token("divide", 7, 13)?,
    create_token("dividethis", 7, 18)?,
    create_token("this", 14, 18)?,
    create_token("thissentence", 14, 27)?,
    create_token("sentence", 19, 27)?,
    create_token("sentenceinto", 19, 32)?,
    create_token("into", 28, 32)?,
    create_token("intoshingles", 28, 39)?,
    create_token("shingles", 33, 39)?,
  ])
}
const BI_GRAM_POSITION_INCREMENTS_NO_SEPARATOR: &[i32] = &[1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1];
const BI_GRAM_TYPES_NO_SEPARATOR: &[&str] = &[
  "word", "shingle", "word", "shingle", "word", "shingle", "word", "shingle", "word", "shingle",
  "word",
];
fn bi_gram_tokens_without_unigrams_no_separator() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("pleasedivide", 0, 13)?,
    create_token("dividethis", 7, 18)?,
    create_token("thissentence", 14, 27)?,
    create_token("sentenceinto", 19, 32)?,
    create_token("intoshingles", 28, 39)?,
  ])
}
const BI_GRAM_POSITION_INCREMENTS_WITHOUT_UNIGRAMS_NO_SEPARATOR: &[i32] = &[1, 1, 1, 1, 1];
const BI_GRAM_TYPES_WITHOUT_UNIGRAMS_NO_SEPARATOR: &[&str] =
  &["shingle", "shingle", "shingle", "shingle", "shingle"];
fn tri_gram_tokens_no_separator() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please", 0, 6)?,
    create_token("pleasedivide", 0, 13)?,
    create_token("pleasedividethis", 0, 18)?,
    create_token("divide", 7, 13)?,
    create_token("dividethis", 7, 18)?,
    create_token("dividethissentence", 7, 27)?,
    create_token("this", 14, 18)?,
    create_token("thissentence", 14, 27)?,
    create_token("thissentenceinto", 14, 32)?,
    create_token("sentence", 19, 27)?,
    create_token("sentenceinto", 19, 32)?,
    create_token("sentenceintoshingles", 19, 39)?,
    create_token("into", 28, 32)?,
    create_token("intoshingles", 28, 39)?,
    create_token("shingles", 33, 39)?,
  ])
}
const TRI_GRAM_POSITION_INCREMENTS_NO_SEPARATOR: &[i32] =
  &[1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 1];
const TRI_GRAM_TYPES_NO_SEPARATOR: &[&str] = &[
  "word", "shingle", "shingle", "word", "shingle", "shingle", "word", "shingle", "shingle", "word",
  "shingle", "shingle", "word", "shingle", "word",
];
fn tri_gram_tokens_without_unigrams_no_separator() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("pleasedivide", 0, 13)?,
    create_token("pleasedividethis", 0, 18)?,
    create_token("dividethis", 7, 18)?,
    create_token("dividethissentence", 7, 27)?,
    create_token("thissentence", 14, 27)?,
    create_token("thissentenceinto", 14, 32)?,
    create_token("sentenceinto", 19, 32)?,
    create_token("sentenceintoshingles", 19, 39)?,
    create_token("intoshingles", 28, 39)?,
  ])
}
const TRI_GRAM_POSITION_INCREMENTS_WITHOUT_UNIGRAMS_NO_SEPARATOR: &[i32] =
  &[1, 0, 1, 0, 1, 0, 1, 0, 1];
const TRI_GRAM_TYPES_WITHOUT_UNIGRAMS_NO_SEPARATOR: &[&str] = &[
  "shingle", "shingle", "shingle", "shingle", "shingle", "shingle", "shingle", "shingle", "shingle",
];
fn bi_gram_tokens_alt_separator() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please", 0, 6)?,
    create_token("please<SEP>divide", 0, 13)?,
    create_token("divide", 7, 13)?,
    create_token("divide<SEP>this", 7, 18)?,
    create_token("this", 14, 18)?,
    create_token("this<SEP>sentence", 14, 27)?,
    create_token("sentence", 19, 27)?,
    create_token("sentence<SEP>into", 19, 32)?,
    create_token("into", 28, 32)?,
    create_token("into<SEP>shingles", 28, 39)?,
    create_token("shingles", 33, 39)?,
  ])
}
const BI_GRAM_POSITION_INCREMENTS_ALT_SEPARATOR: &[i32] = &[1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1];
const BI_GRAM_TYPES_ALT_SEPARATOR: &[&str] = &[
  "word", "shingle", "word", "shingle", "word", "shingle", "word", "shingle", "word", "shingle",
  "word",
];
fn bi_gram_tokens_without_unigrams_alt_separator() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please<SEP>divide", 0, 13)?,
    create_token("divide<SEP>this", 7, 18)?,
    create_token("this<SEP>sentence", 14, 27)?,
    create_token("sentence<SEP>into", 19, 32)?,
    create_token("into<SEP>shingles", 28, 39)?,
  ])
}
const BI_GRAM_POSITION_INCREMENTS_WITHOUT_UNIGRAMS_ALT_SEPARATOR: &[i32] = &[1, 1, 1, 1, 1];
const BI_GRAM_TYPES_WITHOUT_UNIGRAMS_ALT_SEPARATOR: &[&str] =
  &["shingle", "shingle", "shingle", "shingle", "shingle"];
fn tri_gram_tokens_alt_separator() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please", 0, 6)?,
    create_token("please<SEP>divide", 0, 13)?,
    create_token("please<SEP>divide<SEP>this", 0, 18)?,
    create_token("divide", 7, 13)?,
    create_token("divide<SEP>this", 7, 18)?,
    create_token("divide<SEP>this<SEP>sentence", 7, 27)?,
    create_token("this", 14, 18)?,
    create_token("this<SEP>sentence", 14, 27)?,
    create_token("this<SEP>sentence<SEP>into", 14, 32)?,
    create_token("sentence", 19, 27)?,
    create_token("sentence<SEP>into", 19, 32)?,
    create_token("sentence<SEP>into<SEP>shingles", 19, 39)?,
    create_token("into", 28, 32)?,
    create_token("into<SEP>shingles", 28, 39)?,
    create_token("shingles", 33, 39)?,
  ])
}
const TRI_GRAM_POSITION_INCREMENTS_ALT_SEPARATOR: &[i32] =
  &[1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 1];
const TRI_GRAM_TYPES_ALT_SEPARATOR: &[&str] = &[
  "word", "shingle", "shingle", "word", "shingle", "shingle", "word", "shingle", "shingle", "word",
  "shingle", "shingle", "word", "shingle", "word",
];
fn tri_gram_tokens_without_unigrams_alt_separator() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please<SEP>divide", 0, 13)?,
    create_token("please<SEP>divide<SEP>this", 0, 18)?,
    create_token("divide<SEP>this", 7, 18)?,
    create_token("divide<SEP>this<SEP>sentence", 7, 27)?,
    create_token("this<SEP>sentence", 14, 27)?,
    create_token("this<SEP>sentence<SEP>into", 14, 32)?,
    create_token("sentence<SEP>into", 19, 32)?,
    create_token("sentence<SEP>into<SEP>shingles", 19, 39)?,
    create_token("into<SEP>shingles", 28, 39)?,
  ])
}
const TRI_GRAM_POSITION_INCREMENTS_WITHOUT_UNIGRAMS_ALT_SEPARATOR: &[i32] =
  &[1, 0, 1, 0, 1, 0, 1, 0, 1];
const TRI_GRAM_TYPES_WITHOUT_UNIGRAMS_ALT_SEPARATOR: &[&str] = &[
  "shingle", "shingle", "shingle", "shingle", "shingle", "shingle", "shingle", "shingle", "shingle",
];
fn tri_gram_tokens_null_separator() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please", 0, 6)?,
    create_token("pleasedivide", 0, 13)?,
    create_token("pleasedividethis", 0, 18)?,
    create_token("divide", 7, 13)?,
    create_token("dividethis", 7, 18)?,
    create_token("dividethissentence", 7, 27)?,
    create_token("this", 14, 18)?,
    create_token("thissentence", 14, 27)?,
    create_token("thissentenceinto", 14, 32)?,
    create_token("sentence", 19, 27)?,
    create_token("sentenceinto", 19, 32)?,
    create_token("sentenceintoshingles", 19, 39)?,
    create_token("into", 28, 32)?,
    create_token("intoshingles", 28, 39)?,
    create_token("shingles", 33, 39)?,
  ])
}
const TRI_GRAM_POSITION_INCREMENTS_NULL_SEPARATOR: &[i32] =
  &[1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 1];
const TRI_GRAM_TYPES_NULL_SEPARATOR: &[&str] = &[
  "word", "shingle", "shingle", "word", "shingle", "shingle", "word", "shingle", "shingle", "word",
  "shingle", "shingle", "word", "shingle", "word",
];
fn test_token_pos_incr_equal_to_n() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please", 0, 6)?,
    create_token("divide", 7, 13)?,
    create_token("this", 14, 18)?,
    create_token_with_position_increment("sentence", 29, 37, 3)?,
    create_token("into", 38, 42)?,
    create_token("shingles", 43, 49)?,
  ])
}
fn tri_gram_tokens_pos_incr_equal_to_n() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please", 0, 6)?,
    create_token("please divide", 0, 13)?,
    create_token("please divide this", 0, 18)?,
    create_token("divide", 7, 13)?,
    create_token("divide this", 7, 18)?,
    create_token("divide this _", 7, 29)?,
    create_token("this", 14, 18)?,
    create_token("this _", 14, 29)?,
    create_token("this _ _", 14, 29)?,
    create_token("_ _ sentence", 29, 37)?,
    create_token("_ sentence", 29, 37)?,
    create_token("_ sentence into", 29, 42)?,
    create_token("sentence", 29, 37)?,
    create_token("sentence into", 29, 42)?,
    create_token("sentence into shingles", 29, 49)?,
    create_token("into", 38, 42)?,
    create_token("into shingles", 38, 49)?,
    create_token("shingles", 43, 49)?,
  ])
}
const TRI_GRAM_POSITION_INCREMENTS_POS_INCR_EQUAL_TO_N: &[i32] =
  &[1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 1, 0, 1, 0, 0, 1, 0, 1];
const TRI_GRAM_TYPES_POS_INCR_EQUAL_TO_N: &[&str] = &[
  "word", "shingle", "shingle", "word", "shingle", "shingle", "word", "shingle", "shingle",
  "shingle", "shingle", "shingle", "word", "shingle", "shingle", "word", "shingle", "word",
];
fn tri_gram_tokens_pos_incr_equal_to_n_without_unigrams() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please divide", 0, 13)?,
    create_token("please divide this", 0, 18)?,
    create_token("divide this", 7, 18)?,
    create_token("divide this _", 7, 29)?,
    create_token("this _", 14, 29)?,
    create_token("this _ _", 14, 29)?,
    create_token("_ _ sentence", 29, 37)?,
    create_token("_ sentence", 29, 37)?,
    create_token("_ sentence into", 29, 42)?,
    create_token("sentence into", 29, 42)?,
    create_token("sentence into shingles", 29, 49)?,
    create_token("into shingles", 38, 49)?,
  ])
}
const TRI_GRAM_POSITION_INCREMENTS_POS_INCR_EQUAL_TO_N_WITHOUT_UNIGRAMS: &[i32] =
  &[1, 0, 1, 0, 1, 0, 1, 1, 0, 1, 0, 1, 1];
const TRI_GRAM_TYPES_POS_INCR_EQUAL_TO_N_WITHOUT_UNIGRAMS: &[&str] = &[
  "shingle", "shingle", "shingle", "shingle", "shingle", "shingle", "shingle", "shingle",
  "shingle", "shingle", "shingle", "shingle",
];
fn test_token_pos_incr_greater_than_n() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please", 0, 6)?,
    create_token_with_position_increment("divide", 57, 63, 8)?,
    create_token("this", 64, 68)?,
    create_token("sentence", 69, 77)?,
    create_token("into", 78, 82)?,
    create_token("shingles", 83, 89)?,
  ])
}
fn tri_gram_tokens_pos_incr_greater_than_n() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please", 0, 6)?,
    create_token("please _", 0, 57)?,
    create_token("please _ _", 0, 57)?,
    create_token("_ _ divide", 57, 63)?,
    create_token("_ divide", 57, 63)?,
    create_token("_ divide this", 57, 68)?,
    create_token("divide", 57, 63)?,
    create_token("divide this", 57, 68)?,
    create_token("divide this sentence", 57, 77)?,
    create_token("this", 64, 68)?,
    create_token("this sentence", 64, 77)?,
    create_token("this sentence into", 64, 82)?,
    create_token("sentence", 69, 77)?,
    create_token("sentence into", 69, 82)?,
    create_token("sentence into shingles", 69, 89)?,
    create_token("into", 78, 82)?,
    create_token("into shingles", 78, 89)?,
    create_token("shingles", 83, 89)?,
  ])
}
const TRI_GRAM_POSITION_INCREMENTS_POS_INCR_GREATER_THAN_N: &[i32] =
  &[1, 0, 0, 1, 1, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 1];
const TRI_GRAM_TYPES_POS_INCR_GREATER_THAN_N: &[&str] = &[
  "word", "shingle", "shingle", "shingle", "shingle", "shingle", "word", "shingle", "shingle",
  "word", "shingle", "shingle", "word", "shingle", "shingle", "word", "shingle", "word",
];
fn tri_gram_tokens_pos_incr_greater_than_n_without_unigrams() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please _", 0, 57)?,
    create_token("please _ _", 0, 57)?,
    create_token("_ _ divide", 57, 63)?,
    create_token("_ divide", 57, 63)?,
    create_token("_ divide this", 57, 68)?,
    create_token("divide this", 57, 68)?,
    create_token("divide this sentence", 57, 77)?,
    create_token("this sentence", 64, 77)?,
    create_token("this sentence into", 64, 82)?,
    create_token("sentence into", 69, 82)?,
    create_token("sentence into shingles", 69, 89)?,
    create_token("into shingles", 78, 89)?,
  ])
}
const TRI_GRAM_POSITION_INCREMENTS_POS_INCR_GREATER_THAN_N_WITHOUT_UNIGRAMS: &[i32] =
  &[1, 0, 1, 1, 0, 1, 0, 1, 0, 1, 0, 1];
const TRI_GRAM_TYPES_POS_INCR_GREATER_THAN_N_WITHOUT_UNIGRAMS: &[&str] = &[
  "shingle", "shingle", "shingle", "shingle", "shingle", "shingle", "shingle", "shingle",
  "shingle", "shingle", "shingle", "shingle",
];
fn set_up() -> Result<Vec<Token>> {
  Ok(vec![
    create_token("please", 0, 6)?,
    create_token("divide", 7, 13)?,
    create_token_with_position_increment("sentence", 19, 27, 2)?,
    create_token_with_position_increment("shingles", 33, 39, 2)?,
  ])
}
#[test]
fn test_bi_gram_filter() -> Result<()> {
  shingle_filter_test(
    2,
    test_token_fixture()?,
    &bi_gram_tokens()?,
    BI_GRAM_POSITION_INCREMENTS,
    BI_GRAM_TYPES,
    true,
  )
}
#[test]
fn test_bi_gram_filter_with_holes() -> Result<()> {
  shingle_filter_test(
    2,
    set_up()?,
    &bi_gram_tokens_with_holes()?,
    BI_GRAM_POSITION_INCREMENTS_WITH_HOLES,
    BI_GRAM_TYPES_WITH_HOLES,
    true,
  )
}
#[test]
fn test_bi_gram_filter_without_unigrams() -> Result<()> {
  shingle_filter_test(
    2,
    test_token_fixture()?,
    &bi_gram_tokens_without_unigrams()?,
    BI_GRAM_POSITION_INCREMENTS_WITHOUT_UNIGRAMS,
    BI_GRAM_TYPES_WITHOUT_UNIGRAMS,
    false,
  )
}
#[test]
fn test_bi_gram_filter_with_holes_without_unigrams() -> Result<()> {
  shingle_filter_test(
    2,
    set_up()?,
    &bi_gram_tokens_with_holes_without_unigrams()?,
    BI_GRAM_POSITION_INCREMENTS_WITH_HOLES_WITHOUT_UNIGRAMS,
    BI_GRAM_TYPES_WITHOUT_UNIGRAMS,
    false,
  )
}
#[test]
fn test_bi_gram_filter_with_single_token() -> Result<()> {
  shingle_filter_test(
    2,
    test_single_token()?,
    &single_token()?,
    SINGLE_TOKEN_INCREMENTS,
    SINGLE_TOKEN_TYPES,
    true,
  )
}
#[test]
fn test_bi_gram_filter_with_single_token_without_unigrams() -> Result<()> {
  shingle_filter_test(
    2,
    test_single_token()?,
    &empty_token_array()?,
    EMPTY_TOKEN_INCREMENTS_ARRAY,
    EMPTY_TOKEN_TYPES_ARRAY,
    false,
  )
}
#[test]
fn test_bi_gram_filter_with_empty_token_stream() -> Result<()> {
  shingle_filter_test(
    2,
    empty_token_array()?,
    &empty_token_array()?,
    EMPTY_TOKEN_INCREMENTS_ARRAY,
    EMPTY_TOKEN_TYPES_ARRAY,
    true,
  )
}
#[test]
fn test_bi_gram_filter_with_empty_token_stream_without_unigrams() -> Result<()> {
  shingle_filter_test(
    2,
    empty_token_array()?,
    &empty_token_array()?,
    EMPTY_TOKEN_INCREMENTS_ARRAY,
    EMPTY_TOKEN_TYPES_ARRAY,
    false,
  )
}
#[test]
fn test_tri_gram_filter() -> Result<()> {
  shingle_filter_test(
    3,
    test_token_fixture()?,
    &tri_gram_tokens()?,
    TRI_GRAM_POSITION_INCREMENTS,
    TRI_GRAM_TYPES,
    true,
  )
}
#[test]
fn test_tri_gram_filter_without_unigrams() -> Result<()> {
  shingle_filter_test(
    3,
    test_token_fixture()?,
    &tri_gram_tokens_without_unigrams()?,
    TRI_GRAM_POSITION_INCREMENTS_WITHOUT_UNIGRAMS,
    TRI_GRAM_TYPES_WITHOUT_UNIGRAMS,
    false,
  )
}
#[test]
fn test_four_gram_filter() -> Result<()> {
  shingle_filter_test(
    4,
    test_token_fixture()?,
    &four_gram_tokens()?,
    FOUR_GRAM_POSITION_INCREMENTS,
    FOUR_GRAM_TYPES,
    true,
  )
}
#[test]
fn test_four_gram_filter_without_unigrams() -> Result<()> {
  shingle_filter_test(
    4,
    test_token_fixture()?,
    &four_gram_tokens_without_unigrams()?,
    FOUR_GRAM_POSITION_INCREMENTS_WITHOUT_UNIGRAMS,
    FOUR_GRAM_TYPES_WITHOUT_UNIGRAMS,
    false,
  )
}
#[test]
fn test_tri_gram_filter_min_tri_gram() -> Result<()> {
  shingle_filter_test_with_sizes(
    3,
    3,
    test_token_fixture()?,
    &tri_gram_tokens_min_tri_gram()?,
    TRI_GRAM_POSITION_INCREMENTS_MIN_TRI_GRAM,
    TRI_GRAM_TYPES_MIN_TRI_GRAM,
    true,
  )
}
#[test]
fn test_tri_gram_filter_without_unigrams_min_tri_gram() -> Result<()> {
  shingle_filter_test_with_sizes(
    3,
    3,
    test_token_fixture()?,
    &tri_gram_tokens_without_unigrams_min_tri_gram()?,
    TRI_GRAM_POSITION_INCREMENTS_WITHOUT_UNIGRAMS_MIN_TRI_GRAM,
    TRI_GRAM_TYPES_WITHOUT_UNIGRAMS_MIN_TRI_GRAM,
    false,
  )
}
#[test]
fn test_four_gram_filter_min_tri_gram() -> Result<()> {
  shingle_filter_test_with_sizes(
    3,
    4,
    test_token_fixture()?,
    &four_gram_tokens_min_tri_gram()?,
    FOUR_GRAM_POSITION_INCREMENTS_MIN_TRI_GRAM,
    FOUR_GRAM_TYPES_MIN_TRI_GRAM,
    true,
  )
}
#[test]
fn test_four_gram_filter_without_unigrams_min_tri_gram() -> Result<()> {
  shingle_filter_test_with_sizes(
    3,
    4,
    test_token_fixture()?,
    &four_gram_tokens_without_unigrams_min_tri_gram()?,
    FOUR_GRAM_POSITION_INCREMENTS_WITHOUT_UNIGRAMS_MIN_TRI_GRAM,
    FOUR_GRAM_TYPES_WITHOUT_UNIGRAMS_MIN_TRI_GRAM,
    false,
  )
}
#[test]
fn test_four_gram_filter_min_four_gram() -> Result<()> {
  shingle_filter_test_with_sizes(
    4,
    4,
    test_token_fixture()?,
    &four_gram_tokens_min_four_gram()?,
    FOUR_GRAM_POSITION_INCREMENTS_MIN_FOUR_GRAM,
    FOUR_GRAM_TYPES_MIN_FOUR_GRAM,
    true,
  )
}
#[test]
fn test_four_gram_filter_without_unigrams_min_four_gram() -> Result<()> {
  shingle_filter_test_with_sizes(
    4,
    4,
    test_token_fixture()?,
    &four_gram_tokens_without_unigrams_min_four_gram()?,
    FOUR_GRAM_POSITION_INCREMENTS_WITHOUT_UNIGRAMS_MIN_FOUR_GRAM,
    FOUR_GRAM_TYPES_WITHOUT_UNIGRAMS_MIN_FOUR_GRAM,
    false,
  )
}
#[test]
fn test_bi_gram_filter_no_separator() -> Result<()> {
  shingle_filter_test_with_separator(
    Some(""),
    2,
    2,
    test_token_fixture()?,
    &bi_gram_tokens_no_separator()?,
    BI_GRAM_POSITION_INCREMENTS_NO_SEPARATOR,
    BI_GRAM_TYPES_NO_SEPARATOR,
    true,
  )
}
#[test]
fn test_bi_gram_filter_without_unigrams_no_separator() -> Result<()> {
  shingle_filter_test_with_separator(
    Some(""),
    2,
    2,
    test_token_fixture()?,
    &bi_gram_tokens_without_unigrams_no_separator()?,
    BI_GRAM_POSITION_INCREMENTS_WITHOUT_UNIGRAMS_NO_SEPARATOR,
    BI_GRAM_TYPES_WITHOUT_UNIGRAMS_NO_SEPARATOR,
    false,
  )
}
#[test]
fn test_tri_gram_filter_no_separator() -> Result<()> {
  shingle_filter_test_with_separator(
    Some(""),
    2,
    3,
    test_token_fixture()?,
    &tri_gram_tokens_no_separator()?,
    TRI_GRAM_POSITION_INCREMENTS_NO_SEPARATOR,
    TRI_GRAM_TYPES_NO_SEPARATOR,
    true,
  )
}
#[test]
fn test_tri_gram_filter_without_unigrams_no_separator() -> Result<()> {
  shingle_filter_test_with_separator(
    Some(""),
    2,
    3,
    test_token_fixture()?,
    &tri_gram_tokens_without_unigrams_no_separator()?,
    TRI_GRAM_POSITION_INCREMENTS_WITHOUT_UNIGRAMS_NO_SEPARATOR,
    TRI_GRAM_TYPES_WITHOUT_UNIGRAMS_NO_SEPARATOR,
    false,
  )
}
#[test]
fn test_bi_gram_filter_alt_separator() -> Result<()> {
  shingle_filter_test_with_separator(
    Some("<SEP>"),
    2,
    2,
    test_token_fixture()?,
    &bi_gram_tokens_alt_separator()?,
    BI_GRAM_POSITION_INCREMENTS_ALT_SEPARATOR,
    BI_GRAM_TYPES_ALT_SEPARATOR,
    true,
  )
}
#[test]
fn test_bi_gram_filter_without_unigrams_alt_separator() -> Result<()> {
  shingle_filter_test_with_separator(
    Some("<SEP>"),
    2,
    2,
    test_token_fixture()?,
    &bi_gram_tokens_without_unigrams_alt_separator()?,
    BI_GRAM_POSITION_INCREMENTS_WITHOUT_UNIGRAMS_ALT_SEPARATOR,
    BI_GRAM_TYPES_WITHOUT_UNIGRAMS_ALT_SEPARATOR,
    false,
  )
}
#[test]
fn test_tri_gram_filter_alt_separator() -> Result<()> {
  shingle_filter_test_with_separator(
    Some("<SEP>"),
    2,
    3,
    test_token_fixture()?,
    &tri_gram_tokens_alt_separator()?,
    TRI_GRAM_POSITION_INCREMENTS_ALT_SEPARATOR,
    TRI_GRAM_TYPES_ALT_SEPARATOR,
    true,
  )
}
#[test]
fn test_tri_gram_filter_without_unigrams_alt_separator() -> Result<()> {
  shingle_filter_test_with_separator(
    Some("<SEP>"),
    2,
    3,
    test_token_fixture()?,
    &tri_gram_tokens_without_unigrams_alt_separator()?,
    TRI_GRAM_POSITION_INCREMENTS_WITHOUT_UNIGRAMS_ALT_SEPARATOR,
    TRI_GRAM_TYPES_WITHOUT_UNIGRAMS_ALT_SEPARATOR,
    false,
  )
}
#[test]
fn test_tri_gram_filter_null_separator() -> Result<()> {
  shingle_filter_test_with_separator(
    None,
    2,
    3,
    test_token_fixture()?,
    &tri_gram_tokens_null_separator()?,
    TRI_GRAM_POSITION_INCREMENTS_NULL_SEPARATOR,
    TRI_GRAM_TYPES_NULL_SEPARATOR,
    true,
  )
}
#[test]
fn test_position_increment_equal_to_n() -> Result<()> {
  shingle_filter_test_with_sizes(
    2,
    3,
    test_token_pos_incr_equal_to_n()?,
    &tri_gram_tokens_pos_incr_equal_to_n()?,
    TRI_GRAM_POSITION_INCREMENTS_POS_INCR_EQUAL_TO_N,
    TRI_GRAM_TYPES_POS_INCR_EQUAL_TO_N,
    true,
  )
}
#[test]
fn test_position_increment_equal_to_nwithout_unigrams() -> Result<()> {
  shingle_filter_test_with_sizes(
    2,
    3,
    test_token_pos_incr_equal_to_n()?,
    &tri_gram_tokens_pos_incr_equal_to_n_without_unigrams()?,
    TRI_GRAM_POSITION_INCREMENTS_POS_INCR_EQUAL_TO_N_WITHOUT_UNIGRAMS,
    TRI_GRAM_TYPES_POS_INCR_EQUAL_TO_N_WITHOUT_UNIGRAMS,
    false,
  )
}
#[test]
fn test_position_increment_greater_than_n() -> Result<()> {
  shingle_filter_test_with_sizes(
    2,
    3,
    test_token_pos_incr_greater_than_n()?,
    &tri_gram_tokens_pos_incr_greater_than_n()?,
    TRI_GRAM_POSITION_INCREMENTS_POS_INCR_GREATER_THAN_N,
    TRI_GRAM_TYPES_POS_INCR_GREATER_THAN_N,
    true,
  )
}
#[test]
fn test_position_increment_greater_than_nwithout_unigrams() -> Result<()> {
  shingle_filter_test_with_sizes(
    2,
    3,
    test_token_pos_incr_greater_than_n()?,
    &tri_gram_tokens_pos_incr_greater_than_n_without_unigrams()?,
    TRI_GRAM_POSITION_INCREMENTS_POS_INCR_GREATER_THAN_N_WITHOUT_UNIGRAMS,
    TRI_GRAM_TYPES_POS_INCR_GREATER_THAN_N_WITHOUT_UNIGRAMS,
    false,
  )
}
#[test]
fn test_reset() -> Result<()> {
  let mut ws_tokenizer = WhitespaceTokenizer::new()?;
  ws_tokenizer.set_reader("please divide this sentence".into())?;
  let mut filter = ShingleFilter::with_max_shingle_size(ws_tokenizer, 2)?;
  assert_token_stream_contents1(
    &mut filter,
    &[
      "please",
      "please divide",
      "divide",
      "divide this",
      "this",
      "this sentence",
      "sentence",
    ],
    Some(&[0, 0, 7, 7, 14, 14, 19]),
    Some(&[6, 13, 13, 18, 18, 27, 27]),
    Some(&[
      DEFAULT_TYPE,
      "shingle",
      DEFAULT_TYPE,
      "shingle",
      DEFAULT_TYPE,
      "shingle",
      DEFAULT_TYPE,
    ]),
    Some(&[1, 0, 1, 0, 1, 0, 1]),
    None,
    None,
    None,
    None,
    true,
    None,
    None,
  )?;
  filter.set_reader("please divide this sentence".into())?;
  assert_token_stream_contents1(
    &mut filter,
    &[
      "please",
      "please divide",
      "divide",
      "divide this",
      "this",
      "this sentence",
      "sentence",
    ],
    Some(&[0, 0, 7, 7, 14, 14, 19]),
    Some(&[6, 13, 13, 18, 18, 27, 27]),
    Some(&[
      DEFAULT_TYPE,
      "shingle",
      DEFAULT_TYPE,
      "shingle",
      DEFAULT_TYPE,
      "shingle",
      DEFAULT_TYPE,
    ]),
    Some(&[1, 0, 1, 0, 1, 0, 1]),
    None,
    None,
    None,
    None,
    true,
    None,
    None,
  )
}
#[test]
fn test_output_unigrams_if_no_shingles_single_token_case() -> Result<()> {
  shingle_filter_test_with_fallback(
    2,
    2,
    test_single_token()?,
    &single_token()?,
    SINGLE_TOKEN_INCREMENTS,
    SINGLE_TOKEN_TYPES,
    false,
    true,
  )
}
#[test]
fn test_output_unigrams_if_no_shingles_with_simple_bigram() -> Result<()> {
  shingle_filter_test_with_fallback(
    2,
    2,
    test_token_fixture()?,
    &bi_gram_tokens()?,
    BI_GRAM_POSITION_INCREMENTS,
    BI_GRAM_TYPES,
    true,
    true,
  )
}
#[test]
fn test_output_unigrams_if_no_shingles_with_simple_unigramless_bigram() -> Result<()> {
  shingle_filter_test_with_fallback(
    2,
    2,
    test_token_fixture()?,
    &bi_gram_tokens_without_unigrams()?,
    BI_GRAM_POSITION_INCREMENTS_WITHOUT_UNIGRAMS,
    BI_GRAM_TYPES_WITHOUT_UNIGRAMS,
    false,
    true,
  )
}
#[test]
fn test_output_unigrams_if_no_shingles_with_multiple_input_tokens() -> Result<()> {
  shingle_filter_test_with_fallback(
    7,
    7,
    test_token_fixture()?,
    &test_token_fixture()?,
    UNIGRAM_ONLY_POSITION_INCREMENTS,
    UNIGRAM_ONLY_TYPES,
    false,
    true,
  )
}
fn shingle_filter_test(
  max_size: i32,
  tokens_to_shingle: Vec<Token>,
  tokens_to_compare: &[Token],
  position_increments: &[i32],
  types: &[&str],
  output_unigrams: bool,
) -> Result<()> {
  let mut filter =
    ShingleFilter::with_max_shingle_size(CannedTokenStream::new(tokens_to_shingle), max_size)?;

  filter.set_output_unigrams(output_unigrams);

  shingle_filter_test_common(filter, tokens_to_compare, position_increments, types)
}
fn shingle_filter_test_with_sizes(
  min_size: i32,
  max_size: i32,
  tokens_to_shingle: Vec<Token>,
  tokens_to_compare: &[Token],
  position_increments: &[i32],
  types: &[&str],
  output_unigrams: bool,
) -> Result<()> {
  let mut filter = ShingleFilter::new(
    CannedTokenStream::new(tokens_to_shingle),
    min_size,
    max_size,
  )?;

  filter.set_output_unigrams(output_unigrams);

  shingle_filter_test_common(filter, tokens_to_compare, position_increments, types)
}
#[allow(clippy::too_many_arguments)]
fn shingle_filter_test_with_fallback(
  min_size: i32,
  max_size: i32,
  tokens_to_shingle: Vec<Token>,
  tokens_to_compare: &[Token],
  position_increments: &[i32],
  types: &[&str],
  output_unigrams: bool,
  output_unigrams_if_no_shingles: bool,
) -> Result<()> {
  let mut filter = ShingleFilter::new(
    CannedTokenStream::new(tokens_to_shingle),
    min_size,
    max_size,
  )?;

  filter.set_output_unigrams(output_unigrams);
  filter.set_output_unigrams_if_no_shingles(output_unigrams_if_no_shingles);
  shingle_filter_test_common(filter, tokens_to_compare, position_increments, types)
}
#[allow(clippy::too_many_arguments)]
fn shingle_filter_test_with_separator(
  token_separator: Option<&str>,
  min_size: i32,
  max_size: i32,
  tokens_to_shingle: Vec<Token>,
  tokens_to_compare: &[Token],
  position_increments: &[i32],
  types: &[&str],
  output_unigrams: bool,
) -> Result<()> {
  let mut filter = ShingleFilter::new(
    CannedTokenStream::new(tokens_to_shingle),
    min_size,
    max_size,
  )?;
  filter.set_token_separator(token_separator);
  filter.set_output_unigrams(output_unigrams);

  shingle_filter_test_common(filter, tokens_to_compare, position_increments, types)
}
fn shingle_filter_test_common(
  mut filter: ShingleFilter<CannedTokenStream>,
  tokens_to_compare: &[Token],
  position_increments: &[i32],
  types: &[&str],
) -> Result<()> {
  let mut text = Vec::with_capacity(tokens_to_compare.len());
  let mut start_offsets = Vec::with_capacity(tokens_to_compare.len());
  let mut end_offsets = Vec::with_capacity(tokens_to_compare.len());
  for token in tokens_to_compare {
    text.push(token.to_string());
    start_offsets.push(token.start_offset()?);
    end_offsets.push(token.end_offset()?);
  }
  let text: Vec<&str> = text.iter().map(String::as_str).collect();
  assert_token_stream_contents1(
    &mut filter,
    &text,
    Some(&start_offsets),
    Some(&end_offsets),
    Some(types),
    Some(position_increments),
    None,
    None,
    None,
    None,
    true,
    None,
    None,
  )
}
fn create_token(term: &str, start: i32, offset: i32) -> Result<Token> {
  create_token_with_position_increment(term, start, offset, 1)
}
fn create_token_with_position_increment(
  term: &str,
  start: i32,
  offset: i32,
  position_increment: i32,
) -> Result<Token> {
  with_pos_inc(term, position_increment, start, offset)
}

struct ShingleTestAnalyzer<F> {
  stored: AnalyzerStoredValue,
  components: F,
}
impl<F> ShingleTestAnalyzer<F> {
  fn new(components: F) -> Self {
    Self {
      stored: AnalyzerStoredValue::new(),
      components,
    }
  }
}
impl<F: Fn() -> Result<TokenStreamComponents> + Send + Sync> Analyzer for ShingleTestAnalyzer<F> {
  fn create_components(&self, _field: &str) -> Result<TokenStreamComponents> {
    (self.components)()
  }
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored
  }
}
impl<F> Closeable for ShingleTestAnalyzer<F> {
  fn close(&mut self) -> Result<()> {
    self.stored.close()
  }
}
#[test]
fn test_random_strings() -> Result<()> {
  let a = Arc::new(ShingleTestAnalyzer::new(|| {
    let tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(ShingleFilter::with_defaults(tokenizer))),
      None,
    ))
  }));
  check_random_data(&mut random(), &a, 200 * random_multiplier(), 20)?;
  Arc::into_inner(a).expect("released analyzer").close()
}
#[test]
fn test_random_huge_strings() -> Result<()> {
  let mut rng = random();
  let a = Arc::new(ShingleTestAnalyzer::new(|| {
    let tokenizer =
      MockTokenizer::with_automaton(random(), WHITESPACE.clone(), false, MAX_TERM_LENGTH / 2);
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(ShingleFilter::with_defaults(tokenizer))),
      None,
    ))
  }));
  check_random_data(&mut rng, &a, 3 * random_multiplier(), 8192)?;
  Arc::into_inner(a).expect("released analyzer").close()
}
#[test]
fn test_empty_term() -> Result<()> {
  let mut a = ShingleTestAnalyzer::new(|| {
    let tokenizer = KeywordTokenizer::new()?;
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(ShingleFilter::with_defaults(tokenizer))),
      None,
    ))
  });
  check_one_term(&mut random(), &a, "", "")?;
  a.close()
}
#[test]
fn test_trailing_hole1() -> Result<()> {
  let input_tokens = vec![create_token("wizard", 0, 6)?];
  let mut filter = ShingleFilter::new(
    CannedTokenStream::with_offset_pos_inc(9, 1, input_tokens),
    2,
    2,
  )?;
  assert_token_stream_contents1(
    &mut filter,
    &["wizard", "wizard _"],
    Some(&[0, 0]),
    Some(&[6, 9]),
    None,
    Some(&[1, 0]),
    None,
    Some(9),
    None,
    None,
    true,
    None,
    None,
  )?;
  Ok(())
}
#[test]
fn test_trailing_hole2() -> Result<()> {
  let input_tokens = vec![
    create_token("purple", 0, 6)?,
    create_token("wizard", 7, 13)?,
  ];
  let mut filter = ShingleFilter::new(
    CannedTokenStream::with_offset_pos_inc(16, 1, input_tokens),
    2,
    2,
  )?;
  assert_token_stream_contents1(
    &mut filter,
    &["purple", "purple wizard", "wizard", "wizard _"],
    Some(&[0, 0, 7, 7]),
    Some(&[6, 13, 13, 16]),
    None,
    Some(&[1, 0, 1, 0]),
    None,
    Some(16),
    None,
    None,
    true,
    None,
    None,
  )?;
  Ok(())
}
#[test]
fn test_two_trailing_holes() -> Result<()> {
  let input_tokens = vec![
    create_token("purple", 0, 6)?,
    create_token("wizard", 7, 13)?,
  ];
  let mut filter = ShingleFilter::new(
    CannedTokenStream::with_offset_pos_inc(20, 2, input_tokens),
    2,
    2,
  )?;
  assert_token_stream_contents1(
    &mut filter,
    &["purple", "purple wizard", "wizard", "wizard _"],
    Some(&[0, 0, 7, 7]),
    Some(&[6, 13, 13, 20]),
    None,
    Some(&[1, 0, 1, 0]),
    None,
    Some(20),
    None,
    None,
    true,
    None,
    None,
  )?;
  Ok(())
}
#[test]
fn test_two_trailing_holes_tri_shingle() -> Result<()> {
  let input_tokens = vec![
    create_token("purple", 0, 6)?,
    create_token("wizard", 7, 13)?,
  ];
  let mut filter = ShingleFilter::new(
    CannedTokenStream::with_offset_pos_inc(20, 2, input_tokens),
    2,
    3,
  )?;
  assert_token_stream_contents1(
    &mut filter,
    &[
      "purple",
      "purple wizard",
      "purple wizard _",
      "wizard",
      "wizard _",
      "wizard _ _",
    ],
    Some(&[0, 0, 0, 7, 7, 7]),
    Some(&[6, 13, 20, 13, 20, 20]),
    None,
    Some(&[1, 0, 0, 1, 0, 0]),
    None,
    Some(20),
    None,
    None,
    true,
    None,
    None,
  )?;
  Ok(())
}
#[test]
fn test_two_trailing_holes_tri_shingle_with_token_filler() -> Result<()> {
  let input_tokens = vec![
    create_token("purple", 0, 6)?,
    create_token("wizard", 7, 13)?,
  ];
  let mut filter = ShingleFilter::new(
    CannedTokenStream::with_offset_pos_inc(20, 2, input_tokens.clone()),
    2,
    3,
  )?;
  filter.set_filler_token(Some("--"));
  assert_token_stream_contents1(
    &mut filter,
    &[
      "purple",
      "purple wizard",
      "purple wizard --",
      "wizard",
      "wizard --",
      "wizard -- --",
    ],
    Some(&[0, 0, 0, 7, 7, 7]),
    Some(&[6, 13, 20, 13, 20, 20]),
    None,
    Some(&[1, 0, 0, 1, 0, 0]),
    None,
    Some(20),
    None,
    None,
    true,
    None,
    None,
  )?;
  let mut filter = ShingleFilter::new(
    CannedTokenStream::with_offset_pos_inc(20, 2, input_tokens.clone()),
    2,
    3,
  )?;
  filter.set_filler_token(Some(""));
  assert_token_stream_contents1(
    &mut filter,
    &[
      "purple",
      "purple wizard",
      "purple wizard ",
      "wizard",
      "wizard ",
      "wizard  ",
    ],
    Some(&[0, 0, 0, 7, 7, 7]),
    Some(&[6, 13, 20, 13, 20, 20]),
    None,
    Some(&[1, 0, 0, 1, 0, 0]),
    None,
    Some(20),
    None,
    None,
    true,
    None,
    None,
  )?;
  let mut filter = ShingleFilter::new(
    CannedTokenStream::with_offset_pos_inc(20, 2, input_tokens.clone()),
    2,
    3,
  )?;
  filter.set_filler_token(None);
  assert_token_stream_contents1(
    &mut filter,
    &[
      "purple",
      "purple wizard",
      "purple wizard ",
      "wizard",
      "wizard ",
      "wizard  ",
    ],
    Some(&[0, 0, 0, 7, 7, 7]),
    Some(&[6, 13, 20, 13, 20, 20]),
    None,
    Some(&[1, 0, 0, 1, 0, 0]),
    None,
    Some(20),
    None,
    None,
    true,
    None,
    None,
  )?;
  let mut filter = ShingleFilter::new(
    CannedTokenStream::with_offset_pos_inc(20, 2, input_tokens),
    2,
    3,
  )?;
  filter.set_filler_token(None);
  filter.set_token_separator(None);
  assert_token_stream_contents1(
    &mut filter,
    &[
      "purple",
      "purplewizard",
      "purplewizard",
      "wizard",
      "wizard",
      "wizard",
    ],
    Some(&[0, 0, 0, 7, 7, 7]),
    Some(&[6, 13, 20, 13, 20, 20]),
    None,
    Some(&[1, 0, 0, 1, 0, 0]),
    None,
    Some(20),
    None,
    None,
    true,
    None,
    None,
  )?;
  Ok(())
}
#[test]
fn test_position_length() -> Result<()> {
  let a = ShingleTestAnalyzer::new(|| {
    let tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    let mut filter = ShingleFilter::new(tokenizer, 4, 4)?;
    filter.set_output_unigrams(false);
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(filter)),
      None,
    ))
  });
  assert_token_stream_contents1(
    &mut *a.token_stream("", "to be or not to be".into())?,
    &["to be or not", "be or not to", "or not to be"],
    Some(&[0, 3, 6]),
    Some(&[12, 15, 18]),
    None,
    Some(&[1, 1, 1]),
    Some(&[1, 1, 1]),
    Some(18),
    None,
    None,
    false,
    None,
    None,
  )?;
  let a = ShingleTestAnalyzer::new(|| {
    let tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    let mut filter = ShingleFilter::new(tokenizer, 2, 4)?;
    filter.set_output_unigrams(false);
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(filter)),
      None,
    ))
  });
  assert_token_stream_contents1(
    &mut *a.token_stream("", "to be or not to be".into())?,
    &[
      "to be",
      "to be or",
      "to be or not",
      "be or",
      "be or not",
      "be or not to",
      "or not",
      "or not to",
      "or not to be",
      "not to",
      "not to be",
      "to be",
    ],
    Some(&[0, 0, 0, 3, 3, 3, 6, 6, 6, 9, 9, 13]),
    Some(&[5, 8, 12, 8, 12, 15, 12, 15, 18, 15, 18, 18]),
    None,
    Some(&[1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 1]),
    Some(&[1, 2, 3, 1, 2, 3, 1, 2, 3, 1, 2, 1]),
    Some(18),
    None,
    None,
    false,
    None,
    None,
  )?;
  let a = ShingleTestAnalyzer::new(|| {
    let tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    let mut filter = ShingleFilter::new(tokenizer, 3, 4)?;
    filter.set_output_unigrams(false);
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(filter)),
      None,
    ))
  });
  assert_token_stream_contents1(
    &mut *a.token_stream("", "to be or not to be".into())?,
    &[
      "to be or",
      "to be or not",
      "be or not",
      "be or not to",
      "or not to",
      "or not to be",
      "not to be",
    ],
    Some(&[0, 0, 3, 3, 6, 6, 9]),
    Some(&[8, 12, 12, 15, 15, 18, 18]),
    None,
    Some(&[1, 0, 1, 0, 1, 0, 1, 0]),
    Some(&[1, 2, 1, 2, 1, 2, 1, 2]),
    Some(18),
    None,
    None,
    false,
    None,
    None,
  )?;
  let a = ShingleTestAnalyzer::new(|| {
    let tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    let mut filter = ShingleFilter::new(tokenizer, 3, 5)?;
    filter.set_output_unigrams(false);
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(filter)),
      None,
    ))
  });
  assert_token_stream_contents1(
    &mut *a.token_stream("", "to be or not to be".into())?,
    &[
      "to be or",
      "to be or not",
      "to be or not to",
      "be or not",
      "be or not to",
      "be or not to be",
      "or not to",
      "or not to be",
      "not to be",
    ],
    Some(&[0, 0, 0, 3, 3, 3, 6, 6, 9, 9]),
    Some(&[8, 12, 15, 12, 15, 18, 15, 18, 18]),
    None,
    Some(&[1, 0, 0, 1, 0, 0, 1, 0, 1, 0]),
    Some(&[1, 2, 3, 1, 2, 3, 1, 2, 1]),
    Some(18),
    None,
    None,
    false,
    None,
    None,
  )?;
  Ok(())
}
