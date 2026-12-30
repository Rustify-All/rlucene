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
use crate::core::geo::line::Line;
use crate::core::geo::polygon::Polygon;
use crate::core::geo::rectangle::Rectangle;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::error::parse::Parse;
use crate::core::util::number::parse_java_double;
use std::fmt;

/// Parses shapes in Well-Known Text (WKT) format.
pub struct SimpleWKTShapeParser;

impl SimpleWKTShapeParser {
  pub const EMPTY: &str = "EMPTY";
  pub const SPACE: &str = " ";
  pub const LPAREN: &str = "(";
  pub const RPAREN: &str = ")";
  pub const COMMA: &str = ",";
  pub const NAN: &str = "NaN";

  const EOF: &str = "END-OF-STREAM";

  /// Parses one shape, returning `None` for an `EMPTY` geometry.
  pub fn parse(wkt: &str) -> Result<Option<WKTShape>> {
    Self::parse_expected_type(wkt, None)
  }

  /// Parses one shape and checks its type. `None` and [`ShapeType::GeometryCollection`]
  /// allow any geometry type.
  pub fn parse_expected_type(wkt: &str, shape_type: Option<ShapeType>) -> Result<Option<WKTShape>> {
    // Configure the tokenizer to read numbers as words.
    let mut tokenizer = StreamTokenizer::new(wkt);
    let geometry = Self::parse_geometry(&mut tokenizer, shape_type)?;
    Self::check_eof(&mut tokenizer)?;
    Ok(geometry)
  }

  /// Parses a geometry from the stream tokenizer.
  fn parse_geometry(
    stream: &mut StreamTokenizer<'_>,
    shape_type: Option<ShapeType>,
  ) -> Result<Option<WKTShape>> {
    let ty = ShapeType::for_name(Self::next_word(stream)?)?;
    if let Some(expected) = shape_type
      && expected != ShapeType::GeometryCollection
      && ty.wkt_name() != expected.wkt_name()
    {
      return Err(
        Parse::new(
          format!("Expected geometry type: [{expected}], but found: [{ty}]"),
          stream.line,
        )
        .into(),
      );
    }
    Ok(match ty {
      ShapeType::Point => Self::parse_point(stream)?.map(WKTShape::Point),
      ShapeType::MultiPoint => Self::parse_multi_point(stream)?.map(WKTShape::MultiPoint),
      ShapeType::LineString => Self::parse_line(stream)?.map(WKTShape::LineString),
      ShapeType::MultiLineString => Self::parse_multi_line(stream)?.map(WKTShape::MultiLineString),
      ShapeType::Polygon => Self::parse_polygon(stream)?.map(WKTShape::Polygon),
      ShapeType::MultiPolygon => Self::parse_multi_polygon(stream)?.map(WKTShape::MultiPolygon),
      ShapeType::Envelope => Self::parse_bbox(stream)?.map(WKTShape::Envelope),
      ShapeType::GeometryCollection => {
        Self::parse_geometry_collection(stream)?.map(WKTShape::GeometryCollection)
      },
    })
  }

  /// Reads a raw `[longitude, latitude]` pair of `f64` values. An optional
  /// third ordinate is consumed and discarded. `EMPTY` returns `None`.
  fn parse_point(stream: &mut StreamTokenizer<'_>) -> Result<Option<[f64; 2]>> {
    if Self::next_empty_or_open(stream)? == Self::EMPTY {
      return Ok(None);
    }
    let point = [Self::next_number(stream)?, Self::next_number(stream)?];
    if Self::is_number_next(stream) {
      Self::next_number(stream)?;
    }
    Self::next_closer(stream)?;
    Ok(Some(point))
  }

