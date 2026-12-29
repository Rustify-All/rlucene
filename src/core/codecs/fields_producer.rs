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
use crate::core::codecs::DefaultPostingsFormat;
use crate::core::codecs::postings_format::PostingsFormat;
use crate::core::index::fields::{FieldIterEnum2, Fields};
use crate::core::index::terms::TermsEnum2;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use std::sync::Arc;
/// Provides terms and their postings, including document IDs, frequencies,
/// positions, offsets and payloads where indexed.
///
/// This API is experimental.
pub trait FieldsProducer: Fields + CloseableRef {
  /// Checks consistency of this reader.
  ///
  /// Note that this may be costly in terms of I/O, e.g. may involve computing
  /// a checksum value against large data files.
  fn check_integrity(&self) -> Result<()>;
  /// Returns a reader optimized for merges. Consume it only on the thread
  /// that requested it. The default returns `None`, so the caller continues
  /// using this producer.
  fn get_merge_instance(&self) -> Result<Option<Self>>
  where
    Self: Sized,
  {
    Ok(None)
  }
}
pub type DefaultFieldsProducer<I> = <DefaultPostingsFormat as PostingsFormat>::FieldsProducer<I>;

pub(crate) enum FieldPositions {
  Dense(Box<[u32]>),
  Sparse(Box<[(i32, u32)]>),
}

impl FieldPositions {
  pub(crate) fn sparse(mut positions: Vec<(i32, u32)>) -> Self {
    positions.sort_unstable_by_key(|&(number, _)| number);
    Self::Sparse(positions.into_boxed_slice())
  }
}

/// Reuse a field already resolved by the segment reader.
pub(crate) trait ResolvedTerms: Fields {
  fn terms_for_field(
    &self,
    info: &crate::core::index::field_info::FieldInfo,
  ) -> Result<Option<Self::Terms>>;
}

macro_rules! either_fields_producer {
    ($vis:vis $name:ident { $( $Variant:ident : $T:ident ),+ $(,)? }) => {
        $vis enum $name<$( $T ),+> {
            $( $Variant($T), )+
        }

        impl<$( $T ),+> CloseableRef for $name<$( $T ),+>
        where
            $( $T: CloseableRef ),+
        {
            fn close(&self) -> Result<()> {
                match self {
                    $( Self::$Variant(inner) => inner.close(), )+
                }
            }
        }

        impl<$( $T ),+> Fields for $name<$( $T ),+>
        where
            $( $T: Fields ),+
        {
            type FieldIter<'a> =
                FieldIterEnum2<$( <$T as Fields>::FieldIter<'a> ),+>
            where
                $( $T: 'a ),+;

            type Terms = TermsEnum2<$( <$T as Fields>::Terms ),+>;

            fn iterator(&self) -> Result<Self::FieldIter<'_>> {
                match self {
                    $(
                        Self::$Variant(inner) => {
                            let it = inner.iterator()?;
                            Ok(FieldIterEnum2::$Variant(it))
                        }
                    ),+
                }
            }

            fn terms(&self, field: &str) -> Result<Option<Self::Terms>> {
                match self {
                    $(
                        Self::$Variant(inner) => {
                            let terms = inner.terms(field)?;
                            Ok(terms.map(TermsEnum2::$Variant))
                        }
                    ),+
                }
            }

            fn size(&self) -> Result<i32> {
                match self {
                    $( Self::$Variant(inner) => inner.size(), )+
                }
            }
        }

        impl<$( $T ),+> FieldsProducer for $name<$( $T ),+>
        where
            $( $T: FieldsProducer ),+
        {
            fn check_integrity(&self) -> Result<()> {
                match self {
                    $( Self::$Variant(inner) => inner.check_integrity(), )+
                }
            }

            fn get_merge_instance(&self) -> Result<Option<Self>>
            where
                Self: Sized,
            {
                match self {
                    $(
                        Self::$Variant(inner) => match inner.get_merge_instance()? {
                            Some(value) => Ok(Some(Self::$Variant(value))),
                            None => Ok(None),
                        },
                    )+
                }
            }
        }
    };
}

either_fields_producer!(pub FieldsProducerEnum2 { A: A, B: B });

impl<T> FieldsProducer for Arc<T>
where
  T: FieldsProducer,
{
  fn check_integrity(&self) -> Result<()> {
    (**self).check_integrity()
  }

  fn get_merge_instance(&self) -> Result<Option<Self>>
  where
    Self: Sized,
  {
    let v = match (**self).get_merge_instance()? {
      Some(v) => Arc::new(v),
      None => return Ok(None),
    };
    Ok(Some(v))
  }
}
