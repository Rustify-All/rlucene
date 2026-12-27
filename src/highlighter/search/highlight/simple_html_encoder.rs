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
use super::encoder::Encoder;
use std::borrow::Cow;

/// A simple [`Encoder`] that escapes text for HTML output.
#[derive(Default)]
pub struct SimpleHTMLEncoder;

impl SimpleHTMLEncoder {
  pub fn new() -> Self {
    Self
  }
}

impl Encoder for SimpleHTMLEncoder {
  fn encode_text<'a>(&self, original_text: &'a str) -> Cow<'a, str> {
    Cow::Owned(Self::html_encode(Some(original_text)))
  }
}

impl SimpleHTMLEncoder {
  /// Encodes a string into HTML.
  pub fn html_encode(plain_text: Option<&str>) -> String {
    let Some(plain_text) = plain_text.filter(|text| !text.is_empty()) else {
      return String::new();
    };

    let mut result = String::with_capacity(plain_text.len());
    for ch in plain_text.chars() {
      match ch {
        '"' => result.push_str("&quot;"),
        '&' => result.push_str("&amp;"),
        '<' => result.push_str("&lt;"),
        '>' => result.push_str("&gt;"),
        '\'' => result.push_str("&#x27;"),
        '/' => result.push_str("&#x2F;"),
        _ => result.push(ch),
      }
    }
    result
  }
}
