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
use std::collections::{HashMap, HashSet};
use std::fmt::{Display, Formatter};
use std::sync::Arc;

use parking_lot::Mutex;

use crate::core::codecs::CodecUtil;
use crate::core::codecs::compound_directory::CompoundDirectory;
use crate::core::codecs::lucene90::lucene90_compound_format::Lucene90CompoundFormat;
use crate::core::index::IndexFileNames;
use crate::core::index::index_reader::Identity;
use crate::core::index::segment_info::SegmentInfo;
use crate::core::store::directory::Directory;
use crate::core::store::dummy::dummy_index_output::DummyIndexOutput;
use crate::core::store::dummy::dummy_lock::DummyLock;
use crate::core::store::{IO_CONTEXT_DEFAULT, IOContext, IndexInput, ReadAdvice};
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::{HasIdentity, IOUtils, StringHelper, TryIntoInt};

/// Offset/Length for a slice inside of a compound file
pub struct FileEntry {
  pub offset: usize,
  pub length: usize,
}
/// Provides access to a compound stream. This struct implements a directory but
/// is limited to read-only operations. Any directory methods that attempt to
/// modify data will return an error.
///
/// # Note
/// This API is experimental and may change in future versions.
pub struct Lucene90CompoundReader<I>
where
  I: IndexInput,
{
  segment_name: Arc<str>,
  entries: HashMap<String, FileEntry>,
  handle: Mutex<I>,

  dir_fmt: String,
  id: Identity,
}
impl<I> Lucene90CompoundReader<I>
where
  I: IndexInput,
{
  /// Opens a read-only directory over the compound file and its entries for `si`.
  pub fn new<D>(directory: &D, si: &SegmentInfo<D>) -> Result<Self>
  where
    D: Directory<IndexInput = I>,
  {
    let segment_name = &si.name;
    let (version, entries) = IndexFileNames::with_segment_file_name(
      segment_name,
      "",
      Lucene90CompoundFormat::ENTRIES_EXTENSION,
      |name| Self::read_entries(si.get_id(), directory, name),
    )?;

    let mut handle = IndexFileNames::with_segment_file_name(
      segment_name,
      "",
      Lucene90CompoundFormat::DATA_EXTENSION,
      |name| {
        directory.open_input(
          name,
          &IO_CONTEXT_DEFAULT
            .as_ref()
            .map_err(Clone::clone)?
            .with_read_advice_self(ReadAdvice::Normal)?,
        )
      },
    )?;

    // Because there can be padding between files, the largest end offset gives the start of the
    // footer.
    let expected_length = entries
      .values()
      .map(|e| e.offset + e.length)
      .max()
      .unwrap_or_else(|| CodecUtil::index_header_length(Lucene90CompoundFormat::DATA_CODEC, ""))
      + CodecUtil::footer_length();

    let mut success = false;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
      CodecUtil::check_index_header(
        &mut handle,
        Lucene90CompoundFormat::DATA_CODEC,
        version,
        version,
        si.get_id(),
        "",
      )?;
      // NOTE: data file is too costly to verify checksum against all the
      // bytes on open, but for now we at least verify proper
      // structure of the checksum footer: which looks
      // for FOOTER_MAGIC + algorithmID. This is cheap and can detect some
      // forms of corruption such as file truncation.
      let _ = CodecUtil::retrieve_checksum(&mut handle)?;
      // We also validate length, because e.g. if you strip 16 bytes off the
      // .cfs we otherwise would not detect it:
      let length = IndexInput::length(&handle)?;
      if length != expected_length {
        return Err(LuceneError::corrupt_index(format!(
          "length should be {expected_length} bytes, but is {length} instead (resource={handle})"
        )));
      }
      success = true;
      Ok(())
    }));
    if !success {
      IOUtils::close_while_handling_exception(&handle);
    }
    unwrap_caught_result!(result)?;
    let dir_fmt = directory.to_string();
    Ok(Self {
      segment_name: Arc::clone(segment_name),
      entries,
      handle: Mutex::new(handle),
      dir_fmt,
      id: Identity::new(),
    })
  }
  /// Helper method that reads CFS entries from an input stream.
  fn read_entries<D>(
    segment_id: &[u8; StringHelper::ID_LENGTH],
    directory: &D,
    entries_file_name: &str,
  ) -> Result<(i32, HashMap<String, FileEntry>)>
  where
    D: Directory,
  {
    let mut entries_stream = directory.open_checksum_input(entries_file_name)?;
    let mut version = -1;
    let mut mapping = None;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
      let prior_result =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
          version = CodecUtil::check_index_header(
            &mut entries_stream,
            Lucene90CompoundFormat::ENTRY_CODEC,
            Lucene90CompoundFormat::VERSION_START,
            Lucene90CompoundFormat::VERSION_CURRENT,
            segment_id,
            "",
          )?;
          mapping = Some(Self::read_mapping(&mut entries_stream)?);
          Ok(())
        }));
      let prior_result = match prior_result {
        Ok(Ok(())) => None,
        prior_result => Some(prior_result),
      };
      CodecUtil::check_footer_with_error(&mut entries_stream, prior_result)
    }));
    let close_result =
      std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| entries_stream.close()));
    IOUtils::use_or_suppress_caught_result(result, close_result)?;
    let mapping = mapping.ok_or_else(|| {
      LuceneError::illegal_state("compound entries are missing after successful construction")
    })?;
    Ok((version, mapping))
  }
  fn read_mapping<II>(entries_stream: &mut II) -> Result<HashMap<String, FileEntry>>
  where
    II: IndexInput,
  {
    let num_entries = entries_stream.read_vint()?;
    let mut mapping = HashMap::with_capacity(num_entries as usize);
    for _ in 0..num_entries {
      let id = entries_stream.read_string()?.into_owned();
      let entry = match mapping.entry(id) {
        std::collections::hash_map::Entry::Vacant(entry) => entry,
        std::collections::hash_map::Entry::Occupied(entry) => {
          return Err(LuceneError::corrupt_index(format!(
            "Duplicate cfs entry id={} in CFS (resource={entries_stream})",
            entry.key()
          )));
        },
      };
      let offset = entries_stream.read_long()?.try_convert()?;
      let length = entries_stream.read_long()?.try_convert()?;
      entry.insert(FileEntry { offset, length });
    }
    Ok(mapping)
  }
}

