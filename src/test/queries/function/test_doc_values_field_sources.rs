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
use crate::core::document::binary_doc_values_field::BinaryDocValuesField;
use crate::core::document::document::Document;
use crate::core::document::field::FieldBase;
use crate::core::document::fields::Fields;
use crate::core::document::numeric_doc_values_field::NumericDocValuesField;
use crate::core::document::sorted_doc_values_field::SortedDocValuesField;
use crate::core::document::sorted_numeric_doc_values_field::SortedNumericDocValuesField;
use crate::core::index::BytesRef;
use crate::core::index::bytes_ref_builder::BytesRefBuilder;
use crate::core::index::directory_reader;
use crate::core::index::doc_values_type::DocValuesType;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::sorted_numeric_selector::SortedNumericSelectorType;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::packed::packed_ints::PackedInts;
use crate::queries::function::function_values::FunctionValues;
use crate::queries::function::value_source::ValueSource;
use crate::queries::function::valuesource::bytes_ref_field_source::{
  BytesRefFieldSource, BytesRefFieldValues,
};
use crate::queries::function::valuesource::long_field_source::LongFieldSource;
use crate::queries::function::valuesource::multi_valued_long_field_source::MultiValuedLongFieldSource;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::lucene_test_case::{
  at_least, new_directory_shared, new_index_writer_config, random,
};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::RngExt;

#[allow(dead_code)] // for quick search
struct TestDocValuesFieldSources;

fn test_type(ty: DocValuesType) -> Result<()> {
  let mut random = random();
  let d = new_directory_shared(&mut random)?;
  let iw_config = new_index_writer_config(&mut random)?;
  let n_docs = at_least(&mut random, 50);
  let id = NumericDocValuesField::new("id", 0);
  let field: Fields = match ty {
    DocValuesType::Binary => BinaryDocValuesField::new("dv", BytesRef::<Vec<u8>>::new()).into(),
    DocValuesType::Sorted => SortedDocValuesField::new("dv", BytesRef::<Vec<u8>>::new()).into(),
    DocValuesType::Numeric => NumericDocValuesField::new("dv", 0).into(),
    DocValuesType::SortedNumeric => SortedNumericDocValuesField::new("dv", 0).into(),
    _ => unreachable!(),
  };
  let mut document = Document::new();
  document.add(id);
  document.add(field);

  // Keep expected strings and i64 values in separate vectors.
  let mut strings = Vec::new();
  let mut numbers = Vec::new();
  let iw = RandomIndexWriter::with_config(&mut random, d.clone(), iw_config);
  for i in 0..n_docs {
    let [Fields::NumericDocValues(id), field] = (&mut document).into_iter().into_slice() else {
      unreachable!()
    };
    id.set_long_value(i64::from(i))?;
    match ty {
      DocValuesType::Sorted | DocValuesType::Binary => {
        let value = loop {
          let value = TestUtil::random_simple_string_with_len(&mut random, 20);
          if !value.is_empty() {
            break value;
          }
        };
        let bytes = BytesRef::<Vec<u8>>::from_string(&value);
        match field {
          Fields::SortedDocValues(f) => f.set_bytes_value(bytes)?,
          Fields::BinaryDocValues(f) => f.set_bytes_value(bytes)?,
          _ => unreachable!(),
        }
        strings.push(value);
      },
      DocValuesType::Numeric | DocValuesType::SortedNumeric => {
        let bits_per_value = random.random_range(1..=31); // keep it an int
        let value = i64::from(random.random_range(0..PackedInts::max_value(bits_per_value) as i32));
        match field {
          Fields::NumericDocValues(f) => f.set_long_value(value)?,
          Fields::SortedNumericDocValues(f) => f.set_long_value(value)?,
          _ => unreachable!(),
        }
        numbers.push(value);
      },
      _ => unreachable!(),
    }
    iw.add_document(&mut random, &mut document)?;
    if random.random::<bool>() && i % 10 == 9 {
      iw.commit(&mut random)?;
    }
  }
  iw.close(&mut random)?;
  let rd = directory_reader::open(d.clone())?;
  let searcher = IndexSearcher::new(rd.get_context()?)?;
  for leaf in searcher.get_leaf_contexts()? {
    let mut ids = LongFieldSource::new("id").get_values(&searcher, leaf)?;
    let max_doc = leaf.reader().max_doc()?;

    // Select the concrete FunctionValues once per leaf.
    match ty {
      DocValuesType::Binary | DocValuesType::Sorted => {
        let vs = BytesRefFieldSource::new("dv");
        match vs.get_values(&searcher, leaf)? {
          BytesRefFieldValues::Binary(values) => {
            check_strings(&mut ids, values, max_doc, &strings, ty)?
          },
          BytesRefFieldValues::Sorted(values) => {
            check_strings(&mut ids, values, max_doc, &strings, ty)?
          },
        }
      },
      DocValuesType::Numeric => {
        let vs = LongFieldSource::new("dv");
        check_numbers(&mut ids, vs.get_values(&searcher, leaf)?, max_doc, &numbers)?;
      },
      DocValuesType::SortedNumeric => {
        // We index only one value per document, so MIN and MAX should work the same way.
        let selector = if random.random() {
          SortedNumericSelectorType::Min
        } else {
          SortedNumericSelectorType::Max
        };
        let vs = MultiValuedLongFieldSource::new("dv", selector);
        check_numbers(&mut ids, vs.get_values(&searcher, leaf)?, max_doc, &numbers)?;
      },
      _ => unreachable!(),
    }
  }
  searcher.get_index_reader().close()?;
  d.close()?;
  Ok(())
}

fn check_strings<I: FunctionValues, V: FunctionValues<Object = String>>(
  ids: &mut I,
  mut values: V,
  max_doc: i32,
  vals: &[String],
  ty: DocValuesType,
) -> Result<()> {
  let mut bytes = BytesRefBuilder::new();
  for i in 0..max_doc {
    assert!(values.exists(i)?);
    assert!(values.object_val(i)?.is_some());
    let expected = &vals[ids.int_val(i)? as usize];
    if ty == DocValuesType::Sorted {
      values.ord_val(i)?; // Ordinal lookup must succeed.
      assert!(values.num_ord()? >= 1);
    }
    // Sorted values also run all the binary field checks below.
    assert_eq!(Some(expected.as_str()), values.object_val(i)?.as_deref());
    assert_eq!(Some(expected.as_str()), values.str_val(i)?.as_deref());
    assert_eq!(Some(expected.as_str()), values.object_val(i)?.as_deref());
    assert_eq!(Some(expected.as_str()), values.str_val(i)?.as_deref());
    assert!(values.bytes_val(i, &mut bytes)?);
    assert_eq!(expected.as_bytes(), bytes.get_bytes_ref().as_byte_slice());
  }
  Ok(())
}

fn check_numbers<I: FunctionValues, V: FunctionValues<Object = i64>>(
  ids: &mut I,
  mut values: V,
  max_doc: i32,
  vals: &[i64],
) -> Result<()> {
  let mut bytes = BytesRefBuilder::new();
  for i in 0..max_doc {
    assert!(values.exists(i)?);
    assert!(values.object_val(i)?.is_some());
    assert!(values.bytes_val(i, &mut bytes)?);
    let expected = vals[ids.int_val(i)? as usize];
    assert_eq!(expected, values.long_val(i)?);
  }
  Ok(())
}

#[test]
fn test() -> Result<()> {
  for ty in [
    DocValuesType::Numeric,
    DocValuesType::Binary,
    DocValuesType::Sorted,
    DocValuesType::SortedNumeric,
  ] {
    test_type(ty)?;
  }
  Ok(())
}
