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

// Lucene provider tests for suppressing physical syncs.
#[allow(dead_code)]
struct TestDisableFsyncFS;
// Extra files and directories created by the mock provider.
#[allow(dead_code)]
struct TestExtrasFS;
// Limits on the number of simultaneously open handles.
#[allow(dead_code)]
struct TestHandleLimitFS;
// Bookkeeping on opening and closing file handles.
#[allow(dead_code)]
struct TestHandleTrackingFS;
// Detection of unclosed streams and channels.
#[allow(dead_code)]
struct TestLeakFS;
// Randomized order of directory entries.
#[allow(dead_code)]
struct TestShuffleFS;
// Logging of filesystem operations without changing their results.
#[allow(dead_code)]
struct TestVerboseFS;
// Simulated interference from a virus scanner.
#[allow(dead_code)]
struct TestVirusCheckingFS;
// Restrictions on deleting or moving open files on Windows.
#[allow(dead_code)]
struct TestWindowsFS;

// Suppressing the physical sync must leave the rest of the operation intact.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_fsync_works() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// Exercise creation of an extra file in a new directory.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_extra_file() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// Exercise creation of an extra subdirectory.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_extra_directory() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// With extras disabled, directory creation should have no side effects.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_no_extras() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// After reaching the open-handle limit, the next open must fail.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_too_many_open_files() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// Release the underlying handle even when the close callback fails.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_on_close_throws_exception() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// Release the underlying handle even when the open callback fails.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_on_open_throws_exception() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// Detect a leaked input stream.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_leak_input_stream() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// Detect a leaked output stream.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_leak_output_stream() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// Detect a leaked synchronous file channel.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_leak_file_channel() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// Detect a leaked asynchronous file channel.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_leak_async_file_channel() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// Detect a leaked byte channel.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_leak_byte_channel() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// A shuffled listing must preserve all directory entries.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_shuffle_works() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// Check that the provider actually changes the listing order.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_actually_shuffles() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// With a fixed seed, shuffling must be reproducible even when the
// underlying order was randomized using different seeds.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_consistent_order() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// Identical file names in different directories must yield the same order.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_file_name_only() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// Check logging of creation, deletion, conditional deletion, copy, move
// and each way of opening a file for output.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_create_directory() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// Log deletion and propagate the error if the file is already gone.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_delete() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// Log conditional deletion. Repeating it must succeed even when the file is gone.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_delete_if_exists() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// Log the copy and preserve the error for a missing source.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_copy() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// Log the move and preserve the error for a missing source.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_move() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// Check logging and error propagation when opening an output stream.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_new_output_stream() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// Check the same behavior for a synchronous file channel.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_file_channel() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// Check logging and failed opens for an asynchronous file channel.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_async_file_channel() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// Check logging and failed opens for a byte channel.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_byte_channel() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// Logging must preserve the original file-not-found error.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_verbose_fs_no_such_file_exception() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// Simulated virus scanning may keep a file open and temporarily prevent deletion.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_delete_sometimes_fails() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// An open input stream must prevent deletion under Windows semantics.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_delete_open_file() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// Conditional deletion must also fail while an input stream remains open.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_delete_if_exists_open_file() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

// An open input stream must prevent renaming under Windows semantics.
#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_rename_open_file() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_open_delete_concurrently() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

#[test]
#[ignore = "Java-only: Rust does not use Java NIO FileSystemProvider wrappers"]
fn test_file_name() -> Result<()> {
  test_not_required_in_rust_lucene!();
}
