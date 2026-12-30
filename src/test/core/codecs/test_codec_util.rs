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
use std::error::Error;
use std::fmt::{Display, Formatter};
use std::sync::atomic::AtomicI64;

use crate::core::codecs::CodecUtil;
use crate::core::store::buffered_checksum_index_input::BufferedChecksumIndexInput;
use crate::core::store::directory::Directory;
use crate::core::store::index_input::IndexInput;
use crate::core::store::{
  ByteBuffersDataOutput, ByteBuffersIndexInput, ByteBuffersIndexOutput, DataInput, DataOutput,
  IndexOutput,
};
use crate::core::util::StringHelper;
use crate::core::util::close::{Closeable, CloseableRef};
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::core::util::io_utils::IOUtils;
use crate::test_framework::core::util::lucene_test_case::{new_directory, random};

#[allow(dead_code)] // for quick search
struct TestCodecUtil;

#[test]
fn test_header_length() -> Result<()> {
  let mut output = ByteBuffersIndexOutput::new(ByteBuffersDataOutput::new(), "temp", "temp");
  CodecUtil::write_header(&mut output, "FooBar", 5)?;
  output.write_string("this is the data")?;
  let input_data = output.delegate_mut()?.get_data_input_owner(false)?;
  output.close()?;

  let mut input = ByteBuffersIndexInput::new(input_data, "temp");
  input.seek(CodecUtil::header_length("FooBar"))?;
  assert_eq!(input.read_string()?, "this is the data");
  input.close()
}

