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
use std::borrow::Cow;

use crate::core::geo::polygon::Polygon;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::error::parse::Parse;
use crate::core::util::number::format_java_float;

#[derive(Clone, Debug)]
enum JsonValue {
  Array(Vec<JsonValue>),
  Bool(bool),
  Null,
  Number(f64),
  String(String),
}

/// Extracts a Polygon or MultiPolygon from GeoJSON. The geometry may appear
/// directly, inside a Feature, or in a FeatureCollection containing a single
/// polygonal Feature. A MultiPolygon yields one polygon per member.
/// Coordinates must be longitude/latitude pairs. The first ring is the
/// shell and subsequent rings are holes. An explicit `crs.properties.name`
/// must identify OGC CRS84.
///
/// ```json
/// {
///   "type": "Feature",
///   "geometry": {
///     "type": "Polygon",
///     "coordinates": [
///       [[100.0, 0.0], [101.0, 0.0], [101.0, 1.0], [100.0, 1.0], [100.0, 0.0]]
///     ]
///   },
///   "properties": {"prop0": "value0", "prop1": {"this": "that"}}
/// }
/// ```
pub struct SimpleGeoJSONPolygonParser<'a> {
  input: &'a str,
  upto: usize,
  poly_type: Option<&'static str>,
  coordinates: Option<Vec<JsonValue>>,
}

impl<'a> SimpleGeoJSONPolygonParser<'a> {
  pub fn new(input: &'a str) -> Self {
    Self {
      input,
      upto: 0,
      poly_type: None,
      coordinates: None,
    }
  }

  pub fn parse(&mut self) -> Result<Vec<Polygon>> {
    // Consume the complete outer object and reject trailing content.
    self.parse_object("")?;
    self.read_end()?;

    // JSON object keys can appear in any order. Assemble the polygons only after read_end.
    let coordinates = self
      .coordinates
      .as_ref()
      .ok_or_else(|| self.new_parse_error("did not see any polygon coordinates"))?;
    let poly_type = self
      .poly_type
      .ok_or_else(|| self.new_parse_error("did not see type: Polygon or MultiPolygon"))?;

    if poly_type == "Polygon" {
      Ok(vec![self.parse_polygon(coordinates)?])
    } else {
      let mut polygons = Vec::with_capacity(coordinates.len());
      for coordinate in coordinates {
        let coordinate = match coordinate {
          JsonValue::Array(items) => items,
          _ => {
            return Err(self.new_parse_error(format_args!(
              "elements of coordinates array should be an array, but got: {}",
              coordinate.class_name()
            )));
          },
        };
        polygons.push(self.parse_polygon(coordinate)?);
      }
      Ok(polygons)
    }
  }

