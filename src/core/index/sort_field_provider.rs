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
use crate::core::index::index_sorter::IndexSorter;
use crate::core::search::sort_field::{Provider, SortFiledBase};
use crate::core::search::sort_field_enum::SortFieldEnum;
use crate::core::search::sorted_numeric_sort_field::NumericProvider;
use crate::core::search::sorted_set_sort_field::SetProvider;
use crate::core::store::{DataInput, DataOutput};
use crate::core::util::error::lucene_error::{LuceneError, Result};

/// Reads and writes the provider-specific representation of an index sort field in segment info.
pub trait SortFieldProvider {
  /// Reads a [`SortFieldEnum`] from serialized bytes.
  fn read_sort_field<DI>(&self, data_input: &mut DI) -> Result<SortFieldEnum>
  where
    DI: DataInput;
  /// Writes the sort field payload to the segment info output. The caller records the provider name.
  fn write_sort_field<DO>(&self, sf: &SortFieldEnum, output: &mut DO) -> Result<()>
  where
    DO: DataOutput;
}
/// Selects the provider named by the index sorter and writes its sort field payload.
/// Returns an error if the field has no index sorter or its provider is unknown.
pub fn write<DO>(sf: &SortFieldEnum, output: &mut DO) -> Result<()>
where
  DO: DataOutput,
{
  if let Some(index_sort) = sf.get_index_sorter()? {
    let provider = for_name(index_sort.get_provider_name())?;
    provider.write_sort_field(sf, output)?;
  } else {
    return Err(LuceneError::illegal_argument(format!(
      "Cannot serialize sort field {sf}"
    )));
  }
  Ok(())
}
/// Resolves the built-in sort field, sorted numeric or sorted set provider by name.
pub fn for_name(name: &str) -> Result<SortFieldProviderEnum> {
  match name {
    NumericProvider::NAME => Ok(SortFieldProviderEnum::SortedNumericProvider(
      NumericProvider,
    )),
    SetProvider::NAME => Ok(SortFieldProviderEnum::SortedSetProvider(SetProvider)),
    Provider::NAME => Ok(SortFieldProviderEnum::SortProvider(Provider)),
    _ => Err(LuceneError::illegal_argument(format!(
      "A SortFieldProvider with name '{name}' does not exist"
    ))),
  }
}
pub enum SortFieldProviderEnum {
  SortedNumericProvider(NumericProvider),
  SortedSetProvider(SetProvider),
  SortProvider(Provider),
}
impl SortFieldProvider for SortFieldProviderEnum {
  fn read_sort_field<DI>(&self, data_input: &mut DI) -> Result<SortFieldEnum>
  where
    DI: DataInput,
  {
    match self {
      SortFieldProviderEnum::SortedNumericProvider(provider) => {
        provider.read_sort_field(data_input)
      },
      SortFieldProviderEnum::SortedSetProvider(provider) => provider.read_sort_field(data_input),
      SortFieldProviderEnum::SortProvider(provider) => provider.read_sort_field(data_input),
    }
  }

  fn write_sort_field<DO>(&self, sf: &SortFieldEnum, output: &mut DO) -> Result<()>
  where
    DO: DataOutput,
  {
    match self {
      SortFieldProviderEnum::SortedNumericProvider(provider) => {
        provider.write_sort_field(sf, output)
      },
      SortFieldProviderEnum::SortedSetProvider(provider) => provider.write_sort_field(sf, output),
      SortFieldProviderEnum::SortProvider(provider) => provider.write_sort_field(sf, output),
    }
  }
}
