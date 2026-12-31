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
use crate::core::util::CoreHelper;
use crate::core::util::access::ByteSource;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::error::lucene_error::Result;
use crate::facet::taxonomy::AssociationFacetField;
use std::fmt::{self, Display, Formatter};

/// Adds an integer association to a facet label for aggregation by label at search time.
pub struct IntAssociationFacetField {
  /// The label and its encoded association.
  pub base: AssociationFacetField,
}

impl IntAssociationFacetField {
  /// Create a label with an integer association.
  pub fn new<'a, D, S>(assoc: i32, dim: D, path: &[S]) -> Result<Self>
  where
    D: Into<Option<&'a str>>,
    S: Copy + Into<Option<&'a str>>,
  {
    Ok(Self {
      base: AssociationFacetField::new(Self::int_to_bytes_ref(assoc), dim, path)?,
    })
  }

  /// Encode a value as four big-endian bytes.
  pub fn int_to_bytes_ref(v: i32) -> BytesRef<Vec<u8>> {
    // Write the most significant byte first.
    BytesRef::from(v.to_be_bytes())
  }

  /// Decode a previously encoded integer at the given byte offset.
  pub fn bytes_ref_to_int<B: ByteSource>(b: &BytesRef<B>) -> Result<i32> {
    let bytes = b.bytes.as_slice();
    CoreHelper::check_from_index_size(b.offset, BitUtil::INT_BYTES, bytes.len())?;
    Ok(BitUtil::get_i32_be(bytes, b.offset))
  }
}

impl Display for IntAssociationFacetField {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "IntAssociationFacetField(dim={} path=[{}] value={})",
      self.base.dim,
      self.base.path.join(", "),
      Self::bytes_ref_to_int(&self.base.assoc).map_err(|_| fmt::Error)?
    )
  }
}