  /// Tracks the current location by key path, for example `geometry.coordinates`.
  fn parse_object(&mut self, path: &str) -> Result<()> {
    self.scan_char('{')?;
    let mut first = true;
    loop {
      let ch = self.peek()?;
      if ch == '}' {
        break;
      } else if !first {
        if ch == ',' {
          // Consume the separator and allow a trailing comma before the closing brace.
          self.upto += 1;
          if self.peek()? == '}' {
            break;
          }
        } else {
          return Err(self.new_parse_error(format_args!("expected , but got {}", ch)));
        }
      }

      first = false;

      let upto_start = self.upto;
      let key = self.parse_string()?;

      if path == "crs.properties" && key == "href" {
        self.upto = upto_start;
        return Err(self.new_parse_error("cannot handle linked crs"));
      }

      self.scan_char(':')?;

      let ch = self.peek()?;
      let upto_start = self.upto;

      let value = if ch == '[' {
        let new_path = if path.is_empty() {
          Cow::Borrowed(key.as_str())
        } else {
          Cow::Owned(format!("{}.{}", path, key))
        };
        self.parse_array(&new_path)?
      } else if ch == '{' {
        let new_path = if path.is_empty() {
          Cow::Borrowed(key.as_str())
        } else {
          Cow::Owned(format!("{}.{}", path, key))
        };
        self.parse_object(&new_path)?;
        JsonValue::Null
      } else if ch == '"' {
        JsonValue::String(self.parse_string()?)
      } else if ch == 't' {
        self.scan_string("true")?;
        JsonValue::Bool(true)
      } else if ch == 'f' {
        self.scan_string("false")?;
        JsonValue::Bool(false)
      } else if ch == 'n' {
        self.scan_string("null")?;
        JsonValue::Null
      } else if ch == '-' || ch == '.' || ch.is_ascii_digit() {
        JsonValue::Number(self.parse_number()?)
      } else if ch == '}' {
        break;
      } else {
        return Err(self.new_parse_error(format_args!(
          "expected array, object, string or literal value, but got: {}",
          ch
        )));
      };

      if path == "crs.properties" && key == "name" {
        let crs = match &value {
          JsonValue::String(crs) => crs,
          _ => {
            self.upto = upto_start;
            return Err(self.new_parse_error(format_args!(
              "crs.properties.name should be a string, but saw: {}",
              value
            )));
          },
        };
        if !crs.starts_with("urn:ogc:def:crs:OGC") || !crs.ends_with(":CRS84") {
          self.upto = upto_start;
          return Err(
            self.new_parse_error(format_args!("crs must be CRS84 from OGC, but saw: {}", crs)),
          );
        }
      }

      if key == "type" && !path.starts_with("crs") {
        let type_name = match &value {
          JsonValue::String(type_name) => type_name,
          _ => {
            self.upto = upto_start;
            return Err(
              self.new_parse_error(format_args!("type should be a string, but got: {}", value)),
            );
          },
        };

        if type_name == "Polygon" && Self::is_valid_geometry_path(path) {
          self.poly_type = Some("Polygon");
        } else if type_name == "MultiPolygon" && Self::is_valid_geometry_path(path) {
          self.poly_type = Some("MultiPolygon");
        } else if (type_name == "FeatureCollection" || type_name == "Feature")
          && (path == "features.[]" || path.is_empty())
        {
          // Accept the wrapper here. Its nested geometry is parsed with the other members.
        } else {
          self.upto = upto_start;
          return Err(self.new_parse_error(format_args!(
            "can only handle type FeatureCollection (if it has a single polygon geometry), Feature, Polygon or MultiPolygon, but got {}",
            type_name
          )));
        }
      } else if key == "coordinates" && Self::is_valid_geometry_path(path) {
        let coordinates = match value {
          JsonValue::Array(items) => items,
          other => {
            self.upto = upto_start;
            return Err(self.new_parse_error(format_args!(
              "coordinates should be an array, but got: {}",
              other.class_name()
            )));
          },
        };

        if self.coordinates.is_some() {
          self.upto = upto_start;
          return Err(self.new_parse_error("only one Polygon or MultiPolygon is supported"));
        }
        self.coordinates = Some(coordinates);
      }
    }

    self.scan_char('}')?;
    Ok(())
  }

  /// Checks whether this path can contain a Polygon or MultiPolygon.
  fn is_valid_geometry_path(path: &str) -> bool {
    path.is_empty() || path == "geometry" || path == "features.[].geometry"
  }

  fn parse_polygon(&self, coordinates: &[JsonValue]) -> Result<Polygon> {
    let mut holes = Vec::with_capacity(coordinates.len().saturating_sub(1));
    let first = coordinates.first().ok_or_else(|| {
      LuceneError::array_index_out_of_bounds("Index 0 out of bounds for length 0")
    })?;

    let poly_points = match first {
      JsonValue::Array(items) => self.parse_points(items)?,
      _ => {
        return Err(self.new_parse_error(format_args!(
          "first element of polygon array must be an array [[lat, lon], [lat, lon] ...] but got: {}",
          first
        )));
      },
    };

    for coordinate in &coordinates[1..] {
      let hole_points = match coordinate {
        JsonValue::Array(items) => self.parse_points(items)?,
        _ => {
          return Err(self.new_parse_error(format_args!(
            "elements of coordinates array must be an array [[lat, lon], [lat, lon] ...] but got: {}",
            coordinate
          )));
        },
      };
      holes.push(Polygon::new(hole_points.0, hole_points.1, vec![])?);
    }

    Polygon::new(poly_points.0, poly_points.1, holes)
  }

