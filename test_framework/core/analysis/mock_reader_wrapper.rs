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
use crate::core::analysis::reader::{Reader, StringReader};
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use rand::{RngExt, SeedableRng};
use rand_xoshiro::Xoroshiro128Plus;
use std::io;

const EVIL_EXCEPTION: &str = "fake exception now!";

/// Wraps a string reader and randomizes the size of each nonempty read
/// up to the requested length. The caller can also choose a failure point,
/// for example by drawing a random position before constructing the stream.
#[derive(Clone, Debug)]
pub struct MockReaderWrapper {
  input: StringReader,
  random: Xoroshiro128Plus,
  exc_at_char: Option<usize>,
  read_so_far: usize,
}

impl MockReaderWrapper {
  pub(crate) fn new(seed: u64, input: StringReader) -> Self {
    Self {
      input,
      random: Xoroshiro128Plus::seed_from_u64(seed),
      exc_at_char: None,
      read_so_far: 0,
    }
  }

  /// Limits successful reads to `char_upto` Unicode scalars in total. The
  /// next read fails, even if it would otherwise report end of input. Set
  /// the limit before reading and within the length of the source.
  pub(crate) fn throw_exc_after_char(&mut self, char_upto: usize) {
    // Configure the failure only during initialization, before the first read.
    assert_eq!(self.read_so_far, 0);
    self.exc_at_char = Some(char_upto);
  }
}

impl Reader for MockReaderWrapper {
  fn close(&mut self) -> Result<()> {
    self.input.close()
  }

  fn read_range(&mut self, buf: &mut [char], off: usize, len: usize) -> Result<i32> {
    if self
      .exc_at_char
      .is_some_and(|limit| self.read_so_far >= limit)
    {
      return Err(io::Error::other(EVIL_EXCEPTION).into());
    }

    // Spoon-feed the consumer with short reads.
    let real_len = if len <= 1 {
      len
    } else {
      self.random.random_range(1..=len)
    };
    if let Some(limit) = self.exc_at_char {
      let left = limit - self.read_so_far;
      let count = self.input.read_range(buf, off, real_len.min(left))?;
      assert_ne!(count, -1);
      self.read_so_far += count as usize;
      Ok(count)
    } else {
      self.input.read_range(buf, off, real_len)
    }
  }
}

impl MockReaderWrapper {
  pub(crate) fn is_my_evil_exception(error: &LuceneError) -> bool {
    matches!(
      error.kind(),
      LuceneErrorKind::Io { source, .. } if source.to_string() == EVIL_EXCEPTION
    )
  }
}
