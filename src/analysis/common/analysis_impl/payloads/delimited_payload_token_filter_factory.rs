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
use super::delimited_payload_token_filter::{DEFAULT_DELIMITER, DelimitedPayloadTokenFilter};
use super::float_encoder::FloatEncoder;
use super::identity_encoder::IdentityEncoder;
use super::integer_encoder::IntegerEncoder;
use super::payload_encoder::PayloadEncoder;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashMap;

/// Creates a [`DelimitedPayloadTokenFilter`] with an encoder selected before tokenization. For
/// example, `encoder=integer` turns the suffix of `item|42` into a four-byte signed integer.
///
/// Use [`Self::with_factory`] to dispatch to a built-in encoder or [`Self::inform`] to supply a
/// custom encoder. Each stream gets its own clone of the selected encoder.
#[derive(Debug)]
pub struct DelimitedPayloadTokenFilterFactory<E = ()> {
  /// Original configuration and compatibility version.
  pub base: AbstractAnalysisFactory,
  encoder_class: String,
  delimiter: char,
  encoder: E,
}
impl DelimitedPayloadTokenFilterFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "delimitedPayload";
  /// Name of the required encoder setting.
  pub const ENCODER_ATTR: &'static str = "encoder";
  /// Name of the optional single-character separator setting.
  pub const DELIMITER_ATTR: &'static str = "delimiter";

  /// Requires `encoder` and reads an optional `delimiter`, defaulting to `|`. Encoder resolution
  /// is deferred until a constructor is selected.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let encoder_class = AbstractAnalysisFactory::require(args, Self::ENCODER_ATTR)?;
    let delimiter =
      AbstractAnalysisFactory::get_char(args, Self::DELIMITER_ATTR, DEFAULT_DELIMITER)?;
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self {
      base,
      encoder_class,
      delimiter,
      encoder: (),
    })
  }
  /// The no-argument entry point returns an error. Use `new` with an argument map.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }

  /// Passes the configured name to `load` and returns a factory holding the resulting concrete
  /// encoder.
  pub fn inform<E: PayloadEncoder, F: FnOnce(&str) -> Result<E>>(
    self,
    load: F,
  ) -> Result<DelimitedPayloadTokenFilterFactory<E>> {
    let encoder = load(&self.encoder_class)?;
    Ok(DelimitedPayloadTokenFilterFactory {
      base: self.base,
      encoder_class: self.encoder_class,
      delimiter: self.delimiter,
      encoder,
    })
  }

  /// Calls the matching callback for `float`, `integer` or `identity`. All three callbacks return
  /// the same result type. Other encoder names produce an error.
  pub fn with_factory<R, F, I, S>(
    args: &mut HashMap<String, String>,
    float: F,
    integer: I,
    identity: S,
  ) -> Result<R>
  where
    F: FnOnce(DelimitedPayloadTokenFilterFactory<FloatEncoder>) -> Result<R>,
    I: FnOnce(DelimitedPayloadTokenFilterFactory<IntegerEncoder>) -> Result<R>,
    S: FnOnce(DelimitedPayloadTokenFilterFactory<IdentityEncoder>) -> Result<R>,
  {
    let factory = Self::new(args)?;
    if factory.encoder_class == "float" {
      float(factory.inform(|_| Ok(FloatEncoder))?)
    } else if factory.encoder_class == "integer" {
      integer(factory.inform(|_| Ok(IntegerEncoder))?)
    } else if factory.encoder_class == "identity" {
      identity(factory.inform(|_| Ok(IdentityEncoder::new()))?)
    } else {
      Err(LuceneError::illegal_argument(format!(
        "Unknown payload encoder: {}",
        factory.encoder_class
      )))
    }
  }
  // A typed constructor must agree with the encoder selected in the arguments.
  fn new_builtin<E: PayloadEncoder>(
    args: &mut HashMap<String, String>,
    name: &str,
    encoder: E,
  ) -> Result<DelimitedPayloadTokenFilterFactory<E>> {
    Self::new(args)?.inform(|configured| {
      if configured != name {
        return Err(LuceneError::illegal_argument(format!(
          "expected encoder={name}"
        )));
      }
      Ok(encoder)
    })
  }

  /// Requires `encoder=float` and encodes the suffix as a big-endian `f32`.
  pub fn new_float(
    args: &mut HashMap<String, String>,
  ) -> Result<DelimitedPayloadTokenFilterFactory<FloatEncoder>> {
    Self::new_builtin(args, "float", FloatEncoder)
  }
  /// Requires `encoder=integer` and encodes the suffix as a big-endian `i32`.
  pub fn new_integer(
    args: &mut HashMap<String, String>,
  ) -> Result<DelimitedPayloadTokenFilterFactory<IntegerEncoder>> {
    Self::new_builtin(args, "integer", IntegerEncoder)
  }
  /// Requires `encoder=identity` and copies the UTF-8 spelling of the suffix.
  pub fn new_identity(
    args: &mut HashMap<String, String>,
  ) -> Result<DelimitedPayloadTokenFilterFactory<IdentityEncoder>> {
    Self::new_builtin(args, "identity", IdentityEncoder::new())
  }
}
impl<E: PayloadEncoder + Clone> TokenFilterFactory for DelimitedPayloadTokenFilterFactory<E> {
  type Stream<T: TokenStream> = DelimitedPayloadTokenFilter<T, E>;
  type Normalized<T: TokenStream> = T;
  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    DelimitedPayloadTokenFilter::new(input, self.delimiter, self.encoder.clone())
  }
  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}
