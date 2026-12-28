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
use crate::core::util::bit_util::BitUtil;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::io::{Error, ErrorKind, Read, Write};

/// An object with a binary representation in the spatial3d stream format.
pub trait SerializableObject {
  /// Writes the object's fields in the order expected by its stream constructor.
  fn write<W: Write + ?Sized>(&self, output_stream: &mut W) -> Result<()>;
}

/// Bit zero is the low bit of the first byte. Trailing zero bytes are omitted.
pub fn write_bit_set<W: Write + ?Sized>(output_stream: &mut W, bits: &[bool]) -> Result<()> {
  let length = bits.iter().rposition(|b| *b).map_or(0, |i| i + 1);
  let mut bytes = vec![0_u8; length.div_ceil(8)];
  for (index, &set) in bits[..length].iter().enumerate() {
    if set {
      bytes[index / 8] |= 1 << (index % 8);
    }
  }
  write_byte_array(output_stream, &bytes)
}

/// Expands each byte from its least significant bit to its most significant bit.
/// The last byte can include unset bits beyond the highest set bit.
pub fn read_bit_set<R: Read + ?Sized>(input_stream: &mut R) -> Result<Vec<bool>> {
  let bytes = read_byte_array(input_stream)?;
  let mut bits = Vec::with_capacity(bytes.len() * 8);
  for b in bytes {
    for n in 0..8 {
      bits.push((b & (1 << n)) != 0);
    }
  }
  Ok(bits)
}

/// Writes a signed 32-bit length followed by the bytes in their original order.
pub fn write_byte_array<W: Write + ?Sized>(output_stream: &mut W, bytes: &[u8]) -> Result<()> {
  write_int(
    output_stream,
    i32::try_from(bytes.len()).map_err(|_| LuceneError::illegal_argument("array too long"))?,
  )?;
  output_stream.write_all(bytes)?;
  Ok(())
}

/// Reads exactly the declared number of bytes and leaves any following fields
/// in the stream. A negative length or a truncated payload is an error.
pub fn read_byte_array<R: Read + ?Sized>(input_stream: &mut R) -> Result<Vec<u8>> {
  let string_length = u64::try_from(read_int(input_stream)?)
    .map_err(|_| LuceneError::illegal_argument("negative array length"))?;
  let mut bytes = Vec::new();
  if input_stream.take(string_length).read_to_end(&mut bytes)? as u64 != string_length {
    return Err(Error::new(ErrorKind::UnexpectedEof, "Unexpected end of input stream").into());
  }
  Ok(bytes)
}

/// Writes the IEEE 754 bits, using a single canonical representation for NaN.
pub fn write_double<W: Write + ?Sized>(output_stream: &mut W, value: f64) -> Result<()> {
  write_long(output_stream, BitUtil::double_to_long_bits(value))
}

/// Interprets the next 64 bits as a double without changing its bit pattern.
pub fn read_double<R: Read + ?Sized>(input_stream: &mut R) -> Result<f64> {
  Ok(f64::from_bits(read_long(input_stream)? as u64))
}

/// Writes the low 32 bits first, followed by the high 32 bits.
pub fn write_long<W: Write + ?Sized>(output_stream: &mut W, value: i64) -> Result<()> {
  write_int(output_stream, value as i32)?;
  write_int(output_stream, (value >> 32) as i32)
}

/// Combines two words without sign-extending the low word into the high word.
pub fn read_long<R: Read + ?Sized>(input_stream: &mut R) -> Result<i64> {
  let lower = i64::from(read_int(input_stream)? as u32);
  let upper = i64::from(read_int(input_stream)?) << 32;
  Ok(lower + upper)
}

/// Writes four bytes, starting with the least significant byte.
pub fn write_int<W: Write + ?Sized>(output_stream: &mut W, value: i32) -> Result<()> {
  output_stream.write_all(&value.to_le_bytes())?;
  Ok(())
}

/// Reads four bytes in little-endian order. Each read past the end contributes
/// `0xff`. An explicit I/O error still terminates the operation immediately.
pub fn read_int<R: Read + ?Sized>(input_stream: &mut R) -> Result<i32> {
  // InputStream.read() returns -1 at EOF. Masking its low byte yields 0xff.
  let mut bytes = [0; 4];
  for byte in &mut bytes {
    if input_stream.read(std::slice::from_mut(byte))? == 0 {
      *byte = 0xff;
    }
  }
  Ok(i32::from_le_bytes(bytes))
}

/// Writes a single byte, one for true and zero for false.
pub fn write_boolean<W: Write + ?Sized>(output_stream: &mut W, value: bool) -> Result<()> {
  output_stream.write_all(&[u8::from(value)])?;
  Ok(())
}

/// Reads any nonzero byte as true. An empty stream raises an end-of-input error.
pub fn read_boolean<R: Read + ?Sized>(input_stream: &mut R) -> Result<bool> {
  let mut byte = [0];
  if input_stream.read(&mut byte)? == 0 {
    return Err(Error::new(ErrorKind::UnexpectedEof, "Unexpected end of input stream").into());
  }
  Ok(byte[0] != 0)
}
