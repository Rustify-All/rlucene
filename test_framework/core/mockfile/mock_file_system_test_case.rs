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

#[allow(dead_code)] // for quick search
struct MockFileSystemTestCase;

// Equal paths must retain matching hashes through the wrapper.
#[test]
#[ignore = "Java-only: Rust paths do not use Java NIO FileSystemProvider wrappers"]
fn test_hash_code_equals() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// Converting a path to a URI must preserve the original address.
#[test]
#[ignore = "Java-only: Rust paths do not use Java NIO FileSystemProvider wrappers"]
fn test_uri() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

#[test]
#[ignore = "Java-only: Rust paths do not use Java NIO FileSystemProvider wrappers"]
fn test_uriumlaute() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

#[test]
#[ignore = "Java-only: Rust paths do not use Java NIO FileSystemProvider wrappers"]
fn test_urichinese() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// A directory listing must respect the supplied entry filter.
#[test]
#[ignore = "Java-only: Rust has no Java NIO DirectoryStream wrapper"]
fn test_directory_stream_filtered() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// A directory listing must include only entries matching the glob.
#[test]
#[ignore = "Java-only: Rust has no Java NIO DirectoryStream glob wrapper"]
fn test_directory_stream_glob_filtered() -> Result<()> {
  test_not_required_in_rust_lucene!();
}
