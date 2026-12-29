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
use crate::core::store::IO_CONTEXT_DEFAULT;
use crate::test_framework::core::util::lucene_test_case::new_directory_shared;
use std::collections::HashMap;

use rand::Rng;
use rand::RngExt;

use crate::core::codecs::live_docs_format::LiveDocsFormat;
use crate::core::codecs::{Codec, Codecs, codec};
use crate::core::index::index_reader::Identity;
use crate::core::index::index_writer::MAX_DOCS;
use crate::core::index::segment_commit_info::SegmentCommitInfo;
use crate::core::index::segment_info::SegmentInfo;
use crate::core::store::IOContext;
use crate::core::util::bit_set::BitSet;
use crate::core::util::bits::Bits;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::fixed_bit_set::FixedBitSet;
use crate::core::util::{HasIdentity, LATEST, StringHelper};
use crate::test_framework::core::util::test_util::TestUtil;

/// Shared checks for a codec’s live documents format.
pub trait BaseLiveDocsFormatTestCase {
  /// Returns the codec under test.
  fn get_codec(&self) -> Result<Codecs> {
    Ok(codec::get_default())
  }

  fn test_dense_live_docs<R>(&self, random: &mut R) -> Result<()>
  where
    R: Rng + ?Sized,
  {
    let max_doc = TestUtil::next_usize(random, 3, 1000);
    self.test_serialization(random, max_doc, max_doc - 1, false)?;
    self.test_serialization(random, max_doc, max_doc - 1, true)?;
    Ok(())
  }
  fn test_empty_live_docs<R>(&self, random: &mut R) -> Result<()>
  where
    R: Rng + ?Sized,
  {
    let max_doc = TestUtil::next_usize(random, 3, 1000);
    self.test_serialization(random, max_doc, 0, false)?;
    self.test_serialization(random, max_doc, 0, true)?;

    Ok(())
  }
  fn test_sparse_live_docs<R>(&self, random: &mut R) -> Result<()>
  where
    R: Rng + ?Sized,
  {
    let max_doc = TestUtil::next_usize(random, 3, 1000);
    self.test_serialization(random, max_doc, 1, false)?;
    self.test_serialization(random, max_doc, 1, true)?;
    Ok(())
  }
  #[cfg_attr(not(feature = "monster"), allow(dead_code))]
  fn test_overflow<R>(&self, random: &mut R) -> Result<()>
  where
    R: Rng + ?Sized,
  {
    let max_doc = MAX_DOCS as usize;
    self.test_serialization(random, max_doc, max_doc - 7, false)?;
    Ok(())
  }

  fn test_serialization<R>(
    &self,
    random: &mut R,
    max_doc: usize,
    num_live_docs: usize,
    fixed_bit_set: bool,
  ) -> Result<()>
  where
    R: Rng + ?Sized,
  {
    // Get the format directly from the test codec without replacing the global default.
    let codec = self.get_codec()?;
    let format = codec.live_docs_format();
    let mut live_docs = FixedBitSet::new(max_doc);
    if num_live_docs > max_doc / 2 {
      live_docs.set_with_range(0, max_doc);
      for _ in 0..(max_doc - num_live_docs) {
        let mut clear_bit;
        loop {
          clear_bit = random.random_range(0..max_doc);
          if live_docs.get(clear_bit)? {
            break;
          }
        }
        live_docs.clear_with_index(clear_bit)?;
      }
    } else {
      for _ in 0..num_live_docs {
        let mut set_bit;
        loop {
          set_bit = random.random_range(0..max_doc);
          if !live_docs.get(set_bit)? {
            break;
          }
        }
        live_docs.set(set_bit)?;
      }
    }
    // Also exercise a live-docs implementation other than FixedBitSet.
    let bits = if fixed_bit_set {
      TestBitsEnum::Fixed(live_docs)
    } else {
      TestBitsEnum::Test(TestBits::new(live_docs))
    };
    let dir = new_directory_shared(random)?;
    let si = SegmentInfo::new(
      dir.clone(),
      Option::from(LATEST.clone()),
      Option::from(LATEST.clone()),
      "foo",
      max_doc as i32,
      rand::random(),
      false,
      Some(codec),
      HashMap::new(),
      StringHelper::random_id(),
      HashMap::new(),
      None,
    )?;
    let io_context = IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?;
    let si1 = si.clone();
    let mut sci =
      SegmentCommitInfo::new(si, 0, 0, 0, -1, -1, Option::from(StringHelper::random_id()));
    format.write_live_docs(
      &bits,
      dir.as_ref(),
      &sci,
      (max_doc - num_live_docs) as i32,
      io_context,
    )?;

    sci = SegmentCommitInfo::new(
      si1,
      (max_doc - num_live_docs) as i32,
      0,
      1,
      -1,
      -1,
      Option::from(StringHelper::random_id()),
    );
    let io_context = IOContext::read_once_io_context()?;
    let dir = dir;
    let bits2 = format.read_live_docs(dir.as_ref(), &sci, &io_context)?;

    assert_eq!(max_doc, bits2.length());
    for i in 0..max_doc {
      assert_eq!(bits.get(i)?, bits2.get(i)?);
    }
    Ok(())
  }
}

pub struct TestBits {
  live_docs: FixedBitSet,
  id: Identity,
}
impl TestBits {
  pub fn new(live_docs: FixedBitSet) -> Self {
    TestBits {
      live_docs,
      id: Identity::new(),
    }
  }
}

impl HasIdentity for TestBits {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Bits for TestBits {
  fn get(&self, index: usize) -> Result<bool> {
    self.live_docs.get(index)
  }

  fn length(&self) -> usize {
    self.live_docs.length()
  }
}

enum TestBitsEnum {
  Test(TestBits),
  Fixed(FixedBitSet),
}

impl HasIdentity for TestBitsEnum {
  fn identity(&self) -> &Identity {
    match self {
      TestBitsEnum::Test(test) => test.identity(),
      TestBitsEnum::Fixed(fixed) => fixed.identity(),
    }
  }
}

impl Bits for TestBitsEnum {
  fn get(&self, index: usize) -> Result<bool> {
    match self {
      TestBitsEnum::Test(test) => test.get(index),
      TestBitsEnum::Fixed(fixed) => fixed.get(index),
    }
  }
  fn length(&self) -> usize {
    match self {
      TestBitsEnum::Test(test) => test.length(),
      TestBitsEnum::Fixed(fixed) => fixed.length(),
    }
  }
}
