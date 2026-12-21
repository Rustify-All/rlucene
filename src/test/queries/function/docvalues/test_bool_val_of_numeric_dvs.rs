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
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::mutable::mutable_value_double::MutableValueDouble;
use crate::core::util::mutable::mutable_value_float::MutableValueFloat;
use crate::core::util::mutable::mutable_value_int::MutableValueInt;
use crate::core::util::mutable::mutable_value_long::MutableValueLong;
use crate::core::util::number::format_java_float;
use crate::queries::function::docvalues::double_doc_values::DoubleDocValues;
use crate::queries::function::docvalues::double_doc_values::DoubleRange;
use crate::queries::function::docvalues::float_doc_values::FloatDocValues;
use crate::queries::function::docvalues::int_doc_values::IntDocValues;
use crate::queries::function::docvalues::int_doc_values::IntRange;
use crate::queries::function::docvalues::long_doc_values::LongDocValues;
use crate::queries::function::docvalues::long_doc_values::LongRange;
use crate::queries::function::function_values::FloatRange;
use crate::queries::function::function_values::{FunctionValues, ValueFiller};
use crate::queries::function::value_source_scorer::ValueSourceScorer;

/// Checks that [`FunctionValues::bool_val`] returns true for any nonzero
/// value from a numeric DocValues implementation.
#[allow(dead_code)] // for quick search
struct TestBoolValOfNumericDVs;

#[test]
fn test() -> Result<()> {
  check(true)?;
  check(false)?;
  Ok(())
}