  /// Parses a list of points into latitude and longitude arrays.
  fn parse_coordinates(
    stream: &mut StreamTokenizer<'_>,
    lats: &mut Vec<f64>,
    lons: &mut Vec<f64>,
  ) -> Result<()> {
    let is_number = Self::is_number_next(stream);
    let mut is_open_paren = !is_number && Self::next_word(stream)? == Self::LPAREN;
    if is_number || is_open_paren {
      Self::parse_coordinate(stream, lats, lons)?;
    }

    while Self::next_closer_or_comma(stream)? == Self::COMMA {
      let is_number = Self::is_number_next(stream);
      is_open_paren = !is_number && Self::next_word(stream)? == Self::LPAREN;
      if is_number || is_open_paren {
        Self::parse_coordinate(stream, lats, lons)?;
      }
      if is_open_paren && Self::next_closer(stream)? != Self::RPAREN {
        return Err(
          Parse::new(
            format!(
              "expected: [{}] but found: [{}]",
              Self::RPAREN,
              Self::token_string(stream)
            ),
            stream.line,
          )
          .into(),
        );
      }
    }

    if is_open_paren && Self::next_closer(stream)? != Self::RPAREN {
      return Err(
        Parse::new(
          format!(
            "expected: [{}] but found: [{}]",
            Self::RPAREN,
            Self::token_string(stream)
          ),
          stream.line,
        )
        .into(),
      );
    }
    Ok(())
  }

  /// Reads longitude before latitude into the respective vectors. Consume
  /// an optional third ordinate without storing it.
  fn parse_coordinate(
    stream: &mut StreamTokenizer<'_>,
    lats: &mut Vec<f64>,
    lons: &mut Vec<f64>,
  ) -> Result<()> {
    lons.push(Self::next_number(stream)?);
    lats.push(Self::next_number(stream)?);
    if Self::is_number_next(stream) {
      Self::next_number(stream)?;
    }
    Ok(())
  }

  /// Parses a MULTIPOINT.
  fn parse_multi_point(stream: &mut StreamTokenizer<'_>) -> Result<Option<Vec<[f64; 2]>>> {
    let token = Self::next_empty_or_open(stream)?;
    if token == Self::EMPTY {
      return Ok(None);
    }
    let mut lats = Vec::new();
    let mut lons = Vec::new();
    Self::parse_coordinates(stream, &mut lats, &mut lons)?;
    let mut result = Vec::with_capacity(lats.len());
    for i in 0..lats.len() {
      result.push([lons[i], lats[i]]);
    }
    Ok(Some(result))
  }

  /// Parses a LINESTRING.
  fn parse_line(stream: &mut StreamTokenizer<'_>) -> Result<Option<Line>> {
    let token = Self::next_empty_or_open(stream)?;
    if token == Self::EMPTY {
      return Ok(None);
    }
    let mut lats = Vec::new();
    let mut lons = Vec::new();
    Self::parse_coordinates(stream, &mut lats, &mut lons)?;
    Ok(Some(Line::new(lats, lons)?))
  }

  /// Parses a MULTILINESTRING.
  fn parse_multi_line(stream: &mut StreamTokenizer<'_>) -> Result<Option<Vec<Option<Line>>>> {
    let token = Self::next_empty_or_open(stream)?;
    if token == Self::EMPTY {
      return Ok(None);
    }
    let mut lines = vec![Self::parse_line(stream)?];
    while Self::next_closer_or_comma(stream)? == Self::COMMA {
      lines.push(Self::parse_line(stream)?);
    }
    Ok(Some(lines))
  }

  /// Parses the hole of a polygon.
  fn parse_polygon_hole(stream: &mut StreamTokenizer<'_>) -> Result<Polygon> {
    let mut lats = Vec::new();
    let mut lons = Vec::new();
    Self::parse_coordinates(stream, &mut lats, &mut lons)?;
    Polygon::new(lats, lons, [])
  }

