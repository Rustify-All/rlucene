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
use crc32fast::Hasher;
use oxiarc_archive::zip::{ZipStreamEntry, ZipStreamReader};
use std::io::{self, Read};

/// oxiarc checks data descriptors but does not verify CRCs stored in local headers.
pub(crate) struct ZipEntryReader<'a, R: Read> {
  entry: ZipStreamEntry<'a, R>,
  crc: Hasher,
}

impl<'a, R: Read> ZipEntryReader<'a, R> {
  pub(crate) fn next(zip: &'a mut ZipStreamReader<R>) -> io::Result<Option<Self>> {
    let entry = zip.next_entry().map_err(io::Error::other)?;
    Ok(entry.map(|entry| Self {
      entry,
      crc: Hasher::new(),
    }))
  }

  pub(crate) fn name(&self) -> &str {
    &self.entry.meta.name
  }

  /// Finish checking a skipped entry before advancing to the next local header.
  pub(crate) fn finish(mut self) -> io::Result<()> {
    let mut buf = [0; 8192];
    while self.read(&mut buf)? != 0 {}
    Ok(())
  }
}

impl<R: Read> Read for ZipEntryReader<'_, R> {
  fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
    if buf.is_empty() {
      return Ok(0);
    }
    let n = self.entry.read(buf)?;
    self.crc.update(&buf[..n]);
    let size = self.crc.total_len();
    let meta = &self.entry.meta;
    // Verify the last block before exposing it to the parser.
    if (n == 0 || size >= meta.uncompressed_size)
      && (size != meta.uncompressed_size || self.crc.clone().finalize() != meta.crc32)
    {
      return Err(io::Error::new(
        io::ErrorKind::InvalidData,
        format!("Invalid ZIP entry size or CRC: {}", meta.name),
      ));
    }
    Ok(n)
  }
}
