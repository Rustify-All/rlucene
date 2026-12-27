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
use super::formatter::Formatter;
use super::gradient_formatter::GradientFormatter;
use super::token_group::TokenGroup;
use crate::core::util::error::lucene_error::Result;
use std::borrow::Cow;

/// Formats text with different color intensity depending on the term score,
/// using a `span` tag. [`GradientFormatter`] uses a `bgcolor` argument on
/// the `font` tag, which does not work in Mozilla.
pub struct SpanGradientFormatter {
  gradient_formatter: GradientFormatter,
}

impl SpanGradientFormatter {
  pub fn new(
    max_score: f32,
    min_foreground_color: Option<&str>,
    max_foreground_color: Option<&str>,
    min_background_color: Option<&str>,
    max_background_color: Option<&str>,
  ) -> Result<Self> {
    Ok(Self {
      gradient_formatter: GradientFormatter::new(
        max_score,
        min_foreground_color,
        max_foreground_color,
        min_background_color,
        max_background_color,
      )?,
    })
  }
}

impl Formatter for SpanGradientFormatter {
  fn highlight_term<'a>(
    &mut self,
    original_text: &'a str,
    token_group: &TokenGroup,
  ) -> Cow<'a, str> {
    let score = token_group.get_total_score();
    if score == 0.0 {
      return Cow::Borrowed(original_text);
    }

    // Try to size the buffer correctly.
    let mut sb = String::with_capacity(original_text.len() + EXTRA);

    sb.push_str("<span style=\"");
    if self.gradient_formatter.highlight_foreground {
      sb.push_str("color: ");
      sb.push_str(&self.gradient_formatter.get_foreground_color_string(score));
      sb.push_str("; ");
    }
    if self.gradient_formatter.highlight_background {
      sb.push_str("background: ");
      sb.push_str(&self.gradient_formatter.get_background_color_string(score));
      sb.push_str("; ");
    }
    sb.push_str("\">");
    sb.push_str(original_text);
    sb.push_str("</span>");
    Cow::Owned(sb)
  }
}

// Estimate the extra markup added to the highlighted text to avoid a buffer resize.
const TEMPLATE: &str = "<span style=\"background: #EEEEEE; color: #000000;\">...</span>";
const EXTRA: usize = TEMPLATE.len();