  /// Parses a POLYGON.
  fn parse_polygon(stream: &mut StreamTokenizer<'_>) -> Result<Option<Polygon>> {
    if Self::next_empty_or_open(stream)? == Self::EMPTY {
      return Ok(None);
    }
    Self::next_opener(stream)?;
    let mut lats = Vec::new();
    let mut lons = Vec::new();
    Self::parse_coordinates(stream, &mut lats, &mut lons)?;
    let mut holes = Vec::new();
    while Self::next_closer_or_comma(stream)? == Self::COMMA {
      holes.push(Self::parse_polygon_hole(stream)?);
    }
    if !holes.is_empty() {
      return Ok(Some(Polygon::new(lats, lons, holes)?));
    }
    Ok(Some(Polygon::new(lats, lons, [])?))
  }

  /// Parses a MULTIPOLYGON.
  fn parse_multi_polygon(stream: &mut StreamTokenizer<'_>) -> Result<Option<Vec<Option<Polygon>>>> {
    let token = Self::next_empty_or_open(stream)?;
    if token == Self::EMPTY {
      return Ok(None);
    }
    let mut polygons = vec![Self::parse_polygon(stream)?];
    while Self::next_closer_or_comma(stream)? == Self::COMMA {
      polygons.push(Self::parse_polygon(stream)?);
    }
    Ok(Some(polygons))
  }

  /// Reads `ENVELOPE` or `BBOX` bounds in the order minimum longitude,
  /// maximum longitude, maximum latitude, minimum latitude. Reorder them
  /// for the rectangle constructor.
  fn parse_bbox(stream: &mut StreamTokenizer<'_>) -> Result<Option<Rectangle>> {
    if Self::next_empty_or_open(stream)? == Self::EMPTY {
      return Ok(None);
    }
    let min_lon = Self::next_number(stream)?;
    Self::next_comma(stream)?;
    let max_lon = Self::next_number(stream)?;
    Self::next_comma(stream)?;
    let max_lat = Self::next_number(stream)?;
    Self::next_comma(stream)?;
    let min_lat = Self::next_number(stream)?;
    Self::next_closer(stream)?;
    Ok(Some(Rectangle::new(min_lat, max_lat, min_lon, max_lon)?))
  }

  /// Parses a GEOMETRYCOLLECTION.
  fn parse_geometry_collection(
    stream: &mut StreamTokenizer<'_>,
  ) -> Result<Option<Vec<Option<WKTShape>>>> {
    if Self::next_empty_or_open(stream)? == Self::EMPTY {
      return Ok(None);
    }
    let mut geometries = vec![Self::parse_geometry(
      stream,
      Some(ShapeType::GeometryCollection),
    )?];
    while Self::next_closer_or_comma(stream)? == Self::COMMA {
      geometries.push(Self::parse_geometry(stream, None)?);
    }
    Ok(Some(geometries))
  }

