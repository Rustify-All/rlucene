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
use super::analyzer::{Analyzer, TokenStreamComponents};
use super::reader::ReaderEnum;
use super::token_stream::NormalizeTokenStream;
use crate::core::util::error::lucene_error::Result;

/// Selects analyzers by field and optionally wraps their components and readers. Use
/// [`impl_analyzer_wrapper!`](crate::impl_analyzer_wrapper) inside the concrete [`Analyzer`]
/// implementation to share the component, reader and attribute logic.
///
/// For one delegate, the wrapper can adopt its reuse policy. When selecting different analyzers
/// by field, cache components per field. For pure delegation with shared streams, see
/// [`DelegatingAnalyzerWrapper`](super::delegating_analyzer_wrapper::DelegatingAnalyzerWrapper).
pub trait AnalyzerWrapper: Analyzer {
  /// The analyzer selected for a field.
  type Wrapped: Analyzer + ?Sized;

  /// Returns the analyzer selected for this field.
  fn get_wrapped_analyzer(&self, field_name: &str) -> &Self::Wrapped;

  /// Adds filters to a fresh component chain before caching. The default keeps the chain
  /// unchanged.
  fn wrap_components(
    &self,
    _field_name: &str,
    components: TokenStreamComponents,
  ) -> Result<TokenStreamComponents> {
    Ok(components)
  }

  /// Adds filters after the wrapped analyzer’s normalization filters. The default returns the
  /// input unchanged.
  fn wrap_token_stream_for_normalization(
    &self,
    _field_name: &str,
    input: NormalizeTokenStream,
  ) -> Result<NormalizeTokenStream> {
    Ok(input)
  }

  /// Optionally adds character filters before the wrapped analyzer initializes its reader. The
  /// default passes the reader through.
  fn wrap_reader(&self, _field_name: &str, reader: ReaderEnum) -> ReaderEnum {
    reader
  }

  /// Optionally adds character filters before the wrapped analyzer initializes its normalization
  /// reader. The default passes the reader through.
  fn wrap_reader_for_normalization(&self, _field_name: &str, reader: ReaderEnum) -> ReaderEnum {
    reader
  }
}

/// Supplies the shared methods in a wrapper's own `impl Analyzer`.
/// The default form also delegates both gaps. Use `impl_analyzer_wrapper!(custom_gaps)`
/// to define `get_position_increment_gap` and `get_offset_gap` directly.
/// Bring `Analyzer` and `AnalyzerWrapper` into scope at the call site.
#[macro_export]
macro_rules! impl_analyzer_wrapper {
  () => {
    $crate::impl_analyzer_wrapper!(custom_gaps);

    fn get_position_increment_gap(&self, field_name: &str) -> i32 {
      self
        .get_wrapped_analyzer(field_name)
        .get_position_increment_gap(field_name)
    }

    fn get_offset_gap(&self, field_name: &str) -> i32 {
      self
        .get_wrapped_analyzer(field_name)
        .get_offset_gap(field_name)
    }
  };
  (custom_gaps) => {
    fn create_components(
      &self,
      field_name: &str,
    ) -> $crate::core::util::error::lucene_error::Result<
      $crate::core::analysis::analyzer::TokenStreamComponents,
    > {
      self.wrap_components(
        field_name,
        self
          .get_wrapped_analyzer(field_name)
          .create_components(field_name)?,
      )
    }

    fn normalize_from_ts(
      &self,
      field_name: &str,
      input: $crate::core::analysis::token_stream::NormalizeTokenStream,
    ) -> $crate::core::util::error::lucene_error::Result<
      $crate::core::analysis::token_stream::NormalizeTokenStream,
    > {
      self.wrap_token_stream_for_normalization(
        field_name,
        self
          .get_wrapped_analyzer(field_name)
          .normalize_from_ts(field_name, input)?,
      )
    }

    fn init_reader(
      &self,
      field_name: &str,
      reader: $crate::core::analysis::reader::ReaderEnum,
    ) -> $crate::core::analysis::reader::ReaderEnum {
      self
        .get_wrapped_analyzer(field_name)
        .init_reader(field_name, self.wrap_reader(field_name, reader))
    }

    fn init_reader_for_normalization(
      &self,
      field_name: &str,
      reader: $crate::core::analysis::reader::ReaderEnum,
    ) -> $crate::core::analysis::reader::ReaderEnum {
      self
        .get_wrapped_analyzer(field_name)
        .init_reader_for_normalization(
          field_name,
          self.wrap_reader_for_normalization(field_name, reader),
        )
    }

    fn attribute_factory(
      &self,
      field_name: &str,
    ) -> $crate::core::util::attribute_source::Attributes {
      self
        .get_wrapped_analyzer(field_name)
        .attribute_factory(field_name)
    }
  };
}
