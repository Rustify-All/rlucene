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
use crate::core::search::boost_query::BoostQuery;
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::function_query::FunctionQuery;
use crate::queries::function::valuesource::const_value_source::ConstValueSource;
use crate::test_framework::core::search::base_explanation_test_case::{
  BaseExplanationTestCase, BaseExplanationTestContext, before_class_test_explanations,
};
use crate::test_framework::core::util::lucene_test_case::random;
use std::sync::LazyLock;

#[allow(dead_code)] // for quick search
struct TestFunctionQueryExplanations;

impl BaseExplanationTestCase for TestFunctionQueryExplanations {}

static CONTEXT: LazyLock<BaseExplanationTestContext> = LazyLock::new(|| {
  before_class_test_explanations(&mut random())
    .expect("failed to initialize TestFunctionQueryExplanations")
});

#[test]
fn test_simple() -> Result<()> {
  let q = FunctionQuery::new(ConstValueSource::new(5.0));
  TestFunctionQueryExplanations.q_test(&mut random(), &CONTEXT.searcher, q, &[0, 1, 2, 3])
}

#[test]
fn test_boost() -> Result<()> {
  let q = BoostQuery::new(FunctionQuery::new(ConstValueSource::new(5.0)), 2.0)?;
  TestFunctionQueryExplanations.q_test(&mut random(), &CONTEXT.searcher, q, &[0, 1, 2, 3])
}

#[test]
#[ignore = "requires RangeMapFloatFunction"]
fn test_map_function() {}
