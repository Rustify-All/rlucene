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
use crate::core::analysis::token_attributes::flags_attribute::FlagsAttribute;
use crate::core::util::attribute::Attribute;
use crate::core::util::attribute_impl::AttributeImpl;
use crate::core::util::clone::TryClone;
use crate::core::util::error::lucene_error::Result;

/// Default token flags. A new or cleared attribute has all bits unset.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct FlagsAttributeImpl {
  flags: i32,
}
impl Attribute for FlagsAttributeImpl {
  #[cfg(any(test, debug_assertions))]
  fn get_attribute_name(&self) -> Result<&std::collections::HashSet<String>> {
    use std::collections::HashSet;
    use std::sync::LazyLock;
    static NAMES: LazyLock<HashSet<String>> = LazyLock::new(|| {
      HashSet::from([<FlagsAttributeImpl as FlagsAttribute>::ATTRIBUTE_NAME.to_owned()])
    });
    Ok(&NAMES)
  }
}
impl FlagsAttribute for FlagsAttributeImpl {
  fn get_flags(&self) -> i32 {
    self.flags
  }
  fn set_flags(&mut self, flags: i32) {
    self.flags = flags;
  }
}
impl AttributeImpl for FlagsAttributeImpl {
  type AttributeImpl = Self;
  fn clear(&mut self) {
    self.flags = 0;
  }
  fn copy_to(&self, other: &mut Self) -> Result<()> {
    other.flags = self.flags;
    Ok(())
  }
}
impl TryClone for FlagsAttributeImpl {
  fn try_clone(&self) -> Result<Self> {
    Ok(*self)
  }
}