  /// Reads a word, parenthesis or comma. Normalizes the case of `EMPTY`.
  fn next_word<'a>(stream: &mut StreamTokenizer<'a>) -> Result<&'a str> {
    match stream.next_token() {
      Token::Word(word) => Ok(if word.eq_ignore_ascii_case(Self::EMPTY) {
        Self::EMPTY
      } else {
        word
      }),
      Token::Symbol('(') => Ok(Self::LPAREN),
      Token::Symbol(')') => Ok(Self::RPAREN),
      Token::Symbol(',') => Ok(Self::COMMA),
      _ => Err(
        Parse::new(
          format!("expected word but found: {}", Self::token_string(stream)),
          stream.line,
        )
        .into(),
      ),
    }
  }

  /// Returns the next number in the stream.
  fn next_number(stream: &mut StreamTokenizer<'_>) -> Result<f64> {
    if let Token::Word(word) = stream.next_token() {
      if word.eq_ignore_ascii_case(Self::NAN) {
        return Ok(f64::NAN);
      }
      return parse_java_double(word)
        .ok_or_else(|| Parse::new(format!("invalid number found: {word}"), stream.line).into());
    }
    Err(
      Parse::new(
        format!("expected number but found: {}", Self::token_string(stream)),
        stream.line,
      )
      .into(),
    )
  }

  /// Returns the current token for an error message.
  fn token_string(stream: &StreamTokenizer<'_>) -> String {
    match stream.token {
      Token::Word(word) => word.to_owned(),
      Token::Eof => Self::EOF.to_owned(),
      Token::Symbol(ch) => format!("'{ch}'"),
    }
  }

  /// Peeks for a word token and pushes it back. Numeric validation happens
  /// when `next_number` consumes the word.
  fn is_number_next(stream: &mut StreamTokenizer<'_>) -> bool {
    let token = stream.next_token();
    stream.push_back();
    matches!(token, Token::Word(_))
  }

  /// Checks if the next token is EMPTY or an open parenthesis.
  fn next_empty_or_open<'a>(stream: &mut StreamTokenizer<'a>) -> Result<&'a str> {
    let next = Self::next_word(stream)?;
    if next == Self::EMPTY || next == Self::LPAREN {
      return Ok(next);
    }
    Err(
      Parse::new(
        format!(
          "expected EMPTY or ( but found: {}",
          Self::token_string(stream)
        ),
        stream.line,
      )
      .into(),
    )
  }

  /// Expects a closing parenthesis.
  fn next_closer(stream: &mut StreamTokenizer<'_>) -> Result<&'static str> {
    if Self::next_word(stream)? == Self::RPAREN {
      return Ok(Self::RPAREN);
    }
    Err(
      Parse::new(
        format!("expected ) but found: {}", Self::token_string(stream)),
        stream.line,
      )
      .into(),
    )
  }

  /// Expects a comma.
  fn next_comma(stream: &mut StreamTokenizer<'_>) -> Result<&'static str> {
    if Self::next_word(stream)? == Self::COMMA {
      return Ok(Self::COMMA);
    }
    Err(
      Parse::new(
        format!("expected , but found: {}", Self::token_string(stream)),
        stream.line,
      )
      .into(),
    )
  }

  /// Expects an open parenthesis.
  fn next_opener(stream: &mut StreamTokenizer<'_>) -> Result<&'static str> {
    if Self::next_word(stream)? == Self::LPAREN {
      return Ok(Self::LPAREN);
    }
    Err(
      Parse::new(
        format!("expected ( but found: {}", Self::token_string(stream)),
        stream.line,
      )
      .into(),
    )
  }

  /// Expects either a closing parenthesis or a comma.
  fn next_closer_or_comma<'a>(stream: &mut StreamTokenizer<'a>) -> Result<&'a str> {
    let token = Self::next_word(stream)?;
    if token == Self::COMMA || token == Self::RPAREN {
      return Ok(token);
    }
    Err(
      Parse::new(
        format!("expected , or ) but found: {}", Self::token_string(stream)),
        stream.line,
      )
      .into(),
    )
  }

  /// Reads the next token and rejects trailing text after a complete shape.
  fn check_eof(stream: &mut StreamTokenizer<'_>) -> Result<()> {
    if !matches!(stream.next_token(), Token::Eof) {
      return Err(
        Parse::new(
          format!(
            "expected end of WKT string but found additional text: {}",
            Self::token_string(stream)
          ),
          stream.line,
        )
        .into(),
      );
    }
    Ok(())
  }
}

/// The shape types recognized by [`SimpleWKTShapeParser`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShapeType {
  Point,
  MultiPoint,
  LineString,
  MultiLineString,
  Polygon,
  MultiPolygon,
  GeometryCollection,
  /// Also recognized as `BBOX`, an extension to WKT.
  Envelope,
}

