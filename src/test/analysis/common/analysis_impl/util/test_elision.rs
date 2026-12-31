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
use crate::analysis::common::analysis_impl::core::keyword_tokenizer::KeywordTokenizer;
use crate::analysis::common::analysis_impl::fr::french_analyzer::DEFAULT_ARTICLES;
use crate::analysis::common::analysis_impl::util::elision_filter::ElisionFilter;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::reader::StringReader;
use crate::core::analysis::standard::standard_tokenizer::StandardTokenizer;
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::Attributes;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  check_one_term, new_attribute_factory,
};
use crate::test_framework::core::util::lucene_test_case::random;
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestElision;

#[test]
fn test_elision() -> Result<()> {
  let test = "Plop, juste pour voir l'embrouille avec O'brian. M'enfin.";
  let mut tokenizer = StandardTokenizer::with_att(new_attribute_factory()?);
  tokenizer.set_reader(StringReader::new(test).into())?;
  let mut articles = CharArraySet::new(false);
  articles.add_all(["l", "M"]);
  let stream = ElisionFilter::new(tokenizer, Arc::new(articles));
  let tas = filter(stream)?;
  assert_eq!("embrouille", tas[4]);
  assert_eq!("O'brian", tas[6]);
  assert_eq!("enfin", tas[7]);
  Ok(())
}

fn filter<T: TokenStream>(mut filter: T) -> Result<Vec<String>> {
  let mut tas = Vec::new();
  filter.reset()?;
  while filter.increment_token()? {
    let (len, buffer) = filter.get_attribute_source().char_term_buffer()?;
    tas.push(buffer[..len].iter().collect());
  }
  filter.end()?;
  filter.close()?;
  Ok(tas)
}

#[test]
fn test_empty_term() -> Result<()> {
  struct ElisionAnalyzer(AnalyzerStoredValue);
  impl Analyzer for ElisionAnalyzer {
    fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
      let tokenizer = KeywordTokenizer::new()?;
      let stream: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> =
        Box::new(ElisionFilter::new(tokenizer, Arc::clone(&DEFAULT_ARTICLES)));
      Ok(TokenStreamComponents::new(stream, None))
    }
    fn stored_value(&self) -> &AnalyzerStoredValue {
      &self.0
    }
  }
  impl Closeable for ElisionAnalyzer {
    fn close(&mut self) -> Result<()> {
      self.0.close()
    }
  }
  let mut a = ElisionAnalyzer(AnalyzerStoredValue::new());
  check_one_term(&mut random(), &a, "", "")?;
  a.close()
}
