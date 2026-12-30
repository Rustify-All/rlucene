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
use super::geo_composite_area_shape::GeoCompositeAreaShape;
use super::geo_composite_membership_shape::GeoCompositeMembershipShape;
use super::geo_composite_polygon::GeoCompositePolygon;
use super::geo_point::GeoPoint;
use super::geo_polygon::GeoPolygon;
use super::planet_model::PlanetModel;
use super::planet_object::PlanetObject;
use super::standard_objects::{
  GeoPolygonEnum, ObjectClass, PlanetObjectEnum, SpatialObject, StandardObjects, TaggedObject,
};
use crate::core::util::bit_util::BitUtil;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::io::{Error, ErrorKind, Read, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

/// A spatial value with a binary representation in the spatial3d stream format.
///
/// This API is experimental.
pub trait SerializableObject {
  /// Writes the fields to `output_stream` in the order expected by the decoder.
  fn write<W: Write + ?Sized>(&self, output_stream: &mut W) -> Result<()>;
}

/// Writes the planet model, type tag and fields to `output_stream`, in that order.
pub fn write_planet_object<T: PlanetObject + TaggedObject, W: Write + ?Sized>(
  output_stream: &mut W,
  object: &T,
) -> Result<()> {
  object.get_planet_model().write(output_stream)?;
  write_object(output_stream, object)
}

/// Reads the model and the complete value from `input_stream` before checking that it
/// implements [`PlanetObject`]. Both shapes and XYZ solids carry a model.
pub fn read_planet_object<R: Read + ?Sized>(input_stream: &mut R) -> Result<PlanetObjectEnum> {
  let pm = Arc::new(PlanetModel::read(input_stream)?);
  let object = read_object_with_planet_model(pm, input_stream)?;
  let class = object.standard_class();
  PlanetObjectEnum::try_from(object).map_err(|_| {
    Error::new(
      ErrorKind::InvalidData,
      format!(
        "Type of object is not expected PlanetObject: {}",
        class.class_name()
      ),
    )
    .into()
  })
}

/// Writes a type tag followed by the serialized fields to `output_stream`.
pub fn write_object<T: TaggedObject, W: Write + ?Sized>(
  output_stream: &mut W,
  object: &T,
) -> Result<()> {
  write_class(output_stream, object.object_class())?;
  object.write(output_stream)
}

/// Reads the type tag from `input_stream` and decodes the value using `planet_model`.
pub fn read_object_with_planet_model<R: Read + ?Sized>(
  planet_model: Arc<PlanetModel>,
  input_stream: &mut R,
) -> Result<SpatialObject> {
  let class = read_class(input_stream)?
    .ok_or_else(|| LuceneError::illegal_state("Missing spatial3d class for deserialization"))?;
  read_object_of_class_with_planet_model(planet_model, input_stream, class)
}

/// Reads a tagged value from `input_stream` without a separate planet model.
pub fn read_object<R: Read + ?Sized>(input_stream: &mut R) -> Result<SpatialObject> {
  let class = read_class(input_stream)?
    .ok_or_else(|| LuceneError::illegal_state("Missing spatial3d class for deserialization"))?;
  read_object_of_class(input_stream, class)
}

/// Selects a decoder that takes both `planet_model` and `input_stream`.
/// The caller has already decoded the type tag.
pub fn read_object_of_class_with_planet_model<R: Read + ?Sized>(
  planet_model: Arc<PlanetModel>,
  input_stream: &mut R,
  class: StandardObjects,
) -> Result<SpatialObject> {
  // Match the registered type code to a concrete decoder. Decoder errors
  // are wrapped only after a matching type has been found.
  macro_rules! read_registered {
    ($($kind:ident { $($module:ident::$shape:ident),+ $(,)? })+) => {
      match class {
        StandardObjects::GeoPoint => invoke_constructor(class, || {
          GeoPoint::read_with_planet_model(&planet_model, input_stream)
        }).map(SpatialObject::GeoPoint),
        StandardObjects::GeoCompositePolygon => invoke_constructor(class, || {
          GeoCompositePolygon::read(planet_model, input_stream)
        }).map(SpatialObject::GeoCompositePolygon),
        StandardObjects::GeoCompositeMembershipShape => invoke_constructor(class, || {
          GeoCompositeMembershipShape::read(planet_model, input_stream)
        }).map(SpatialObject::GeoCompositeMembershipShape),
        StandardObjects::GeoCompositeAreaShape => invoke_constructor(class, || {
          GeoCompositeAreaShape::read(planet_model, input_stream)
        }).map(SpatialObject::GeoCompositeAreaShape),
        $($(StandardObjects::$shape => invoke_constructor(class, || {
          super::$module::$shape::read(planet_model, input_stream)
        }).map(SpatialObject::$shape),)+)+
        _ => Err(missing_constructor(
          class,
          "org.apache.lucene.spatial3d.geom.PlanetModel,java.io.InputStream",
        )),
      }
    };
  }
  super::standard_objects::shape_classes!(read_registered)
}

/// Selects the decoder that needs only `input_stream`.
/// The caller has already decoded the type tag.
pub fn read_object_of_class<R: Read + ?Sized>(
  input_stream: &mut R,
  class: StandardObjects,
) -> Result<SpatialObject> {
  match class {
    StandardObjects::GeoPoint => {
      invoke_constructor(class, || GeoPoint::read(input_stream)).map(SpatialObject::GeoPoint)
    },
    StandardObjects::PlanetModel => invoke_constructor(class, || PlanetModel::read(input_stream))
      .map(|model| SpatialObject::PlanetModel(Arc::new(model))),
    _ => Err(missing_constructor(class, "java.io.InputStream")),
  }
}

// Decoder lookup fails before any fields are consumed.
fn missing_constructor(class: StandardObjects, parameters: &str) -> LuceneError {
  let name = class.class_name();
  Error::new(
    ErrorKind::InvalidData,
    format!("No such method exception for class {name}: {name}.<init>({parameters})"),
  )
  .into()
}

// Convert decoder errors and panics, including assertion failures, to InvalidData.
// Keep type lookup and conversion to the caller's requested type outside this
// boundary. On failure the caller sees the stream at the point of failure.
fn invoke_constructor<T, F: FnOnce() -> Result<T>>(
  class: StandardObjects,
  constructor: F,
) -> Result<T> {
  let cause = match catch_unwind(AssertUnwindSafe(constructor)) {
    Ok(Ok(value)) => return Ok(value),
    Ok(Err(error)) => error.to_string(),
    Err(payload) => LuceneError::panic_payload_message(payload.as_ref()).into_owned(),
  };
  Err(
    Error::new(
      ErrorKind::InvalidData,
      format!(
        "Exception instantiating class {}: {cause}",
        class.class_name()
      ),
    )
    .into(),
  )
}

/// Writes the type tag used by the spatial3d stream format. A true flag precedes
/// a one-byte registry code. A false flag precedes a fully qualified Java class name.
pub fn write_class<W: Write + ?Sized>(output_stream: &mut W, class: ObjectClass) -> Result<()> {
  match class {
    ObjectClass::Standard(index) => {
      write_boolean(output_stream, true)?;
      output_stream.write_all(&[index as u8])?;
      Ok(())
    },
    ObjectClass::Named(name) => {
      write_boolean(output_stream, false)?;
      write_string(output_stream, name)
    },
  }
}

/// Reads the type tag without consuming the serialized fields.
///
/// A missing or unknown standard code has no registry entry and returns `None`.
/// A name must match a registered type, otherwise decoding fails with an invalid-data error.
pub fn read_class<R: Read + ?Sized>(input_stream: &mut R) -> Result<Option<StandardObjects>> {
  if read_boolean(input_stream)? {
    let mut index = [0];
    if input_stream.read(&mut index)? == 0 {
      return Ok(None);
    }
    Ok(StandardObjects::from_code(index[0]))
  } else {
    let class_name = read_string(input_stream)?;
    let class = StandardObjects::from_name(&class_name).ok_or_else(|| {
      Error::new(
        ErrorKind::InvalidData,
        format!("Can't find class for deserialization: {class_name}"),
      )
    })?;
    Ok(Some(class))
  }
}

/// Writes the UTF-8 bytes of `value` to `output_stream`, prefixed by their byte count.
pub fn write_string<W: Write + ?Sized>(output_stream: &mut W, value: &str) -> Result<()> {
  write_byte_array(output_stream, value.as_bytes())
}

/// Decodes a length-prefixed UTF-8 string from `input_stream`, replacing malformed sequences.
pub fn read_string<R: Read + ?Sized>(input_stream: &mut R) -> Result<String> {
  Ok(String::from_utf8_lossy(&read_byte_array(input_stream)?).into_owned())
}

/// Writes the point slice `values` to `output_stream` without individual type tags.
pub fn write_point_array<W: Write + ?Sized>(
  output_stream: &mut W,
  values: &[GeoPoint],
) -> Result<()> {
  write_homogeneous_array(output_stream, values)
}

/// Reads points from `input_stream` using the same `planet_model` for each.
pub fn read_point_array<R: Read + ?Sized>(
  planet_model: &PlanetModel,
  input_stream: &mut R,
) -> Result<Vec<GeoPoint>> {
  read_homogeneous_array(input_stream, |input| {
    invoke_constructor(StandardObjects::GeoPoint, || {
      GeoPoint::read_with_planet_model(planet_model, input)
    })
  })
}

/// Writes the type tag and fields of each polygon in `values` to `output_stream`.
pub fn write_polygon_array<T: GeoPolygon + TaggedObject, W: Write + ?Sized>(
  output_stream: &mut W,
  values: &[T],
) -> Result<()> {
  write_heterogeneous_array(output_stream, values)
}

/// Reads a heterogeneous array using `planet_model`, checking that each value is a polygon.
pub fn read_polygon_array<R: Read + ?Sized>(
  planet_model: Arc<PlanetModel>,
  input_stream: &mut R,
) -> Result<Vec<GeoPolygonEnum>> {
  read_heterogeneous_array(planet_model, input_stream)
}

/// Writes the count followed by the fields of each value, all of the same type.
/// An empty slice also represents a missing array on the wire.
pub fn write_homogeneous_array<T: SerializableObject, W: Write + ?Sized>(
  output_stream: &mut W,
  values: &[T],
) -> Result<()> {
  write_int(
    output_stream,
    i32::try_from(values.len()).map_err(|_| LuceneError::illegal_argument("array too long"))?,
  )?;
  for value in values {
    value.write(output_stream)?;
  }
  Ok(())
}

/// Reads the count and calls the supplied `read` function for every member.
pub fn read_homogeneous_array<
  T: SerializableObject,
  R: Read + ?Sized,
  F: FnMut(&mut R) -> Result<T>,
>(
  input_stream: &mut R,
  mut read: F,
) -> Result<Vec<T>> {
  let count = usize::try_from(read_int(input_stream)?)
    .map_err(|_| LuceneError::illegal_argument("negative array length"))?;
  let mut values = Vec::new();
  for _ in 0..count {
    values.push(read(input_stream)?);
  }
  Ok(values)
}

/// Writes the count followed by a type tag and payload for each member.
/// An empty slice also represents a missing array on the wire.
pub fn write_heterogeneous_array<T: TaggedObject, W: Write + ?Sized>(
  output_stream: &mut W,
  values: &[T],
) -> Result<()> {
  write_int(
    output_stream,
    i32::try_from(values.len()).map_err(|_| LuceneError::illegal_argument("array too long"))?,
  )?;
  for value in values {
    write_object(output_stream, value)?;
  }
  Ok(())
}

/// Reads each value with its own type tag and the common planet model.
/// The conversion to `T` is checked before the next header is read.
pub fn read_heterogeneous_array<
  T: SerializableObject + TryFrom<SpatialObject, Error = LuceneError>,
  R: Read + ?Sized,
>(
  planet_model: Arc<PlanetModel>,
  input_stream: &mut R,
) -> Result<Vec<T>> {
  let count = usize::try_from(read_int(input_stream)?)
    .map_err(|_| LuceneError::illegal_argument("negative array length"))?;
  let mut array = Vec::new();
  for _ in 0..count {
    let object = read_object_with_planet_model(planet_model.clone(), input_stream)?;
    array.push(T::try_from(object)?);
  }
  Ok(array)
}

/// Writes `bits` to `output_stream`. Bit zero is the low bit of the first byte.
/// Trailing zero bytes are omitted.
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

/// Interprets the next 64 bits as an `f64` without changing its bit pattern.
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
  // For each missing byte, preserve the low eight bits of the end-of-input marker (-1).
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

/// Reads any nonzero byte as true. An empty stream returns an end-of-input error.
pub fn read_boolean<R: Read + ?Sized>(input_stream: &mut R) -> Result<bool> {
  let mut byte = [0];
  if input_stream.read(&mut byte)? == 0 {
    return Err(Error::new(ErrorKind::UnexpectedEof, "Unexpected end of input stream").into());
  }
  Ok(byte[0] != 0)
}