impl ShapeType {
  fn typename(self) -> &'static str {
    match self {
      Self::Point => "point",
      Self::MultiPoint => "multipoint",
      Self::LineString => "linestring",
      Self::MultiLineString => "multilinestring",
      Self::Polygon => "polygon",
      Self::MultiPolygon => "multipolygon",
      Self::GeometryCollection => "geometrycollection",
      Self::Envelope => "envelope",
    }
  }

  /// Returns the WKT shape name.
  pub fn wkt_name(self) -> &'static str {
    if self == Self::Envelope {
      "BBOX"
    } else {
      self.typename()
    }
  }

  /// Looks up a shape name, ignoring case and accepting both `ENVELOPE` and `BBOX`.
  pub fn for_name(shape_name: &str) -> Result<Self> {
    match shape_name.to_lowercase().as_str() {
      "point" => Ok(Self::Point),
      "multipoint" => Ok(Self::MultiPoint),
      "linestring" => Ok(Self::LineString),
      "multilinestring" => Ok(Self::MultiLineString),
      "polygon" => Ok(Self::Polygon),
      "multipolygon" => Ok(Self::MultiPolygon),
      "geometrycollection" => Ok(Self::GeometryCollection),
      "envelope" | "bbox" => Ok(Self::Envelope),
      _ => Err(LuceneError::illegal_argument(format!(
        "unknown geo_shape [{shape_name}]"
      ))),
    }
  }
}

impl fmt::Display for ShapeType {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.typename().to_ascii_uppercase())
  }
}

/// A parsed WKT geometry. An `EMPTY` geometry is returned as `None`.
/// Multi-line, multi-polygon and geometry collections preserve empty
/// members as `None`. Points and multipoints store raw `[longitude, latitude]`
/// pairs without the coordinate validation performed by line and polygon
/// constructors.
#[derive(Debug, Clone, PartialEq)]
pub enum WKTShape {
  Point([f64; 2]),
  MultiPoint(Vec<[f64; 2]>),
  LineString(Line),
  MultiLineString(Vec<Option<Line>>),
  Polygon(Polygon),
  MultiPolygon(Vec<Option<Polygon>>),
  GeometryCollection(Vec<Option<WKTShape>>),
  Envelope(Rectangle),
}

// Only the token classes enabled by the WKT StreamTokenizer configuration can occur.
#[derive(Clone, Copy)]
enum Token<'a> {
  Word(&'a str),
  Symbol(char),
  Eof,
}

struct StreamTokenizer<'a> {
  remaining: &'a str,
  token: Token<'a>,
  pushed_back: bool,
  line: i32,
}

impl<'a> StreamTokenizer<'a> {
  fn new(input: &'a str) -> Self {
    Self {
      remaining: input,
      token: Token::Eof,
      pushed_back: false,
      line: 1,
    }
  }

  fn next_token(&mut self) -> Token<'a> {
    if self.pushed_back {
      self.pushed_back = false;
      return self.token;
    }

    self.token = loop {
      let Some(ch) = self.remaining.chars().next() else {
        break Token::Eof;
      };
      if ch <= ' ' {
        self.remaining = &self.remaining[1..];
        if ch == '\r' || ch == '\n' {
          self.line += 1;
          if ch == '\r' && self.remaining.starts_with('\n') {
            self.remaining = &self.remaining[1..];
          }
        }
      } else if ch == '#' {
        let end = self
          .remaining
          .find(['\r', '\n'])
          .unwrap_or(self.remaining.len());
        self.remaining = &self.remaining[end..];
      } else if Self::is_word_char(ch) {
        let end = self
          .remaining
          .find(|c| !Self::is_word_char(c))
          .unwrap_or(self.remaining.len());
        let (word, remaining) = self.remaining.split_at(end);
        self.remaining = remaining;
        break Token::Word(word);
      } else {
        self.remaining = &self.remaining[ch.len_utf8()..];
        break Token::Symbol(ch);
      }
    };
    self.token
  }

  fn is_word_char(ch: char) -> bool {
    // The configured word range starts at U+00A0 for non-ASCII input.
    // Characters beyond the Java tokenizer's 256-entry table also form words.
    ch.is_ascii_alphanumeric() || matches!(ch, '-' | '+' | '.') || ch >= '\u{a0}'
  }

  fn push_back(&mut self) {
    self.pushed_back = true;
  }
}