#[test]
fn test_write_too_long_header() -> Result<()> {
  let too_long: String = "a".repeat(128);

  let mut output = ByteBuffersIndexOutput::new(ByteBuffersDataOutput::new(), "temp", "temp");

  let result = CodecUtil::write_header(&mut output, &too_long, 5);
  assert!(matches!(
    result.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  Ok(())
}

#[test]
fn test_write_non_ascii_header() -> Result<()> {
  let non_ascii_header = "\u{1234}".to_string();

  let mut output = ByteBuffersIndexOutput::new(ByteBuffersDataOutput::new(), "temp", "temp");

  let result = CodecUtil::write_header(&mut output, &non_ascii_header, 5);
  assert!(matches!(
    result.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  Ok(())
}

#[test]
fn test_read_header_wrong_magic() -> Result<()> {
  let mut index_output = ByteBuffersIndexOutput::new(ByteBuffersDataOutput::new(), "temp", "temp");
  index_output.write_int(1234)?;
  let input_data = index_output.delegate_mut()?.get_data_input_owner(false)?;
  index_output.close()?;

  let mut input = ByteBuffersIndexInput::new(input_data, "temp");

  let result = CodecUtil::check_header(&mut input, "bogus", 1, 1);
  assert!(matches!(
    result.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::CorruptIndex(_))
  ));
  Ok(())
}

#[test]
fn test_checksum_entire_file() -> Result<()> {
  let mut index_output = ByteBuffersIndexOutput::new(ByteBuffersDataOutput::new(), "temp", "temp");
  CodecUtil::write_header(&mut index_output, "FooBar", 5)?;
  index_output.write_string("this is the data")?;
  CodecUtil::write_footer(&mut index_output)?;
  let input_data = index_output.delegate_mut()?.get_data_input_owner(false)?;
  index_output.close()?;

  let input = ByteBuffersIndexInput::new(input_data, "temp");
  CodecUtil::checksum_entire_file(&input)?;
  input.close()
}
#[test]
fn test_check_footer_valid() -> Result<()> {
  let mut output = ByteBuffersIndexOutput::new(ByteBuffersDataOutput::new(), "temp", "temp");
  CodecUtil::write_header(&mut output, "FooBar", 5)?;
  output.write_string("this is the data")?;
  CodecUtil::write_footer(&mut output)?;
  let input_data = output.delegate_mut()?.get_data_input_owner(false)?;
  output.close()?;

  let mut input = BufferedChecksumIndexInput::new(ByteBuffersIndexInput::new(input_data, "temp"));
  let mine = LuceneError::illegal_argument("fake error");
  let result =
    CodecUtil::check_footer_with_error::<(), _>(&mut input, Some(Ok(Err(mine)))).unwrap_err();
  assert!(matches!(result.kind(), LuceneErrorKind::IllegalArgument(_)));
  assert!(result.to_string().contains("fake error"));
  match result.get_suppressed()? {
    Some(suppressed) => {
      let suppressed_message = suppressed.to_string();
      assert!(suppressed_message.contains("checksum passed"));
    },
    None => unreachable!(""),
  }
  input.close()
}

#[test]
fn test_check_footer_valid_at_footer() -> Result<()> {
  let mut output = ByteBuffersIndexOutput::new(ByteBuffersDataOutput::new(), "temp", "temp");
  CodecUtil::write_header(&mut output, "FooBar", 5)?;
  output.write_string("this is the data")?;
  CodecUtil::write_footer(&mut output)?;
  let input_data = output.delegate_mut()?.get_data_input_owner(false)?;
  output.close()?;

  let mut input = BufferedChecksumIndexInput::new(ByteBuffersIndexInput::new(input_data, "temp"));
  CodecUtil::check_header(&mut input, "FooBar", 5, 5)?;
  let read_data = input.read_string()?;
  assert_eq!(read_data, "this is the data");
  let mine = LuceneError::illegal_argument("fake error");
  let result =
    CodecUtil::check_footer_with_error::<(), _>(&mut input, Some(Ok(Err(mine)))).unwrap_err();
  let err_message = result.to_string();
  assert!(err_message.contains("fake error"));
  match result.get_suppressed()? {
    Some(suppressed) => {
      let suppressed_message = suppressed.to_string();
      assert!(suppressed_message.contains("checksum passed"));
    },
    None => unreachable!(""),
  }
  input.close()
}
#[test]
fn test_check_footer_valid_past_footer() -> Result<()> {
  let mut output = ByteBuffersIndexOutput::new(ByteBuffersDataOutput::new(), "temp", "temp");
  CodecUtil::write_header(&mut output, "FooBar", 5)?;
  output.write_string("this is the data")?;
  CodecUtil::write_footer(&mut output)?;
  let input_data = output.delegate_mut()?.get_data_input_owner(false)?;
  output.close()?;

  let mut input = BufferedChecksumIndexInput::new(ByteBuffersIndexInput::new(input_data, "temp"));

  CodecUtil::check_header(&mut input, "FooBar", 5, 5)?;
  let read_data = input.read_string()?;
  assert_eq!(read_data, "this is the data");

  // Consume the first footer byte so the checksum status is indeterminate
  // when reporting the earlier error.
  input.read_byte()?;

  let mine = LuceneError::illegal_argument("fake error");
  let result =
    CodecUtil::check_footer_with_error::<(), _>(&mut input, Some(Ok(Err(mine)))).unwrap_err();
  let err_message = result.to_string();
  assert!(err_message.contains("checksum status indeterminate"));
  match result.get_suppressed()? {
    Some(suppressed) => {
      let suppressed_message = suppressed.to_string();
      assert!(suppressed_message.contains("fake error"));
    },
    None => unreachable!(""),
  }
  input.close()
}
#[test]
fn test_check_footer_invalid() -> Result<()> {
  let mut output = ByteBuffersIndexOutput::new(ByteBuffersDataOutput::new(), "temp", "temp");
  CodecUtil::write_header(&mut output, "FooBar", 5)?;
  output.write_string("this is the data")?;
  CodecUtil::write_be_int(&mut output, CodecUtil::FOOTER_MAGIC)?;
  CodecUtil::write_be_int(&mut output, 0)?;
  CodecUtil::write_be_long(&mut output, 1234567)?; // Deliberately write a wrong checksum.
  let input_data = output.delegate_mut()?.get_data_input_owner(false)?;
  output.close()?;
  let mut input = BufferedChecksumIndexInput::new(ByteBuffersIndexInput::new(input_data, "temp"));
  CodecUtil::check_header(&mut input, "FooBar", 5, 5)?;
  let read_data = input.read_string()?;
  assert_eq!(read_data, "this is the data");
  let mine = LuceneError::illegal_argument("fake error");
  let result =
    CodecUtil::check_footer_with_error::<(), _>(&mut input, Some(Ok(Err(mine)))).unwrap_err();
  assert!(result.source().is_some());
  let err_message = result.to_string();
  assert!(err_message.contains("checksum failed"));
  match result.get_suppressed()? {
    Some(suppressed) => {
      let suppressed_message = suppressed.to_string();
      assert!(suppressed_message.contains("fake error"));
    },
    None => {
      unreachable!("suppressed is None");
    },
  }
  input.close()
}
#[test]
fn test_segment_header_length() -> Result<()> {
  let mut output = ByteBuffersIndexOutput::new(ByteBuffersDataOutput::new(), "temp", "temp");
  let id = StringHelper::random_id();
  CodecUtil::write_index_header(&mut output, "FooBar", 5, &id, "xyz")?;
  output.write_string("this is the data")?;
  let input_data = output.delegate_mut()?.get_data_input_owner(false)?;
  output.close()?;
  let mut input = ByteBuffersIndexInput::new(input_data, "temp");

  input.seek(CodecUtil::index_header_length("FooBar", "xyz"))?;

  let read_data = input.read_string()?;
  assert_eq!(read_data, "this is the data");

  input.close()
}
#[test]
fn test_write_too_long_suffix() {
  let too_long: String = "a".repeat(256);
  let mut output = ByteBuffersIndexOutput::new(ByteBuffersDataOutput::new(), "temp", "temp");

  let result = CodecUtil::write_index_header(
    &mut output,
    "foobar",
    5,
    &StringHelper::random_id(),
    &too_long,
  );
  assert!(matches!(
    result.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
}
#[test]
fn test_write_very_long_suffix() -> Result<()> {
  let just_long_enough: String = "a".repeat(255);

  let id = StringHelper::random_id();
  let mut output = ByteBuffersIndexOutput::new(ByteBuffersDataOutput::new(), "temp", "temp");
  CodecUtil::write_index_header(&mut output, "foobar", 5, &id, &just_long_enough)?;
  let input_data = output.delegate_mut()?.get_data_input_owner(false)?;
  output.close()?;

  let mut input = ByteBuffersIndexInput::new(input_data, "temp");
  CodecUtil::check_index_header(&mut input, "foobar", 5, 5, &id, &just_long_enough)?;

  assert_eq!(input.get_file_pointer()?, input.length()?);
  assert_eq!(
    input.get_file_pointer()?,
    CodecUtil::index_header_length("foobar", &just_long_enough)
  );

  input.close()
}
#[test]
fn test_write_non_ascii_suffix() {
  let mut output = ByteBuffersIndexOutput::new(ByteBuffersDataOutput::new(), "temp", "temp");

  let non_ascii_suffix = "\u{1234}";

  let result = CodecUtil::write_index_header(
    &mut output,
    "foobar",
    5,
    &StringHelper::random_id(),
    non_ascii_suffix,
  );
  assert!(matches!(
    result.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
}
#[test]
fn test_read_bogus_crc() -> Result<()> {
  let mut output = ByteBuffersIndexOutput::new(ByteBuffersDataOutput::new(), "temp", "temp");

  CodecUtil::write_be_long(&mut output, -1_i64)?; // Below the unsigned CRC range.
  CodecUtil::write_be_long(&mut output, 1_i64 << 32)?; // One past the largest CRC.
  CodecUtil::write_be_long(&mut output, -(1_i64 << 32))?; // Negative despite zero low bits.
  CodecUtil::write_be_long(&mut output, (1_i64 << 32) - 1)?; // Largest valid CRC.
  let input_data = output.delegate_mut()?.get_data_input_owner(false)?;
  output.close()?;

  let mut input = BufferedChecksumIndexInput::new(ByteBuffersIndexInput::new(input_data, "temp"));

  // Each of the first three values lies outside the unsigned 32-bit checksum range.
  for _ in 0..3 {
    let result = CodecUtil::read_crc(&mut input);
    assert!(matches!(
      result.as_ref().map_err(LuceneError::kind),
      Err(LuceneErrorKind::CorruptIndex(_))
    ));
  }

  // The fourth value is the largest valid checksum.
  let result = CodecUtil::read_crc(&mut input);
  assert!(result.is_ok());

  Ok(())
}

#[test]
fn test_write_bogus_crc() -> Result<()> {
  let output = ByteBuffersIndexOutput::new(ByteBuffersDataOutput::new(), "temp", "temp");
  let fake_checksum = AtomicI64::new(0);
  // Control the checksum returned by the output independently of the bytes written.
  let mut fake_output = FakeOutput::new(output, &fake_checksum);

  fake_checksum.store(-1, std::sync::atomic::Ordering::SeqCst); // Below the unsigned CRC range.
  let result = CodecUtil::write_crc(&mut fake_output);
  assert!(result.is_err());
  assert!(matches!(
    result,
    Err(error) if error.is_illegal_state_error()
  ));

  fake_checksum.store(1 << 32, std::sync::atomic::Ordering::SeqCst); // One past the largest CRC.
  let result = CodecUtil::write_crc(&mut fake_output);
  assert!(result.is_err());
  assert!(matches!(
    result,
    Err(error) if error.is_illegal_state_error()
  ));

  fake_checksum.store(-(1 << 32), std::sync::atomic::Ordering::SeqCst); // Negative, low bits zero.
  let result = CodecUtil::write_crc(&mut fake_output);
  assert!(result.is_err());
  assert!(matches!(
    result,
    Err(error) if error.is_illegal_state_error()
  ));

  fake_checksum.store((1 << 32) - 1, std::sync::atomic::Ordering::SeqCst); // Largest valid CRC.
  let result = CodecUtil::write_crc(&mut fake_output);
  assert!(result.is_ok());

  Ok(())
}
#[test]
fn test_truncated_file_throws_corrupt_index_exception() -> Result<()> {
  let mut output = ByteBuffersIndexOutput::new(ByteBuffersDataOutput::new(), "temp", "temp");
  let input_data = output.delegate_mut()?.get_data_input_owner(false)?;
  output.close()?;

  let mut input = ByteBuffersIndexInput::new(input_data, "temp");

  let result = CodecUtil::checksum_entire_file(&input);
  assert!(matches!(
    result.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::CorruptIndex(_))
  ));
  assert!(
    result.unwrap_err().to_string().contains(
      "misplaced codec footer (file truncated?): length=0 but footerLength==16 (resource"
    )
  );

  let result = CodecUtil::retrieve_checksum(&mut input);
  assert!(matches!(
    result.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::CorruptIndex(_))
  ));
  assert!(
    result.unwrap_err().to_string().contains(
      "misplaced codec footer (file truncated?): length=0 but footerLength==16 (resource"
    )
  );

  Ok(())
}

#[test]
fn test_retrieve_checksum() -> Result<()> {
  let mut random = random();
  let dir = new_directory(&mut random)?;
  {
    let mut out = dir.create_output("foo", IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?)?;
    let result = (|| -> Result<()> {
      out.write_byte(42)?;
      CodecUtil::write_footer(&mut out)
    })();
    IOUtils::use_or_suppress_result(result, out.close())?;
  }
  {
    let mut input = dir.open_input("foo", IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?)?;
    let result = (|| -> Result<()> {
      let length = input.length()?;
      CodecUtil::retrieve_checksum_with_expected(&mut input, length)?; // The exact length must succeed.

      // An expected length one byte short makes the file appear too long.
      let error = CodecUtil::retrieve_checksum_with_expected(&mut input, length - 1)
        .expect_err("expected file-too-long corruption");
      assert!(error.to_string().contains("too long"));
      assert!(error.get_suppressed()?.is_none());

      // An expected length one byte too large makes the file appear truncated.
      let error = CodecUtil::retrieve_checksum_with_expected(&mut input, length + 1)
        .expect_err("expected truncated-file corruption");
      assert!(error.to_string().contains("truncated"));
      assert!(error.get_suppressed()?.is_none());
      Ok(())
    })();
    IOUtils::use_or_suppress_result(result, input.close())?;
  }

  {
    let mut out = dir.create_output("bar", IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?)?;
    let result = (|| -> Result<()> {
      for i in 0..=CodecUtil::footer_length() {
        out.write_byte(i as u8)?;
      }
      Ok(())
    })();
    IOUtils::use_or_suppress_result(result, out.close())?;
  }
  {
    let mut input = dir.open_input("bar", IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?)?;
    let result = (|| -> Result<()> {
      let length = input.length()?;
      let error = CodecUtil::retrieve_checksum_with_expected(&mut input, length)
        .expect_err("expected codec-footer mismatch");
      assert!(error.to_string().contains("codec footer mismatch"));
      assert!(error.get_suppressed()?.is_none());

      let error = CodecUtil::retrieve_checksum_with_expected(&mut input, length - 1)
        .expect_err("expected file-too-long corruption");
      assert!(error.to_string().contains("too long"));

      let error = CodecUtil::retrieve_checksum_with_expected(&mut input, length + 1)
        .expect_err("expected truncated-file corruption");
      assert!(error.to_string().contains("truncated"));
      Ok(())
    })();
    IOUtils::use_or_suppress_result(result, input.close())?;
  }

  dir.close()
}

struct FakeOutput<'a> {
  output: ByteBuffersIndexOutput,
  fake_checksum: &'a AtomicI64,
}
impl<'a> FakeOutput<'a> {
  fn new(output: ByteBuffersIndexOutput, fake_checksum: &'a AtomicI64) -> Self {
    FakeOutput {
      output,
      fake_checksum,
    }
  }
}

impl DataOutput for FakeOutput<'_> {
  fn write_byte(&mut self, b: u8) -> Result<()> {
    self.output.write_byte(b)
  }

  fn write_bytes_range(&mut self, b: &[u8], offset: usize, length: usize) -> Result<()> {
    self.output.write_bytes_range(b, offset, length)
  }
}

impl Display for FakeOutput<'_> {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "FakeOutput({})", self.output)
  }
}

impl Closeable for FakeOutput<'_> {
  fn close(&mut self) -> Result<()> {
    self.output.close()
  }
}

impl IndexOutput for FakeOutput<'_> {
  fn get_file_pointer(&self) -> Result<usize> {
    self.output.get_file_pointer()
  }

  fn get_checksum(&mut self) -> Result<u64> {
    Ok(self.fake_checksum.load(std::sync::atomic::Ordering::SeqCst) as u64)
  }

  fn get_name(&self) -> &str {
    unreachable!()
  }
}
