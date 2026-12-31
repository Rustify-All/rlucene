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
use super::path_hierarchy_tokenizer::{DEFAULT_DELIMITER, DEFAULT_SKIP, PathHierarchyTokenizer};
use super::reverse_path_hierarchy_tokenizer::ReversePathHierarchyTokenizer;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::tokenizer_factory::TokenizerFactory;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::any::type_name;
use std::collections::HashMap;
use std::fmt;
use std::marker::PhantomData;

/// Creates a prefix or suffix tokenizer. Use [`Self::with_factory`] when `reverse` comes from the
/// argument map. `delimiter` defaults to a slash, `replace` to the delimiter and `skip` to zero.
///
/// Typically expand the hierarchy on just one side of a search. With prefixes indexed, a single
/// query term `Books/NonFic` matches that path and descendants such as `Books/NonFic/Law`, but
/// neither `Books` nor `Books/Fic`.
pub struct PathHierarchyTokenizerFactory<T = PathHierarchyTokenizer> {
  pub base: AbstractAnalysisFactory,
  delimiter: char,
  replacement: char,
  skip: i32,
  tokenizer: PhantomData<fn() -> T>,
}

impl<T> fmt::Debug for PathHierarchyTokenizerFactory<T> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_struct("PathHierarchyTokenizerFactory")
      .field("base", &self.base)
      .field("delimiter", &self.delimiter)
      .field("replacement", &self.replacement)
      .field("skip", &self.skip)
      .field("tokenizer", &type_name::<T>())
      .finish()
  }
}

impl PathHierarchyTokenizerFactory {
  /// The analysis configuration name for both directions.
  pub const NAME: &'static str = "pathHierarchy";

  /// Creates a prefix factory. An explicit reverse option must agree with the type.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    Self::parse(args, false, Ok, |_| {
      Err(LuceneError::illegal_argument("expected reverse=false"))
    })
  }

  /// Selects the concrete factory once, before building the rest of the analysis chain.
  /// Only the callback for the configured direction runs. Both callbacks must
  /// return the same result type, for example by passing each factory to the
  /// same generic consumer.
  pub fn with_factory<R, F, B>(
    args: &mut HashMap<String, String>,
    forward: F,
    reverse: B,
  ) -> Result<R>
  where
    F: FnOnce(Self) -> Result<R>,
    B: FnOnce(PathHierarchyTokenizerFactory<ReversePathHierarchyTokenizer>) -> Result<R>,
  {
    Self::parse(args, false, forward, reverse)
  }

  fn parse<R, F, B>(
    args: &mut HashMap<String, String>,
    default_reverse: bool,
    forward: F,
    reverse: B,
  ) -> Result<R>
  where
    F: FnOnce(Self) -> Result<R>,
    B: FnOnce(PathHierarchyTokenizerFactory<ReversePathHierarchyTokenizer>) -> Result<R>,
  {
    let base = AbstractAnalysisFactory::new(args)?;
    let delimiter = AbstractAnalysisFactory::get_char(args, "delimiter", DEFAULT_DELIMITER)?;
    let replacement = AbstractAnalysisFactory::get_char(args, "replace", delimiter)?;
    let is_reverse = AbstractAnalysisFactory::get_boolean(args, "reverse", default_reverse);
    let skip = AbstractAnalysisFactory::get_int(args, "skip", DEFAULT_SKIP)?;
    AbstractAnalysisFactory::reject_unknown(args)?;
    if is_reverse {
      return reverse(PathHierarchyTokenizerFactory {
        base,
        delimiter,
        replacement,
        skip,
        tokenizer: PhantomData,
      });
    }
    forward(Self {
      base,
      delimiter,
      replacement,
      skip,
      tokenizer: PhantomData,
    })
  }

  /// Returns an error because this factory requires an argument map.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}

impl PathHierarchyTokenizerFactory<ReversePathHierarchyTokenizer> {
  /// Creates a suffix factory. An explicit reverse option must agree with the type.
  pub fn new_reverse(args: &mut HashMap<String, String>) -> Result<Self> {
    PathHierarchyTokenizerFactory::parse(
      args,
      true,
      |_| Err(LuceneError::illegal_argument("expected reverse=true")),
      Ok,
    )
  }
}

impl TokenizerFactory for PathHierarchyTokenizerFactory<PathHierarchyTokenizer> {
  type Stream = PathHierarchyTokenizer;

  fn create_with_att(&self, att: Attributes) -> Result<Self::Stream> {
    PathHierarchyTokenizer::with_att(att, self.delimiter, self.replacement, self.skip)
  }
}

impl TokenizerFactory for PathHierarchyTokenizerFactory<ReversePathHierarchyTokenizer> {
  type Stream = ReversePathHierarchyTokenizer;

  fn create_with_att(&self, att: Attributes) -> Result<Self::Stream> {
    ReversePathHierarchyTokenizer::with_att(att, self.delimiter, self.replacement, self.skip)
  }
}
