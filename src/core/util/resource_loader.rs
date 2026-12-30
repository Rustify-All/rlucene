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
use std::fs::File;
use std::io::Read;
use std::path::Path;

/// Opens named resources for analysis factories.
pub trait ResourceLoader {
  /// The input returned for a single resource.
  type Input: Read;
  /// Opens a fresh stream for `resource`.
  fn open_resource(&self, resource: &str) -> Result<Self::Input>;
}

impl ResourceLoader for Path {
  type Input = File;
  fn open_resource(&self, resource: &str) -> Result<File> {
    Ok(File::open(self.join(resource))?)
  }
}
