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
use super::dl4j_model_reader::Dl4jModelReader;
use super::word2vec_synonym_provider::Word2VecSynonymProvider;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::resource_loader::ResourceLoader;
use parking_lot::RwLock;
use std::collections::HashMap;
use std::io::Read;
use std::sync::{Arc, LazyLock};

/// Archive formats understood by the Word2Vec provider factory.
#[derive(Debug, Clone, Copy)]
pub enum Word2VecSupportedFormats {
  /// Deeplearning4j ZIP archive containing a `syn0` entry.
  DL4J,
}

static WORD2VEC_SYNONYM_PROVIDERS: LazyLock<RwLock<HashMap<String, Arc<Word2VecSynonymProvider>>>> =
  LazyLock::new(|| RwLock::new(HashMap::new()));

/// Shares Word2Vec providers across factories. The cache key is the model resource name alone, so
/// loaders using the same name should resolve it to the same model.
pub struct Word2VecSynonymProviderFactory;
impl Word2VecSynonymProviderFactory {
  /// Reuses a cached provider or loads the model, builds its graph and caches the result. A
  /// loading error leaves the new provider out of the cache.
  pub fn get_synonym_provider<L: ResourceLoader + ?Sized>(
    loader: &L,
    model_file_name: &str,
    format: Word2VecSupportedFormats,
  ) -> Result<Arc<Word2VecSynonymProvider>> {
    if let Some(provider) = WORD2VEC_SYNONYM_PROVIDERS.read().get(model_file_name) {
      return Ok(provider.clone());
    }
    // Release the read lock before doing I/O or building the graph. Concurrent misses can build
    // separate providers for the same name.
    let stream = loader.open_resource(model_file_name)?;
    let mut reader = Self::get_model_reader(format, stream);
    let synonym_provider = Arc::new(Word2VecSynonymProvider::new(reader.read()?)?);
    reader.close()?;
    WORD2VEC_SYNONYM_PROVIDERS
      .write()
      .insert(model_file_name.to_owned(), synonym_provider.clone());
    Ok(synonym_provider)
  }

  fn get_model_reader<R: Read>(format: Word2VecSupportedFormats, stream: R) -> Dl4jModelReader<R> {
    let Word2VecSupportedFormats::DL4J = format;
    Dl4jModelReader::new(stream)
  }
}
