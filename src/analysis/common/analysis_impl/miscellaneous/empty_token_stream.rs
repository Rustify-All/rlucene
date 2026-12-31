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
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

/// An empty stream that does not require a term attribute.
pub struct EmptyTokenStream {
  attributes: Attributes,
}

impl EmptyTokenStream {
  pub fn new() -> Self {
    Self {
      attributes: Attributes::new(),
    }
  }
}

impl Default for EmptyTokenStream {
  fn default() -> Self {
    Self::new()
  }
}

impl TokenStream for EmptyTokenStream {
  type Attrs = Attributes;
  fn increment_token(&mut self) -> Result<bool> {
    Ok(false)
  }
  fn end(&mut self) -> Result<()> {
    self.default_end()
  }
  fn get_attribute_source(&self) -> &Attributes {
    &self.attributes
  }
  fn get_attribute_source_mut(&mut self) -> &mut Attributes {
    &mut self.attributes
  }
}

impl Closeable for EmptyTokenStream {}
