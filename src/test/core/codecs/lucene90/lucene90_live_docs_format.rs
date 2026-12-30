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
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::index::base_live_docs_format_test_case::BaseLiveDocsFormatTestCase;
use crate::test_framework::core::util::lucene_test_case::random;

#[allow(dead_code)] // Runs the shared live document checks.
pub struct TestLucene90LiveDocsFormat;
impl BaseLiveDocsFormatTestCase for TestLucene90LiveDocsFormat {}
#[test]
fn test_dense_live_docs() -> Result<()> {
  let mut random = random();
  let test = TestLucene90LiveDocsFormat;
  test.test_dense_live_docs(&mut random)
}
#[test]
fn test_empty_live_docs() -> Result<()> {
  let mut random = random();
  let test = TestLucene90LiveDocsFormat;
  test.test_empty_live_docs(&mut random)
}
#[test]
fn test_sparse_live_docs() -> Result<()> {
  let mut random = random();
  let test = TestLucene90LiveDocsFormat;
  test.test_sparse_live_docs(&mut random)
}
#[cfg(feature = "monster")]
#[test]
#[ignore = "monster"]
fn test_overflow() -> Result<()> {
  let mut random = random();
  let test = TestLucene90LiveDocsFormat;
  test.test_overflow(&mut random)
}