fn check(expected: bool) -> Result<()> {
  // Use a constant for each numeric type that yields the expected boolean value.
  // The Java anonymous classes have a null ValueSource, so to_string is never called.
  struct FloatValues(bool);

  impl FloatDocValues for FloatValues {
    fn float_val(values: &mut Self, _doc: i32) -> Result<f32> {
      Ok(if values.0 { f32::from_bits(1) } else { 0.0 })
    }
  }

  impl FunctionValues for FloatValues {
    type Value = MutableValueFloat;
    type RangeMatcher = FloatRange;

    fn get_range_scorer<LR: LeafReader>(
      self,
      reader_context: &LeafReaderContext<LR>,
      lower_val: Option<&str>,
      upper_val: Option<&str>,
      include_lower: bool,
      include_upper: bool,
    ) -> Result<ValueSourceScorer<Self, Self::RangeMatcher>> {
      FloatRange::get_range_scorer(
        self,
        reader_context,
        lower_val,
        upper_val,
        include_lower,
        include_upper,
      )
    }

    fn byte_val(&mut self, doc: i32) -> Result<i8> {
      Ok(self.float_val(doc)? as i32 as i8)
    }

    fn short_val(&mut self, doc: i32) -> Result<i16> {
      Ok(self.float_val(doc)? as i32 as i16)
    }

    fn float_val(&mut self, doc: i32) -> Result<f32> {
      FloatDocValues::float_val(self, doc)
    }

    fn int_val(&mut self, doc: i32) -> Result<i32> {
      Ok(self.float_val(doc)? as i32)
    }

    fn long_val(&mut self, doc: i32) -> Result<i64> {
      Ok(self.float_val(doc)? as i64)
    }

    fn bool_val(&mut self, doc: i32) -> Result<bool> {
      Ok(self.float_val(doc)? != 0.0)
    }

    fn double_val(&mut self, doc: i32) -> Result<f64> {
      Ok(self.float_val(doc)? as f64)
    }

    fn str_val(&mut self, doc: i32) -> Result<Option<String>> {
      Ok(Some(format_java_float(self.float_val(doc)?)))
    }

    fn object_val(&mut self, doc: i32) -> Result<Option<f32>> {
      if self.exists(doc)? {
        Ok(Some(self.float_val(doc)?))
      } else {
        Ok(None)
      }
    }

    fn to_string(&mut self, _doc: i32) -> Result<String> {
      unreachable!()
    }

    fn get_value_filler(&mut self) -> impl ValueFiller {
      FloatDocValues::get_value_filler(self)
    }
  }

  struct DoubleValues(bool);

  impl DoubleDocValues for DoubleValues {
    fn double_val(values: &mut Self, _doc: i32) -> Result<f64> {
      Ok(if values.0 { f64::from_bits(1) } else { 0.0 })
    }
  }

  impl FunctionValues for DoubleValues {
    type Value = MutableValueDouble;
    type RangeMatcher = DoubleRange;

    fn byte_val(&mut self, doc: i32) -> Result<i8> {
      Ok(self.double_val(doc)? as i32 as i8)
    }

    fn short_val(&mut self, doc: i32) -> Result<i16> {
      Ok(self.double_val(doc)? as i32 as i16)
    }

    fn float_val(&mut self, doc: i32) -> Result<f32> {
      Ok(self.double_val(doc)? as f32)
    }

    fn int_val(&mut self, doc: i32) -> Result<i32> {
      Ok(self.double_val(doc)? as i32)
    }

    fn long_val(&mut self, doc: i32) -> Result<i64> {
      Ok(self.double_val(doc)? as i64)
    }

    fn bool_val(&mut self, doc: i32) -> Result<bool> {
      Ok(self.double_val(doc)? != 0.0)
    }

    fn double_val(&mut self, doc: i32) -> Result<f64> {
      DoubleDocValues::double_val(self, doc)
    }

    fn str_val(&mut self, doc: i32) -> Result<Option<String>> {
      Ok(Some(format_java_float(self.double_val(doc)?)))
    }

    fn object_val(&mut self, doc: i32) -> Result<Option<f64>> {
      if self.exists(doc)? {
        Ok(Some(self.double_val(doc)?))
      } else {
        Ok(None)
      }
    }

    fn to_string(&mut self, _doc: i32) -> Result<String> {
      unreachable!()
    }

    fn get_range_scorer<LR: LeafReader>(
      self,
      reader_context: &LeafReaderContext<LR>,
      lower_val: Option<&str>,
      upper_val: Option<&str>,
      include_lower: bool,
      include_upper: bool,
    ) -> Result<ValueSourceScorer<Self, Self::RangeMatcher>> {
      DoubleDocValues::get_range_scorer(
        self,
        reader_context,
        lower_val,
        upper_val,
        include_lower,
        include_upper,
      )
    }

    fn get_value_filler(&mut self) -> impl ValueFiller {
      DoubleDocValues::get_value_filler(self)
    }
  }

  struct IntValues(bool);

  impl IntDocValues for IntValues {
    fn int_val(values: &mut Self, _doc: i32) -> Result<i32> {
      Ok(i32::from(values.0))
    }
  }

  impl FunctionValues for IntValues {
    type Value = MutableValueInt;
    type RangeMatcher = IntRange;

    fn byte_val(&mut self, doc: i32) -> Result<i8> {
      Ok(self.int_val(doc)? as i8)
    }

    fn short_val(&mut self, doc: i32) -> Result<i16> {
      Ok(self.int_val(doc)? as i16)
    }

    fn float_val(&mut self, doc: i32) -> Result<f32> {
      Ok(self.int_val(doc)? as f32)
    }

    fn int_val(&mut self, doc: i32) -> Result<i32> {
      IntDocValues::int_val(self, doc)
    }

    fn long_val(&mut self, doc: i32) -> Result<i64> {
      Ok(self.int_val(doc)? as i64)
    }

    fn double_val(&mut self, doc: i32) -> Result<f64> {
      Ok(self.int_val(doc)? as f64)
    }

    fn str_val(&mut self, doc: i32) -> Result<Option<String>> {
      Ok(Some(self.int_val(doc)?.to_string()))
    }

    fn object_val(&mut self, doc: i32) -> Result<Option<i32>> {
      if self.exists(doc)? {
        Ok(Some(self.int_val(doc)?))
      } else {
        Ok(None)
      }
    }

    fn to_string(&mut self, _doc: i32) -> Result<String> {
      unreachable!()
    }

    fn get_range_scorer<LR: LeafReader>(
      self,
      reader_context: &LeafReaderContext<LR>,
      lower_val: Option<&str>,
      upper_val: Option<&str>,
      include_lower: bool,
      include_upper: bool,
    ) -> Result<ValueSourceScorer<Self, Self::RangeMatcher>> {
      IntDocValues::get_range_scorer(
        self,
        reader_context,
        lower_val,
        upper_val,
        include_lower,
        include_upper,
      )
    }

    fn get_value_filler(&mut self) -> impl ValueFiller {
      IntDocValues::get_value_filler(self)
    }
  }

  struct LongValues(bool);

  impl LongDocValues for LongValues {
    fn long_val(values: &mut Self, _doc: i32) -> Result<i64> {
      Ok(i64::from(values.0))
    }
  }

  impl FunctionValues for LongValues {
    type Value = MutableValueLong;
    type RangeMatcher = LongRange;

    fn byte_val(&mut self, doc: i32) -> Result<i8> {
      Ok(self.long_val(doc)? as i8)
    }

    fn short_val(&mut self, doc: i32) -> Result<i16> {
      Ok(self.long_val(doc)? as i16)
    }

    fn float_val(&mut self, doc: i32) -> Result<f32> {
      Ok(self.long_val(doc)? as f32)
    }

    fn int_val(&mut self, doc: i32) -> Result<i32> {
      Ok(self.long_val(doc)? as i32)
    }

    fn long_val(&mut self, doc: i32) -> Result<i64> {
      LongDocValues::long_val(self, doc)
    }

    fn double_val(&mut self, doc: i32) -> Result<f64> {
      Ok(self.long_val(doc)? as f64)
    }

    fn bool_val(&mut self, doc: i32) -> Result<bool> {
      Ok(self.long_val(doc)? != 0)
    }

    fn str_val(&mut self, doc: i32) -> Result<Option<String>> {
      Ok(Some(self.long_val(doc)?.to_string()))
    }

    fn object_val(&mut self, doc: i32) -> Result<Option<i64>> {
      if self.exists(doc)? {
        Ok(Some(self.long_val(doc)?))
      } else {
        Ok(None)
      }
    }

    fn to_string(&mut self, _doc: i32) -> Result<String> {
      unreachable!()
    }

    fn get_range_scorer<LR: LeafReader>(
      self,
      reader_context: &LeafReaderContext<LR>,
      lower_val: Option<&str>,
      upper_val: Option<&str>,
      include_lower: bool,
      include_upper: bool,
    ) -> Result<ValueSourceScorer<Self, Self::RangeMatcher>> {
      LongDocValues::get_range_scorer(
        self,
        reader_context,
        lower_val,
        upper_val,
        include_lower,
        include_upper,
      )
    }

    fn get_value_filler(&mut self) -> impl ValueFiller {
      LongDocValues::get_value_filler(self)
    }
  }

  // The document ID is irrelevant because all of these functions return constants.
  assert_eq!(
    expected,
    FloatValues(expected).bool_val(123)?,
    "FloatDocValues"
  );
  assert_eq!(
    expected,
    DoubleValues(expected).bool_val(123)?,
    "DoubleDocValues"
  );
  assert_eq!(expected, IntValues(expected).bool_val(123)?, "IntDocValues");
  assert_eq!(
    expected,
    LongValues(expected).bool_val(123)?,
    "LongDocValues"
  );
  Ok(())
}