  /// Reads GeoJSON `[longitude, latitude]` pairs into separate latitude and longitude vectors.
  fn parse_points(&self, values: &[JsonValue]) -> Result<(Vec<f64>, Vec<f64>)> {
    let mut lats = Vec::with_capacity(values.len());
    let mut lons = Vec::with_capacity(values.len());

    for point in values {
      let point_list = match point {
        JsonValue::Array(items) => items,
        _ => {
          return Err(self.new_parse_error(format_args!(
            "elements of coordinates array must [lat, lon] array, but got: {}",
            point
          )));
        },
      };

      if point_list.len() != 2 {
        return Err(self.new_parse_error(format_args!(
          "elements of coordinates array must [lat, lon] array, but got wrong element count: {}",
          point
        )));
      }

      let lon = match &point_list[0] {
        JsonValue::Number(value) => *value,
        _ => {
          return Err(self.new_parse_error(format_args!(
            "elements of coordinates array must [lat, lon] array, but first element is not a Double: {}",
            point_list[0]
          )));
        },
      };

      let lat = match &point_list[1] {
        JsonValue::Number(value) => *value,
        _ => {
          return Err(self.new_parse_error(format_args!(
            "elements of coordinates array must [lat, lon] array, but second element is not a Double: {}",
            point_list[1]
          )));
        },
      };

      // GeoJSON supplies longitude first. Polygon::new takes the latitude vector first.
      lons.push(lon);
      lats.push(lat);
    }

    Ok((lats, lons))
  }

  fn parse_array(&mut self, path: &str) -> Result<JsonValue> {
    let mut result = Vec::new();
    let mut child_path = None;
    self.scan_char('[')?;
    while self.upto < self.input.len() {
      let mut ch = self.peek()?;
      if ch == ']' {
        self.scan_char(']')?;
        return Ok(JsonValue::Array(result));
      }

      if !result.is_empty() {
        if ch != ',' {
          return Err(self.new_parse_error(format_args!(
            "expected ',' separating list items, but got '{}'",
            ch
          )));
        }
        // Skip the comma between array elements.
        self.upto += 1;

        if self.upto == self.input.len() {
          return Err(self.new_parse_error("hit EOF while parsing array"));
        }
        ch = self.peek()?;
      }

      let value = if ch == '[' {
        self.parse_array(child_path.get_or_insert_with(|| format!("{}.[]", path)))?
      } else if ch == '{' {
        // Recurse into array objects so a FeatureCollection can supply its
        // geometry. Only the extracted geometry needs to survive this call.
        self.parse_object(child_path.get_or_insert_with(|| format!("{}.[]", path)))?;
        JsonValue::Null
      } else if ch == '-' || ch == '.' || ch.is_ascii_digit() {
        JsonValue::Number(self.parse_number()?)
      } else if ch == '"' {
        JsonValue::String(self.parse_string()?)
      } else {
        return Err(self.new_parse_error(format_args!(
          "expected another array or number while parsing array, not '{}'",
          ch
        )));
      };

      result.push(value);
    }

    Err(self.new_parse_error("hit EOF while reading array"))
  }

  fn parse_number(&mut self) -> Result<f64> {
    let start = self.upto;
    while let Some(ch) = self.input[self.upto..].chars().next() {
      if ch == '-' || ch == '.' || ch.is_ascii_digit() || ch == 'e' || ch == 'E' {
        self.upto += 1;
      } else {
        break;
      }
    }

    // Parse every coordinate as an f64, including integer literals.
    self.input[start..self.upto].parse::<f64>().map_err(|_| {
      self.upto = start;
      self.new_parse_error("could not parse number as double")
    })
  }

