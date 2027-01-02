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
use super::solr_synonym_parser::SolrSynonymParser;
use super::synonym_map::{Parser, SynonymMap};
use super::wordnet_synonym_parser::WordnetSynonymParser;
use crate::analysis::common::analysis_impl::cjk::cjk_analyzer::CJKAnalyzer;
use crate::analysis::common::analysis_impl::classic::classic_analyzer::ClassicAnalyzer;
use crate::analysis::common::analysis_impl::classic::classic_tokenizer_factory::ClassicTokenizerFactory;
use crate::analysis::common::analysis_impl::core::keyword_analyzer::KeywordAnalyzer;
use crate::analysis::common::analysis_impl::core::keyword_tokenizer_factory::KeywordTokenizerFactory;
use crate::analysis::common::analysis_impl::core::letter_tokenizer_factory::LetterTokenizerFactory;
use crate::analysis::common::analysis_impl::core::simple_analyzer::SimpleAnalyzer;
use crate::analysis::common::analysis_impl::core::unicode_whitespace_analyzer::UnicodeWhitespaceAnalyzer;
use crate::analysis::common::analysis_impl::core::whitespace_analyzer::WhitespaceAnalyzer;
use crate::analysis::common::analysis_impl::core::whitespace_tokenizer::WhitespaceTokenizer;
use crate::analysis::common::analysis_impl::core::whitespace_tokenizer_factory::WhitespaceTokenizerFactory;
use crate::analysis::common::analysis_impl::email::uax29_url_email_analyzer::UAX29URLEmailAnalyzer;
use crate::analysis::common::analysis_impl::email::uax29_url_email_tokenizer_factory::UAX29URLEmailTokenizerFactory;
use crate::analysis::common::analysis_impl::en::english_analyzer::EnglishAnalyzer;
use crate::analysis::common::analysis_impl::ngram::edge_n_gram_tokenizer_factory::EdgeNGramTokenizerFactory;
use crate::analysis::common::analysis_impl::ngram::n_gram_tokenizer_factory::NGramTokenizerFactory;
use crate::analysis::common::analysis_impl::path::path_hierarchy_tokenizer_factory::PathHierarchyTokenizerFactory;
use crate::analysis::common::analysis_impl::pattern::pattern_tokenizer_factory::PatternTokenizerFactory;
use crate::analysis::common::analysis_impl::pattern::simple_pattern_split_tokenizer_factory::SimplePatternSplitTokenizerFactory;
use crate::analysis::common::analysis_impl::pattern::simple_pattern_tokenizer_factory::SimplePatternTokenizerFactory;
use crate::analysis::common::analysis_impl::shingle::shingle_analyzer_wrapper::ShingleAnalyzerWrapper;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::lower_case_filter::LowerCaseFilter;
use crate::core::analysis::standard::standard_analyzer::StandardAnalyzer;
use crate::core::analysis::standard::standard_tokenizer_factory::StandardTokenizerFactory;
use crate::core::analysis::token_stream::{AnalyzerTokenStreams, TokenStream};
use crate::core::analysis::tokenizer_factory::TokenizerFactory;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::core::util::resource_loader::ResourceLoader;
use std::collections::HashMap;

/// Rule settings shared by both synonym factories. Parsing the configuration consumes the
/// arguments. Loading resources later builds a single map for all streams.
#[derive(Debug)]
pub(super) struct SynonymConfig {
  pub(super) ignore_case: bool,
  tokenizer_factory: Option<String>,
  synonyms: String,
  format: Option<String>,
  expand: bool,
  analyzer_name: Option<String>,
  pub(super) tok_args: HashMap<String, String>,
}

