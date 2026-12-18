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
use std::sync::Arc;

/// Base for value sources that retrieve values for a single field from DocValues.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct FieldCacheSource {
  field: Arc<str>,
}

impl FieldCacheSource {
  pub fn new<F: Into<Arc<str>>>(field: F) -> Self {
    Self {
      field: field.into(),
    }
  }

  pub fn get_field(&self) -> &str {
    &self.field
  }

  pub fn description(&self) -> String {
    self.field.to_string()
  }
}