  fn parse_string(&mut self) -> Result<String> {
    self.scan_char('"')?;
    if let Some(length) = self.input.as_bytes()[self.upto..]
      .iter()
      .position(|byte| *byte == b'"' || *byte == b'\\' || !byte.is_ascii())
      && self.input.as_bytes()[self.upto + length] == b'"'
    {
      let value = self.input[self.upto..self.upto + length].to_owned();
      self.upto += length + 1;
      return Ok(value);
    }
    let mut result = String::new();
    while let Some(ch) = self.input[self.upto..].chars().next() {
      if ch == '"' {
        self.upto += 1;
        return Ok(result);
      }

      if ch == '\\' {
        self.upto += 1;
        let escaped = self.input[self.upto..]
          .chars()
          .next()
          .ok_or_else(|| self.new_parse_error("hit EOF inside string literal"))?;
        // Read four hexadecimal digits after the Unicode escape marker.
        if escaped == 'u' {
          self.upto += 1;
          let hex = self
            .substring(4)
            .ok_or_else(|| self.new_parse_error("hit EOF inside string literal"))?;
          let codepoint = i32::from_str_radix(&hex, 16).map_err(|_| {
            LuceneError::number_format(format!(r#"For input string: "{hex}" under radix 16"#))
          })?;
          // Preserve the Java parser's integer append and cursor position.
          // Append the decimal value, then read the same four hex digits
          // as ordinary characters on the following iterations.
          result.push_str(&codepoint.to_string());
        } else if escaped == '\\' {
          result.push('\\');
          self.upto += 1;
        } else {
          // TODO: Consider accepting escaped newlines, tabs and other JSON string escapes.
          return Err(self.new_parse_error(format_args!(
            "unsupported string escape character \\{}",
            escaped
          )));
        }
      } else {
        result.push(ch);
        self.upto += ch.len_utf8();
      }
    }

    Err(self.new_parse_error("hit EOF inside string literal"))
  }

  fn peek(&mut self) -> Result<char> {
    while let Some(ch) = self.input[self.upto..].chars().next() {
      if Self::is_json_whitespace(ch) {
        self.upto += 1;
        continue;
      }
      return Ok(ch);
    }

    Err(self.new_parse_error("unexpected EOF"))
  }

  fn scan_char(&mut self, expected: char) -> Result<()> {
    while let Some(ch) = self.input[self.upto..].chars().next() {
      if Self::is_json_whitespace(ch) {
        self.upto += 1;
        continue;
      }
      if ch != expected {
        return Err(self.new_parse_error(format_args!("expected '{}' but got '{}'", expected, ch)));
      }
      self.upto += 1;
      return Ok(());
    }

    Err(self.new_parse_error(format_args!("expected '{}' but got EOF", expected)))
  }

  fn read_end(&mut self) -> Result<()> {
    while let Some(ch) = self.input[self.upto..].chars().next() {
      if !Self::is_json_whitespace(ch) {
        return Err(self.new_parse_error(format_args!(
          "unexpected character '{}' after end of GeoJSON object",
          ch
        )));
      }
      self.upto += 1;
    }
    Ok(())
  }

  fn scan_string(&mut self, expected: &str) -> Result<()> {
    // All expected literals (true, false, null) are ASCII.
    let substring = self
      .substring(expected.len())
      .ok_or_else(|| self.new_parse_error(format_args!(r#"expected "{expected}" but hit EOF"#)))?;
    if substring != expected {
      return Err(self.new_parse_error(format_args!(
        r#"expected "{expected}" but got "{substring}""#
      )));
    }
    self.upto += expected.len();
    Ok(())
  }

  // Java substring lengths count UTF-16 code units. The cursor is a UTF-8 byte offset.
  fn substring(&self, len: usize) -> Option<Cow<'_, str>> {
    let rest = &self.input[self.upto..];
    if let Some(s) = rest.get(..len)
      && s.is_ascii()
    {
      return Some(Cow::Borrowed(s));
    }
    let units: Vec<_> = rest.encode_utf16().take(len).collect();
    (units.len() == len).then(|| Cow::Owned(String::from_utf16_lossy(&units)))
  }

  fn is_json_whitespace(ch: char) -> bool {
    // JSON whitespace is limited to these four characters, even in Unicode input.
    matches!(ch, ' ' | '\t' | '\n' | '\r')
  }

  fn new_parse_error<T>(&self, details: T) -> LuceneError
  where
    T: std::fmt::Display,
  {
    // Java's character offsets and fragment lengths count UTF-16 code units.
    let upto = self.input[..self.upto].encode_utf16().count();
    let start = upto.saturating_sub(50);
    let fragment = self
      .input
      .encode_utf16()
      .skip(start)
      .take(upto + 1 - start)
      .collect::<Vec<_>>();
    let prefix = if upto < 50 { "" } else { "..." };
    Parse::new(
      format!(
        "{} at character offset {}; fragment leading to this:\n{}{}",
        details,
        upto,
        prefix,
        String::from_utf16_lossy(&fragment)
      ),
      upto as i32,
    )
    .into()
  }
}

impl JsonValue {
  fn class_name(&self) -> &'static str {
    match self {
      Self::Array(_) => "class java.util.ArrayList",
      Self::Bool(_) => "class java.lang.Boolean",
      Self::Null => "null",
      Self::Number(_) => "class java.lang.Double",
      Self::String(_) => "class java.lang.String",
    }
  }
}

impl std::fmt::Display for JsonValue {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      Self::Array(items) => {
        f.write_str("[")?;
        for (i, item) in items.iter().enumerate() {
          if i != 0 {
            f.write_str(", ")?;
          }
          write!(f, "{item}")?;
        }
        f.write_str("]")
      },
      Self::Bool(value) => write!(f, "{value}"),
      Self::Null => f.write_str("null"),
      Self::Number(value) => f.write_str(&format_java_float(*value)),
      Self::String(value) => f.write_str(value),
    }
  }
}