impl SynonymConfig {
  /// Separates synonym settings from the options for an optional rule tokenizer. An explicit
  /// analyzer supplies its own tokenizer, so the two settings are mutually exclusive.
  pub(super) fn new(
    base: &AbstractAnalysisFactory,
    args: &mut HashMap<String, String>,
  ) -> Result<Self> {
    let ignore_case = AbstractAnalysisFactory::get_boolean(args, "ignoreCase", false);
    let synonyms = AbstractAnalysisFactory::require(args, "synonyms")?;
    let format = args.remove("format");
    let expand = AbstractAnalysisFactory::get_boolean(args, "expand", true);
    let analyzer_name = args.remove("analyzer");
    let tokenizer_factory = args.remove("tokenizerFactory");
    if let (Some(analyzer), Some(factory)) = (&analyzer_name, &tokenizer_factory) {
      return Err(LuceneError::illegal_argument(format!(
        "Analyzer and TokenizerFactory can't be specified both: {analyzer} and {factory}"
      )));
    }
    let mut tok_args = HashMap::new();
    // Forward the match version and all remaining options. Accept both plain keys and keys
    // qualified with `tokenizerFactory.`.
    if tokenizer_factory.is_some() {
      tok_args.insert(
        AbstractAnalysisFactory::LUCENE_MATCH_VERSION_PARAM.to_owned(),
        base.get_lucene_match_version().to_string(),
      );
      for (key, value) in args.drain() {
        let key = key
          .strip_prefix("tokenizerFactory.")
          .map(str::to_owned)
          .unwrap_or(key);
        tok_args.insert(key, value);
      }
    }
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self {
      ignore_case,
      tokenizer_factory,
      synonyms,
      format,
      expand,
      analyzer_name,
      tok_args,
    })
  }

  /// Selects the configured tokenizer or analyzer for the rule files. The default splits rules on
  /// whitespace.
  pub(super) fn inform<L: ResourceLoader + ?Sized>(&mut self, loader: &L) -> Result<SynonymMap> {
    if let Some(name) = self.tokenizer_factory.take() {
      return self.load_tokenizer_factory(loader, &name);
    }
    if let Some(name) = self.analyzer_name.as_deref() {
      return self.load_analyzer(loader, name);
    }
    self.read_with_tokenizer(loader, WhitespaceTokenizer::new)
  }

  /// Wraps a tokenizer in a rule analyzer that lowercases tokens when `ignoreCase` is enabled.
  pub(super) fn read_with_tokenizer<L, F, T>(&self, loader: &L, create: F) -> Result<SynonymMap>
  where
    L: ResourceLoader + ?Sized,
    F: Fn() -> Result<T> + Send + Sync,
    T: TokenStream<Attrs = Attributes> + Send + Sync + 'static,
  {
    self.read_with_analyzer(
      loader,
      RuleAnalyzer {
        create,
        ignore_case: self.ignore_case,
        stored: AnalyzerStoredValue::new(),
      },
    )
  }

  /// Uses the supplied analyzer as configured, then closes it even if parsing fails.
  pub(super) fn read_with_analyzer<L: ResourceLoader + ?Sized, A: Analyzer>(
    &self,
    loader: &L,
    mut analyzer: A,
  ) -> Result<SynonymMap> {
    let mut result = (|| {
      // Both built-in parsers deduplicate outputs. Expansion is configured independently.
      let format = self.format.as_deref().unwrap_or("solr");
      if format == "solr" || format == "org.apache.lucene.analysis.synonym.SolrSynonymParser" {
        self.load_synonyms(
          loader,
          SolrSynonymParser::new(true, self.expand, &analyzer)?,
        )
      } else if format == "wordnet"
        || format == "org.apache.lucene.analysis.synonym.WordnetSynonymParser"
      {
        self.load_synonyms(
          loader,
          WordnetSynonymParser::new(true, self.expand, &analyzer)?,
        )
      } else {
        Err(LuceneError::illegal_argument(format!(
          "Unknown synonym parser: {format}"
        )))
      }
    })();
    // Keep the loading failure as the primary error when closing the analyzer also fails.
    if let Err(close) = analyzer.close() {
      if let Err(err) = &mut result {
        err.add_suppressed(close);
      } else {
        return Err(close);
      }
    }
    // Report malformed rules as a resource read failure while retaining the original parse error.
    result.map_err(|e| {
      if matches!(e.kind(), LuceneErrorKind::Parse { .. }) {
        LuceneError::io(std::io::Error::new(
          std::io::ErrorKind::InvalidData,
          SynonymParseError(e),
        ))
      } else {
        e
      }
    })
  }

  /// Feeds each file to the same parser in configuration order, then builds the combined map
  /// once.
  pub(super) fn load_synonyms<L: ResourceLoader + ?Sized, P: Parser>(
    &self,
    loader: &L,
    mut parser: P,
  ) -> Result<SynonymMap> {
    for file in AbstractAnalysisFactory::split_file_names(&self.synonyms) {
      parser.parse(loader.open_resource(&file)?)?;
    }
    parser.build()
  }

  // Resolve supported fully qualified tokenizer names once while loading the rules.
  fn load_tokenizer_factory<L: ResourceLoader + ?Sized>(
    &mut self,
    loader: &L,
    name: &str,
  ) -> Result<SynonymMap> {
    match name {
      "org.apache.lucene.analysis.standard.StandardTokenizerFactory" => {
        let factory = StandardTokenizerFactory::new(&mut self.tok_args)?;
        self.read_with_tokenizer(loader, || factory.create())
      },
      "org.apache.lucene.analysis.core.WhitespaceTokenizerFactory" => {
        let factory = WhitespaceTokenizerFactory::new(&mut self.tok_args)?;
        self.read_with_tokenizer(loader, || factory.create())
      },
      "org.apache.lucene.analysis.core.KeywordTokenizerFactory" => {
        let factory = KeywordTokenizerFactory::new(&mut self.tok_args)?;
        self.read_with_tokenizer(loader, || factory.create())
      },
      "org.apache.lucene.analysis.core.LetterTokenizerFactory" => {
        let factory = LetterTokenizerFactory::new(&mut self.tok_args)?;
        self.read_with_tokenizer(loader, || factory.create())
      },
      "org.apache.lucene.analysis.classic.ClassicTokenizerFactory" => {
        let factory = ClassicTokenizerFactory::new(&mut self.tok_args)?;
        self.read_with_tokenizer(loader, || factory.create())
      },
      "org.apache.lucene.analysis.email.UAX29URLEmailTokenizerFactory" => {
        let factory = UAX29URLEmailTokenizerFactory::new(&mut self.tok_args)?;
        self.read_with_tokenizer(loader, || factory.create())
      },
      "org.apache.lucene.analysis.pattern.PatternTokenizerFactory" => {
        let factory = PatternTokenizerFactory::new(&mut self.tok_args)?;
        self.read_with_tokenizer(loader, || factory.create())
      },
      "org.apache.lucene.analysis.pattern.SimplePatternTokenizerFactory" => {
        let factory = SimplePatternTokenizerFactory::new(&mut self.tok_args)?;
        self.read_with_tokenizer(loader, || factory.create())
      },
      "org.apache.lucene.analysis.pattern.SimplePatternSplitTokenizerFactory" => {
        let factory = SimplePatternSplitTokenizerFactory::new(&mut self.tok_args)?;
        self.read_with_tokenizer(loader, || factory.create())
      },
      "org.apache.lucene.analysis.ngram.NGramTokenizerFactory" => {
        let factory = NGramTokenizerFactory::new(&mut self.tok_args)?;
        self.read_with_tokenizer(loader, || factory.create())
      },
      "org.apache.lucene.analysis.ngram.EdgeNGramTokenizerFactory" => {
        let factory = EdgeNGramTokenizerFactory::new(&mut self.tok_args)?;
        self.read_with_tokenizer(loader, || factory.create())
      },
      "org.apache.lucene.analysis.path.PathHierarchyTokenizerFactory" => {
        // The direction option selects a concrete path tokenizer. Both variants feed the same
        // rule parser.
        let mut args = std::mem::take(&mut self.tok_args);
        PathHierarchyTokenizerFactory::with_factory(
          &mut args,
          |factory| self.read_with_tokenizer(loader, || factory.create()),
          |factory| self.read_with_tokenizer(loader, || factory.create()),
        )
      },
      _ => Err(LuceneError::illegal_argument(format!(
        "Unknown tokenizer factory: {name}"
      ))),
    }
  }

  // Run a named analyzer with its own filters. Only the tokenizer-based path adds a separate
  // lowercase filter.
  fn load_analyzer<L: ResourceLoader + ?Sized>(
    &self,
    loader: &L,
    name: &str,
  ) -> Result<SynonymMap> {
    match name {
      "org.apache.lucene.analysis.cjk.CJKAnalyzer" => {
        self.read_with_analyzer(loader, CJKAnalyzer::new())
      },
      "org.apache.lucene.analysis.en.EnglishAnalyzer" => {
        self.read_with_analyzer(loader, EnglishAnalyzer::new())
      },
      "org.apache.lucene.analysis.core.UnicodeWhitespaceAnalyzer" => {
        self.read_with_analyzer(loader, UnicodeWhitespaceAnalyzer::new())
      },
      "org.apache.lucene.analysis.shingle.ShingleAnalyzerWrapper" => {
        self.read_with_analyzer(loader, ShingleAnalyzerWrapper::with_defaults()?)
      },
      "org.apache.lucene.analysis.core.WhitespaceAnalyzer" => {
        self.read_with_analyzer(loader, WhitespaceAnalyzer::new())
      },
      "org.apache.lucene.analysis.core.KeywordAnalyzer" => {
        self.read_with_analyzer(loader, KeywordAnalyzer::new())
      },
      "org.apache.lucene.analysis.core.SimpleAnalyzer" => {
        self.read_with_analyzer(loader, SimpleAnalyzer::new())
      },
      "org.apache.lucene.analysis.standard.StandardAnalyzer" => {
        self.read_with_analyzer(loader, StandardAnalyzer::new())
      },
      "org.apache.lucene.analysis.classic.ClassicAnalyzer" => {
        self.read_with_analyzer(loader, ClassicAnalyzer::new())
      },
      "org.apache.lucene.analysis.email.UAX29URLEmailAnalyzer" => {
        self.read_with_analyzer(loader, UAX29URLEmailAnalyzer::new())
      },
      _ => Err(LuceneError::illegal_argument(format!(
        "Unknown analyzer: {name}"
      ))),
    }
  }
}

#[derive(Debug, thiserror::Error)]
#[error("Error parsing synonyms file: {0}")]
struct SynonymParseError(#[source] LuceneError);

struct RuleAnalyzer<F> {
  create: F,
  ignore_case: bool,
  stored: AnalyzerStoredValue,
}

impl<F, T> Analyzer for RuleAnalyzer<F>
where
  F: Fn() -> Result<T> + Send + Sync,
  T: TokenStream<Attrs = Attributes> + Send + Sync + 'static,
{
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let tokenizer = (self.create)()?;
    let stream = if self.ignore_case {
      AnalyzerTokenStreams::Custom(Box::new(LowerCaseFilter::new(tokenizer)))
    } else {
      AnalyzerTokenStreams::Custom(Box::new(tokenizer))
    };
    Ok(TokenStreamComponents::new(stream, None))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored
  }
}

impl<F> Closeable for RuleAnalyzer<F> {
  fn close(&mut self) -> Result<()> {
    self.stored.close()
  }
}
