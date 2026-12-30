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
#[cfg(any(test, debug_assertions))]
use crate::core::util::error::lucene_error::LuceneError;
#[cfg(any(test, debug_assertions))]
use crate::core::util::error::lucene_error::Result;
#[cfg(any(test, debug_assertions))]
use std::collections::HashSet;

/// Base trait for attributes. The default name lookup reports that it is
/// unimplemented. Implementations that supply names return a borrowed set.
pub trait Attribute {
  #[cfg(any(test, debug_assertions))]
  fn get_attribute_name(&self) -> Result<&HashSet<String>> {
    Err(LuceneError::need_implemented(""))
  }
}
