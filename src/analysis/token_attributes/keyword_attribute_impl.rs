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
use crate::core::analysis::token_attributes::keyword_attribute::KeywordAttribute;
use crate::core::util::attribute::Attribute;
use crate::core::util::attribute_impl::AttributeImpl;
use crate::core::util::clone::TryClone;
use crate::core::util::error::lucene_error::Result;

/// Marks a token as a keyword until the attribute is cleared.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct KeywordAttributeImpl {
  keyword: bool,
}
impl Attribute for KeywordAttributeImpl {
  #[cfg(any(test, debug_assertions))]
  fn get_attribute_name(&self) -> Result<&std::collections::HashSet<String>> {
    use std::collections::HashSet;
    use std::sync::LazyLock;
    static NAMES: LazyLock<HashSet<String>> = LazyLock::new(|| {
      HashSet::from([<KeywordAttributeImpl as KeywordAttribute>::ATTRIBUTE_NAME.to_owned()])
    });
    Ok(&NAMES)
  }
}
impl KeywordAttribute for KeywordAttributeImpl {
  fn is_keyword(&self) -> Result<bool> {
    Ok(self.keyword)
  }
  fn set_keyword(&mut self, is_keyword: bool) -> Result<()> {
    self.keyword = is_keyword;
    Ok(())
  }
}
impl AttributeImpl for KeywordAttributeImpl {
  type AttributeImpl = Self;
  fn clear(&mut self) {
    self.keyword = false;
  }
  fn copy_to(&self, other: &mut Self) -> Result<()> {
    other.set_keyword(self.keyword)
  }
}
impl TryClone for KeywordAttributeImpl {
  fn try_clone(&self) -> Result<Self> {
    Ok(*self)
  }
}
