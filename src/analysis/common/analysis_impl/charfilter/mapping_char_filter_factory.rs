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
use super::mapping_char_filter::MappingCharFilter;
use super::normalize_char_map::{Builder, NormalizeCharMap};
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::char_filter_factory::CharFilterFactory;
use crate::core::analysis::character::Character;
use crate::core::analysis::reader::Reader;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::resource_loader::ResourceLoader;
use crate::core::util::resource_loader_aware::ResourceLoaderAware;
use regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

/// Loads rules from `mapping` files in declaration order and shares one compiled map for analysis
/// and normalization. For example, set `mapping` to `mapping.txt` and call `inform` with a loader
/// before creating readers.
#[derive(Debug)]
pub struct MappingCharFilterFactory<M = ()> {
  pub base: AbstractAnalysisFactory,
  norm_map: M,
  mapping: Option<String>,
}

impl MappingCharFilterFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "mapping";

  /// Records the optional file list without opening resources. Rejects unknown arguments.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let mapping = args.remove("mapping");
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self {
      base,
      norm_map: (),
      mapping,
    })
  }

  /// The no-argument entry point returns an error. Use `new` with an argument map.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}

impl ResourceLoaderAware for MappingCharFilterFactory {
  type Loaded = MappingCharFilterFactory<NormalizeCharMap>;

  fn inform<L: ResourceLoader + ?Sized>(self, loader: &L) -> Result<Self::Loaded> {
    let mut norm_map = NormalizeCharMap::default();
    if let Some(mapping) = &self.mapping {
      let mut rules = Vec::new();
      for file in AbstractAnalysisFactory::split_file_names(mapping) {
        rules.extend(AbstractAnalysisFactory::get_lines(
          loader,
          file.trim_matches(|c| c <= ' '),
        )?);
      }
      let mut builder = Builder::new();
      self.parse_rules(&rules, &mut builder)?;
      // With no rules, build an empty map so the filter can forward reads unchanged.
      norm_map = builder.build()?;
    }
    Ok(MappingCharFilterFactory {
      base: self.base,
      norm_map,
      mapping: self.mapping,
    })
  }
}

impl CharFilterFactory for MappingCharFilterFactory<NormalizeCharMap> {
  type Output<R: Reader> = MappingCharFilter<R>;
  type Normalized<R: Reader> = MappingCharFilter<R>;

  fn create<R: Reader>(&self, input: R) -> Self::Output<R> {
    MappingCharFilter::new(self.norm_map.clone(), input)
  }

  fn normalize<R: Reader>(&self, input: R) -> Self::Normalized<R> {
    self.create(input)
  }
}

// Each rule pairs a quoted source with a quoted replacement, as in `"æ" => "ae"`. An empty
// replacement deletes the match.
static RULE: LazyLock<Result<Regex>> = LazyLock::new(|| {
  Regex::new(r#""(.*)"(?-u:\s*)=>(?-u:\s*)"(.*)"(?-u:\s*)$"#)
    .map_err(|err| LuceneError::illegal_state(format!("Invalid mapping rule pattern: {err}")))
});

impl<M> MappingCharFilterFactory<M> {
  fn parse_rules(&self, rules: &[String], builder: &mut Builder) -> Result<()> {
    let pattern = RULE.as_ref().map_err(Clone::clone)?;
    for rule in rules {
      let captures = pattern.captures(rule).ok_or_else(|| {
        LuceneError::illegal_argument(format!(
          "Invalid Mapping Rule : [{rule}], file = {}",
          self.mapping.as_deref().unwrap_or_default()
        ))
      })?;
      builder.add_utf16(
        self.parse_string(&captures[1])?,
        self.parse_string(&captures[2])?,
      )?;
    }
    Ok(())
  }

  /// Keep escaped UTF-16 units intact, including pairs written as two escapes.
  pub(crate) fn parse_string(&self, s: &str) -> Result<Box<[u16]>> {
    let invalid = || LuceneError::illegal_argument(format!("Invalid escaped char in [{s}]"));
    let mut units = s.encode_utf16();
    let mut out = Vec::with_capacity(s.len().min(256));
    while let Some(mut c) = units.next() {
      if c == u16::from(b'\\') {
        c = units.next().ok_or_else(invalid)?;
        if c <= 127 {
          c = match c as u8 {
            b'n' => 10,
            b't' => 9,
            b'r' => 13,
            b'b' => 8,
            b'f' => 12,
            b'u' => {
              let mut hex = [0; 4];
              for h in &mut hex {
                *h = units.next().ok_or_else(invalid)?;
              }
              // Map Unicode decimal digits and full-width hex letters to ASCII before radix
              // conversion to preserve the accepted escape syntax.
              let bytes = hex.map(|unit| {
                if unit < 128 {
                  return unit as u8;
                }
                let ch = char::from_u32(u32::from(unit)).unwrap_or(char::REPLACEMENT_CHARACTER);
                if Character::is_digit(ch) {
                  b'0' + Character::get_numeric_value(ch)
                } else if ('Ａ'..='Ｆ').contains(&ch) || ('ａ'..='ｆ').contains(&ch) {
                  (unit - 0xfee0) as u8
                } else {
                  0
                }
              });
              let digits = std::str::from_utf8(&bytes)?;
              i32::from_str_radix(digits, 16).map_err(|_| {
                LuceneError::number_format(format!(
                  "For input string: \"{}\" under radix 16",
                  String::from_utf16_lossy(&hex)
                ))
              })? as u16
            },
            _ => c,
          };
        }
      }
      if out.len() == 256 {
        return Err(LuceneError::array_index_out_of_bounds(
          "Index 256 out of bounds for length 256",
        ));
      }
      out.push(c);
    }
    Ok(out.into_boxed_slice())
  }
}
