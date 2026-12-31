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
use crate::core::index::BytesRef;
use crate::core::util::access::ByteSource;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::number::format_java_float;
use crate::facet::taxonomy::AssociationFacetField;
use crate::facet::taxonomy::IntAssociationFacetField;
use std::fmt::{self, Display, Formatter};

/// Adds a floating-point association to a facet label for aggregation by label at search time.
pub struct FloatAssociationFacetField {
  /// The label and its encoded association.
  pub base: AssociationFacetField,
}

impl FloatAssociationFacetField {
  /// Create a label with a floating-point association.
  pub fn new<'a, D, S>(assoc: f32, dim: D, path: &[S]) -> Result<Self>
  where
    D: Into<Option<&'a str>>,
    S: Copy + Into<Option<&'a str>>,
  {
    Ok(Self {
      base: AssociationFacetField::new(Self::float_to_bytes_ref(assoc), dim, path)?,
    })
  }

  /// Encode a value as four big-endian bytes.
  pub fn float_to_bytes_ref(v: f32) -> BytesRef<Vec<u8>> {
    // Use the same big-endian byte order as integer associations for the floating-point bits.
    IntAssociationFacetField::int_to_bytes_ref(BitUtil::float_to_int_bits(v))
  }

  /// Decode a previously encoded floating-point value at the given byte offset.
  pub fn bytes_ref_to_float<B: ByteSource>(b: &BytesRef<B>) -> Result<f32> {
    Ok(f32::from_bits(
      IntAssociationFacetField::bytes_ref_to_int(b)? as u32,
    ))
  }
}

impl Display for FloatAssociationFacetField {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "FloatAssociationFacetField(dim={} path=[{}] value={})",
      self.base.dim,
      self.base.path.join(", "),
      format_java_float(Self::bytes_ref_to_float(&self.base.assoc).map_err(|_| fmt::Error)?)
    )
  }
}