impl<I> HasIdentity for Lucene90CompoundReader<I>
where
  I: IndexInput,
{
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl<I> Directory for Lucene90CompoundReader<I>
where
  I: IndexInput<IndexInput = I> + Send + Sync,
  I::RandomAccessSlice: Send + Sync,
{
  /// Returns an array of strings, one for each file in the directory.
  fn list_all(&self) -> Result<Vec<String>> {
    // TODO: Consider storing complete file names when reading the entries to avoid rebuilding
    // them on every listing.
    Ok(
      self
        .entries
        .keys()
        .map(|entry| {
          // Entry keys omit the segment name. Restore it for the directory listing.
          let mut name = String::with_capacity(self.segment_name.len() + entry.len());
          name.push_str(&self.segment_name);
          name.push_str(entry);
          name
        })
        .collect(),
    )
  }

  /// Deleting an entry in a read-only compound file is unsupported.
  fn delete_file(&self, _name: &str) -> Result<()> {
    Err(LuceneError::unsupported_operation("delete_file"))
  }

  /// Returns the length of a file in the directory.
  fn file_length(&self, name: &str) -> Result<usize> {
    let stripped_name = IndexFileNames::strip_segment_name(name);
    let entry = self
      .entries
      .get(stripped_name)
      .ok_or_else(|| LuceneError::not_such_file(format!("{name} not found")))?;
    Ok(entry.length)
  }

  /// Creating an output in a compound reader is unsupported.
  fn create_output(&self, _name: &str, _context: &IOContext) -> Result<Self::IndexOutput> {
    Err(LuceneError::unsupported_operation("create_output"))
  }

  type IndexOutput = DummyIndexOutput;
  /// A compound reader cannot create temporary files.
  fn create_temp_output(
    &self,
    _prefix: &str,
    _suffix: &str,
    _context: &IOContext,
  ) -> Result<Self::IndexOutput> {
    Err(LuceneError::unsupported_operation("create_temp_output"))
  }

  /// A compound reader has no writable files to synchronize.
  fn sync(&self, _names: &[String]) -> Result<()> {
    Err(LuceneError::unsupported_operation("sync"))
  }

  /// There is no pending metadata in a read-only compound file.
  fn sync_metadata(&self) -> Result<()> {
    Ok(())
  }

  /// Renaming an entry in a read-only compound file is unsupported.
  fn rename(&self, _source: &str, _dest: &str) -> Result<()> {
    Err(LuceneError::unsupported_operation("rename"))
  }

  type IndexInput = I;

  fn open_input(&self, name: &str, context: &IOContext) -> Result<Self::IndexInput> {
    let id = IndexFileNames::strip_segment_name(name);
    let entry = match self.entries.get(id) {
      Some(entry) => entry,
      None => {
        let dat_file_name = IndexFileNames::segment_file_name(
          &self.segment_name,
          "",
          Lucene90CompoundFormat::DATA_EXTENSION,
        );
        return Err(LuceneError::not_such_file(format!(
          "No sub-file with id {} found in compound file \"{}\" (fileName={} files: {:?})",
          id,
          dat_file_name,
          name,
          self.entries.keys()
        )));
      },
    };
    let input = self.handle.lock().slice_with_read_advice(
      name,
      entry.offset,
      entry.length,
      context.get_read_advice(),
    )?;
    Ok(input)
  }

  type Lock = DummyLock;

  /// A compound reader cannot acquire file locks.
  fn obtain_lock(&self, _name: &str) -> Result<Self::Lock> {
    Err(LuceneError::unsupported_operation("obtain_lock"))
  }

  /// Returns an empty set because the directory cannot delete files.
  fn get_pending_deletions(&self) -> Result<HashSet<String>> {
    Ok(HashSet::new())
  }
}
impl<I> Display for Lucene90CompoundReader<I>
where
  I: IndexInput,
{
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "CompoundFileDirectory(segment=\"{}\" in dir={})",
      self.segment_name, self.dir_fmt
    )
  }
}

impl<I> CloseableRef for Lucene90CompoundReader<I>
where
  I: IndexInput,
{
  fn close(&self) -> Result<()> {
    self.handle.lock().close()
  }
}

impl<I> CompoundDirectory for Lucene90CompoundReader<I>
where
  I: IndexInput<IndexInput = I> + Send + Sync,
  I::RandomAccessSlice: Send + Sync,
{
  fn check_integrity(&self) -> Result<()> {
    CodecUtil::checksum_entire_file(&*self.handle.lock())?;
    Ok(())
  }
}
