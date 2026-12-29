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

use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::TokenStream;
use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::document::text_field::TextField;
use crate::core::index::bytes_ref::BytesRef;
use crate::core::index::directory_reader;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::index_writer_config::IndexWriterConfig;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::store::directory::{DirEnum, MaybeNrtDirEnum};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, SIMPLE};
use crate::test_framework::core::search::similarity::{SearchSimilarity, search_similarity};
use crate::test_framework::core::store::mock_directory_wrapper::MockDirectoryWrapper;
use crate::test_framework::core::util::english::English;
use crate::test_framework::core::util::lucene_test_case::{
  DirectoryImpl, get_only_leaf_reader, new_directory_impl, new_searcher_with_similarity, random,
};
use crate::test_framework::core::util::{DefaultCRReader, DefaultIndexSearchLR};
use rand::Rng;
use std::sync::Arc;

const PAYLOAD_FIELD: [u8; 1] = [1];
const PAYLOAD_MULTI_FIELD1: [u8; 1] = [2];
const PAYLOAD_MULTI_FIELD2: [u8; 1] = [4];

pub(super) struct PayloadHelper {
  reader: DefaultCRReader,
}

impl PayloadHelper {
  pub(super) const NO_PAYLOAD_FIELD: &str = "noPayloadField";
  pub(super) const MULTI_FIELD: &str = "multiField";
  pub(super) const FIELD: &str = "field";
}

struct PayloadAnalyzer {
  stored_value: AnalyzerStoredValue,
}

impl PayloadAnalyzer {
  fn new() -> Self {
    Self {
      stored_value: AnalyzerStoredValue::per_field(),
    }
  }
}

impl Analyzer for PayloadAnalyzer {
  fn create_components(&self, field_name: &str) -> Result<TokenStreamComponents> {
    let tokenizer = MockTokenizer::with_default_max_token_length(random(), SIMPLE.clone(), true);
    let filter = PayloadFilter::new(tokenizer, field_name);
    Ok(TokenStreamComponents::new(
      Box::new(filter) as Box<dyn TokenStream<Attrs = Attributes> + Send + Sync>,
      None,
    ))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

crate::impl_analyzer_close!(PayloadAnalyzer);

struct PayloadFilter<TS> {
  token_filter_base: TokenFilterBase<TS>,
  field_name: String,
  num_seen: i32,
}

impl<TS: TokenStream<Attrs = Attributes>> PayloadFilter<TS> {
  fn new(mut input: TS, field_name: &str) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::Payload]);
    Self {
      token_filter_base: TokenFilterBase::new(input),
      field_name: field_name.to_owned(),
      num_seen: 0,
    }
  }
}

impl<TS: TokenStream<Attrs = Attributes>> TokenStream for PayloadFilter<TS> {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    if self.token_filter_base.input.increment_token()? {
      if self.field_name == PayloadHelper::FIELD {
        self
          .get_attribute_source_mut()
          .set_payload(Some(BytesRef::from_bytes(PAYLOAD_FIELD.to_vec())))?;
      } else if self.field_name == PayloadHelper::MULTI_FIELD {
        let payload = if self.num_seen % 2 == 0 {
          PAYLOAD_MULTI_FIELD1
        } else {
          PAYLOAD_MULTI_FIELD2
        };
        self
          .get_attribute_source_mut()
          .set_payload(Some(BytesRef::from_bytes(payload.to_vec())))?;
        self.num_seen += 1;
      }
      Ok(true)
    } else {
      Ok(false)
    }
  }

  fn reset(&mut self) -> Result<()> {
    self.token_filter_base.reset()?;
    self.num_seen = 0;
    Ok(())
  }

  fn end(&mut self) -> Result<()> {
    self.token_filter_base.end()
  }

  fn set_reader(&mut self, reader: ReaderEnum) -> Result<()> {
    self.token_filter_base.set_reader(reader)
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    self.token_filter_base.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.token_filter_base.get_attribute_source_mut()
  }
}

impl<TS: TokenStream<Attrs = Attributes>> Closeable for PayloadFilter<TS> {
  fn close(&mut self) -> Result<()> {
    self.token_filter_base.close()
  }
}

impl<TS: TokenStream<Attrs = Attributes>> TokenFilter for PayloadFilter<TS> {}

impl PayloadHelper {
  /// Creates a RAM-resident directory and adds `num_docs` documents using
  /// `PayloadAnalyzer`. Each document contains the number from
  /// `English::int_to_english` once in `field`, twice in `multiField`, and
  /// once in the control field `noPayloadField` without payloads.
  ///
  /// Returns the fixture and a searcher using the supplied `similarity`.
  // TODO: randomize
  pub(super) fn set_up<R: Rng + ?Sized, SIM: Similarity>(
    random: &mut R,
    similarity: Arc<SIM>,
    num_docs: i32,
  ) -> Result<(Self, DefaultIndexSearchLR<SearchSimilarity>)> {
    let directory = new_directory_impl(random, DirectoryImpl::ByteBuffersDirectory)?;
    let directory = MockDirectoryWrapper::new(random, MaybeNrtDirEnum::Raw(directory));
    let directory = Arc::new(DirEnum::B(directory));
    let analyzer: Box<dyn Analyzer> = Box::new(PayloadAnalyzer::new());

    // TODO: randomize this
    let writer = IndexWriter::new(directory, IndexWriterConfig::with_analyzer(analyzer)?)?;
    // Leave writer diagnostics disabled.
    for i in 0..num_docs {
      let mut doc = Document::new();
      let text = English::int_to_english(i);
      doc.add(TextField::from_string(
        Self::FIELD,
        text.as_str(),
        Store::Yes,
      )?);
      doc.add(TextField::from_string(
        Self::MULTI_FIELD,
        format!("{text}  {text}"),
        Store::Yes,
      )?);
      doc.add(TextField::from_string(
        Self::NO_PAYLOAD_FIELD,
        text,
        Store::Yes,
      )?);
      writer.add_document_with_similarity(doc, similarity.as_ref())?;
    }
    writer.force_merge(1)?;
    let reader = directory_reader::open_from_writer(&writer)?;
    writer.close()?;

    let searcher = new_searcher_with_similarity(
      random,
      get_only_leaf_reader(&reader)?,
      search_similarity(similarity),
    )?;
    Ok((Self { reader }, searcher))
  }

  pub(super) fn tear_down(&self) -> Result<()> {
    self.reader.close()
  }
}
