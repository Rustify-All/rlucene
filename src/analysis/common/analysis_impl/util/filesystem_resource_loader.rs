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
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::resource_loader::ResourceLoader;
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

/// Looks in a directory first, delegating only when the file cannot be found. Chain loaders to
/// search several directories. Absolute paths and parent components can resolve outside the base
/// directory.
pub struct FilesystemResourceLoader<'a, L: ?Sized> {
  base_directory: PathBuf,
  delegate: &'a L,
}

impl<'a, L: ResourceLoader + ?Sized> FilesystemResourceLoader<'a, L> {
  /// Resolves relative resources against an existing directory and borrows a fallback loader.
  pub fn new<P: AsRef<Path>>(base_directory: P, delegate: &'a L) -> Result<Self> {
    let base_directory = base_directory.as_ref();
    if !base_directory.is_dir() {
      return Err(LuceneError::illegal_argument(format!(
        "{} is not a directory",
        base_directory.display()
      )));
    }
    Ok(Self {
      base_directory: base_directory.to_path_buf(),
      delegate,
    })
  }
}

impl<'a, L: ResourceLoader + ?Sized> ResourceLoader for FilesystemResourceLoader<'a, L>
where
  L::Input: 'a,
{
  type Input = Box<dyn Read + 'a>;
  fn open_resource(&self, resource: &str) -> Result<Self::Input> {
    match File::open(self.base_directory.join(resource)) {
      Ok(file) => Ok(Box::new(file)),
      Err(e) if e.kind() == ErrorKind::NotFound => {
        Ok(Box::new(self.delegate.open_resource(resource)?))
      },
      Err(e) => Err(e.into()),
    }
  }
}
