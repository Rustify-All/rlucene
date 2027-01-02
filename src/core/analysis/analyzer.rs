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
use crate::analysis::common::analysis_impl::cjk::cjk_analyzer::CJKAnalyzer;
use crate::analysis::common::analysis_impl::classic::classic_analyzer::ClassicAnalyzer;
use crate::analysis::common::analysis_impl::core::keyword_analyzer::KeywordAnalyzer;
use crate::analysis::common::analysis_impl::core::simple_analyzer::SimpleAnalyzer;
use crate::analysis::common::analysis_impl::core::stop_analyzer::StopAnalyzer;
use crate::analysis::common::analysis_impl::core::unicode_whitespace_analyzer::UnicodeWhitespaceAnalyzer;
use crate::analysis::common::analysis_impl::core::whitespace_analyzer::WhitespaceAnalyzer;
use crate::analysis::common::analysis_impl::email::uax29_url_email_analyzer::UAX29URLEmailAnalyzer;
use crate::analysis::common::analysis_impl::en::english_analyzer::EnglishAnalyzer;
use crate::core::analysis::reader::{Reader, ReaderEnum, StringReader};
use crate::core::analysis::reusable_string_reader::ReusableStringReader;
use crate::core::analysis::standard::standard_analyzer::StandardAnalyzer;
use crate::core::analysis::token_stream::{
  AnalyzerTokenStreams, NormalizeTokenStream, TokenStream,
};
use crate::core::index::BytesRef;
use crate::core::util::IOUtils;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::impl_from_for_enum;
#[cfg(test)]
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use parking_lot::{ArcMutexGuard, Mutex, RawMutex};
use std::cell::{RefCell, RefMut};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use thread_local::ThreadLocal;

// Limit the borrowed text copied into each thread's reusable buffer.
// Larger inputs use a separate reader that drops its reference on EOF or close.
const MAX_REUSABLE_TEXT_BYTES: usize = 64 * 1024;

/// Text supplied to an analyzer. Shared variants retain the UTF-8 text
/// without copying it. Borrowed text is copied into reader storage,
/// using a thread-local buffer for inputs up to 64 KiB.
pub enum AnalyzerText<'a> {
  Borrowed(&'a str),
  Shared(Arc<String>),
  /// Shared immutable text with the UTF-8 bytes stored in the `Arc` allocation.
  SharedText(Arc<str>),
}

impl<'a> From<&'a str> for AnalyzerText<'a> {
  fn from(text: &'a str) -> Self {
    Self::Borrowed(text)
  }
}

impl<'a> From<&'a String> for AnalyzerText<'a> {
  fn from(text: &'a String) -> Self {
    Self::Borrowed(text)
  }
}

impl From<Arc<String>> for AnalyzerText<'_> {
  fn from(text: Arc<String>) -> Self {
    Self::Shared(text)
  }
}

/// Stores each thread's reusable analysis components and input buffers.
///
/// Choose [global](Self::global) reuse if every field uses the same chain.
/// Use [per-field](Self::per_field) reuse when the analyzer selects different
/// components for different fields.
pub struct AnalyzerStoredValue {
  // Closing the analyzer clears the caches and disables further access by reuse strategies.
  reuse_strategy: ReuseStrategyFactory,
  closed: bool,
  stored_value: ThreadLocal<RefCell<ReuseStrategyEnum>>,
  /// Internal reader storage used only by [`Analyzer::token_stream_from_text`].
  text_buffers: ThreadLocal<RefCell<Arc<String>>>,
}

impl AnalyzerStoredValue {
  /// Creates the default state, reusing one set of components per thread across
  /// calls to [`Analyzer::token_stream`].
  pub fn new() -> Self {
    Self::global()
  }

  /// Reuses the same components for every field on the current thread.
  pub fn global() -> Self {
    Self::with_factory(ReuseStrategyFactory::Global)
  }

  /// Maintains a separate set of components for each field name on each thread.
  pub fn per_field() -> Self {
    Self::with_factory(ReuseStrategyFactory::PerField)
  }

  /// Creates an independent cache with another analyzer's reuse policy.
  /// A delegating strategy binds its fallback when adopted by a different owner.
  pub fn with_reuse_strategy(strategy: &dyn AnalyzerReuseStrategy) -> Self {
    Self::with_factory(strategy.fallback_strategy())
  }

  pub(super) fn with_factory(factory: ReuseStrategyFactory) -> Self {
    Self {
      reuse_strategy: factory,
      closed: false,
      stored_value: ThreadLocal::new(),
      text_buffers: ThreadLocal::new(),
    }
  }

  /// Gets or initializes the current thread's strategy. Access after close
  /// returns an already-closed error.
  fn get(&self) -> Result<&RefCell<ReuseStrategyEnum>> {
    if self.closed {
      return Err(LuceneError::already_closed("this Analyzer is closed"));
    }
    let reuse_strategy = &self.reuse_strategy;
    Ok(
      self
        .stored_value
        .get_or(|| RefCell::new(reuse_strategy.new_reuse_strategy())),
    )
  }

  /// Returns the reuse state, or an already-closed error after this analyzer is closed.
  pub fn reuse_strategy(&self) -> Result<RefMut<'_, ReuseStrategyEnum>> {
    Ok(self.get()?.borrow_mut())
  }

  // The component owner has already checked that its cache is open.
  fn reader_for_text(&self, text: AnalyzerText<'_>) -> ReaderEnum {
    let text = match text {
      AnalyzerText::Shared(text) => return ReaderEnum::from(text),
      AnalyzerText::SharedText(text) => {
        return ReaderEnum::SharedText(StringReader {
          source: Some(text),
          next: 0,
        });
      },
      AnalyzerText::Borrowed(text) => text,
    };
    if text.len() > MAX_REUSABLE_TEXT_BYTES {
      return ReaderEnum::from(text);
    }
    let mut buffer = self
      .text_buffers
      .get_or(|| RefCell::new(Arc::new(String::new())))
      .borrow_mut();
    if let Some(value) = Arc::get_mut(&mut buffer) {
      value.clear();
      if value.capacity() < text.len() {
        let capacity = text.len().max(
          value
            .capacity()
            .saturating_mul(2)
            .min(MAX_REUSABLE_TEXT_BYTES),
        );
        value.reserve_exact(capacity);
      }
      value.push_str(text);
    } else {
      // A reader or its clone still owns the previous text. Do not copy it
      // before replacing it, or change the contents visible to that reader.
      *buffer = Arc::new(text.to_owned());
    }
    ReaderEnum::from(Arc::clone(&buffer))
  }

  /// Frees the persistent resources used by this analyzer.
  pub fn close(&mut self) -> Result<()> {
    if !self.closed {
      self.stored_value.clear();
      self.text_buffers.clear();
      self.closed = true;
    }
    Ok(())
  }
}

impl Default for AnalyzerStoredValue {
  fn default() -> Self {
    Self::new()
  }
}

#[macro_export]
macro_rules! impl_analyzer_close {
  ($analyzer:ty) => {
    impl $crate::core::util::close::Closeable for $analyzer {
      fn close(&mut self) -> $crate::core::util::error::lucene_error::Result<()> {
        self.stored_value.close()
      }
    }

    impl Drop for $analyzer {
      fn drop(&mut self) {
        let _ = $crate::core::util::close::Closeable::close(self);
      }
    }
  };
}

/// Determines how an analyzer creates a cache on each thread.
#[derive(Clone, Copy)]
pub enum ReuseStrategyFactory {
  Global,
  PerField,
}

impl ReuseStrategyFactory {
  fn new_reuse_strategy(&self) -> ReuseStrategyEnum {
    match self {
      ReuseStrategyFactory::Global => ReuseStrategyEnum::Global(Box::default()),
      ReuseStrategyFactory::PerField => {
        ReuseStrategyEnum::PerField(PerFieldReuseStrategy::default())
      },
    }
  }
}

/// Builds token streams to analyze text, defining how to extract index terms.
///
/// Implement [`Self::create_components`] to define the analysis pipeline.
/// [`Self::token_stream`] reuses these [`TokenStreamComponents`] across calls
/// according to the analyzer's [`ReuseStrategy`].
///
/// For example, consider an analyzer that normalizes text with `FooFilter`
/// and stems the result with `BarFilter`. Its two pipelines would be
///
/// ```text
/// create_components   FooTokenizer → FooFilter → BarFilter
/// normalize_from_ts   input stream → FooFilter
/// ```
///
/// Only the normalizing filter is appropriate for partial query terms.
/// See the [analysis module](crate::core::analysis) for more examples.
///
/// An analysis chain can specialize in a language or domain. Examples include
/// morphological analysis of Japanese, word segmentation for Simplified
/// Chinese, dictionary-based lemmatization or algorithmic stemming for Polish,
/// and phonetic encoding for searches by sound.
///
/// Introduced in Lucene 3.1.
pub trait Analyzer: Closeable + Send + Sync {
  /// Creates the components for `field`, whose contents a reader supplies
  /// to the analysis chain.
  fn create_components(&self, field: &str) -> Result<TokenStreamComponents>;
  /// Wraps the input stream with the normalization filters used by
  /// [`Self::normalize`]. The default returns the stream unchanged.
  fn normalize_from_ts(
    &self,
    _field_name: &str,
    in_: NormalizeTokenStream,
  ) -> Result<NormalizeTokenStream> {
    Ok(in_)
  }

  /// Tokenizes `input` for `field_name` and returns the stream at the end of the chain.
  ///
  /// The first call creates and caches the components with [`Self::create_components`].
  /// Later calls under the same reuse key supply a new reader to the existing source.
  /// Consume the result using the [`TokenStream`] workflow. Closing the analyzer
  /// that owns the components causes subsequent lookups to fail.
  ///
  /// For string input, [`Self::token_stream_from_text`] can reuse reader storage.
  ///
  /// Returns exclusive access to the selected component, independently of the reuse cache.
  /// Drop the returned guard before requesting that same component again.
  fn token_stream(
    &self,
    field_name: &str,
    input: ReaderEnum,
  ) -> Result<ArcMutexGuard<RawMutex, AnalyzerTokenStreams>> {
    token_stream_with_reader(self, field_name, || input)
  }

  /// Analyzes text supplied with `.into()` or an explicit [`AnalyzerText`].
  /// Shared input is retained without copying its contents. Borrowed input
  /// up to 64 KiB is copied into a reusable thread-local buffer; larger borrowed
  /// input uses independent reader storage. A retained reader keeps its own
  /// immutable snapshot in either case.
  ///
  /// The returned stream iterates over the analyzed text for `field_name`.
  /// As in [`Self::token_stream`], the analyzer installs the new reader
  /// on the selected components. Call [`TokenStream::reset`] before
  /// consuming the stream and drop the guard before reuse. A closed
  /// component owner returns an already-closed error.
  fn token_stream_from_text(
    &self,
    field_name: &str,
    text: AnalyzerText<'_>,
  ) -> Result<ArcMutexGuard<RawMutex, AnalyzerTokenStreams>> {
    token_stream_with_reader(self, field_name, || {
      self.stored_value().reader_for_text(text)
    })
  }

  /// Normalizes `text` to the bytes that would represent it in the index.
  ///
  /// Query parsers use this for partial words in wildcard or fuzzy queries,
  /// where tokenization and stemming would be undesirable. First,
  /// [`Self::init_reader_for_normalization`] applies character-level normalization.
  /// Then [`Self::normalize_from_ts`] applies normalizing token filters.
  /// The resulting stream must produce exactly one token. The method
  /// copies its bytes before checking for a second token. An empty stream,
  /// missing term bytes or a second token produces an illegal-state error.
  /// Unexpected I/O errors are attached to an illegal-state error as
  /// suppressed errors.
  fn normalize(&self, field_name: &str, text: &str) -> Result<BytesRef<Vec<u8>>> {
    let result = (|| -> Result<BytesRef<Vec<u8>>> {
      // Apply character filters.
      let mut str_reader = ReusableStringReader::new();
      str_reader.set_value(text);
      let mut reader =
        self.init_reader_for_normalization(field_name, ReaderEnum::ReusedString(str_reader));

      let filtered_result =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<String> {
          let mut buf = ['\0'; 64];
          let mut filtered = String::with_capacity(text.len());
          loop {
            let len = buf.len();
            let read = reader.read_range(&mut buf, 0, len)?;
            if read == -1 {
              break;
            }
            for &ch in &buf[..read as usize] {
              filtered.push(ch);
            }
          }
          Ok(filtered)
        }));
      let close_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| reader.close()));
      let filtered = IOUtils::use_or_suppress_caught_result(filtered_result, close_result)?;

      let att = self.attribute_factory(field_name);
      let length = if text.is_ascii() {
        text.len()
      } else {
        text.chars().map(char::len_utf16).sum()
      };
      let length = i32::try_from(length)
        .map_err(|_| LuceneError::illegal_argument("string UTF-16 length exceeds i32::MAX"))?;
      let mut ts = self.normalize_from_ts(
        field_name,
        StringTokenStream::new(att, filtered, length).into(),
      )?;

      let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
        || -> Result<BytesRef<Vec<u8>>> {
          ts.get_attribute_source_mut()
            .ensure_packed_token_attributes(&[AttributeKey::TermToBytesRef]);
          ts.reset()?;
          if !ts.increment_token()? {
            return Err(LuceneError::illegal_state(format!(
              "expected 1 token but got 0 for analyzer and input \"{}\"",
              text
            )));
          }
          let term_att = ts.get_attribute_source_mut();
          let term = match term_att.get_bytes_ref()? {
            Some(t) => BytesRef::deep_copy_of(t)?,
            None => {
              return Err(LuceneError::illegal_state(format!(
                "CharTermAttribute is missing for analyzer and input \"{}\"",
                text
              )));
            },
          };
          if ts.increment_token()? {
            return Err(LuceneError::illegal_state(format!(
              "expected 1 token but got more for analyzer and input \"{}\"",
              text
            )));
          }
          ts.end()?;
          Ok(term)
        },
      ));
      let close_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ts.close()));
      IOUtils::use_or_suppress_caught_result(result, close_result)
    })();

    match result {
      Err(error) if error.is_io_error() => {
        let mut wrapped = LuceneError::illegal_state("normalization returned an unexpected error");
        wrapped.add_suppressed(error);
        Err(wrapped)
      },
      result => result,
    }
  }

  /// Wraps the original reader in any character filters needed for the field
  /// being indexed. The default returns the reader unchanged.
  fn init_reader(&self, _filed_name: &str, reader: ReaderEnum) -> ReaderEnum {
    reader
  }

  /// Wraps the reader in character filters appropriate for [`Self::normalize`],
  /// typically a subset of those used by [`Self::init_reader`].
  fn init_reader_for_normalization(&self, _filed_name: &str, reader: ReaderEnum) -> ReaderEnum {
    reader
  }

  /// Supplies the attribute source for the single-token stream used in
  /// normalization. The default returns [`Attributes::default`]. An
  /// analyzer can also use this hook when creating its analysis chain.
  fn attribute_factory(&self, _field_name: &str) -> Attributes {
    Attributes::default()
  }
  /// Returns the nonnegative position gap between analyzed values of the
  /// same field. The indexing chain adds it to the position after processing
  /// each value, even when the token stream is empty.
  ///
  /// With the default gap of zero and the usual token position increment of
  /// one, consecutive values can occupy adjacent positions. An exact phrase
  /// query can then match across values.
  fn get_position_increment_gap(&self, _field_name: &str) -> i32 {
    DEFAULT_POSITION_INCREMENT_GAP
  }
  /// Returns the nonnegative offset gap added to the next token for this field.
  /// Like [`Self::get_position_increment_gap`], this separates successive values,
  /// but in offsets. The indexing chain adds it after each analyzed value,
  /// so the next indexed token includes the gap. The default gap is one.
  fn get_offset_gap(&self, _field_name: &str) -> i32 {
    DEFAULT_OFFSET_GAP
  }

  /// Returns the component reuse policy, which can also be adopted by a wrapper.
  fn get_reuse_strategy(&self) -> &dyn AnalyzerReuseStrategy {
    self.stored_value()
  }

  /// Returns the analyzer's storage for the active reuse strategy.
  fn stored_value(&self) -> &AnalyzerStoredValue;

  /// Formats this analyzer when it occurs inside a field-specific wrapper.
  fn fmt_analyzer(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.write_str(std::any::type_name::<Self>())
  }
}
pub const DEFAULT_OFFSET_GAP: i32 = 1;
pub const DEFAULT_POSITION_INCREMENT_GAP: i32 = 0;

// Both tokenStream overloads look up components before preparing the reader.
// A delegating wrapper can own the text buffer while its delegate owns the cache.
fn token_stream_with_reader<A: Analyzer + ?Sized>(
  analyzer: &A,
  field_name: &str,
  input: impl FnOnce() -> ReaderEnum,
) -> Result<ArcMutexGuard<RawMutex, AnalyzerTokenStreams>> {
  let reuse_strategy = analyzer.get_reuse_strategy();
  // Retain the component selected before init_reader. A callback can
  // replace the cached entry while this request is in progress.
  let components = reuse_strategy.get_reusable_components(field_name)?;
  let reader = analyzer.init_reader(field_name, input());
  let mut components = match components {
    Some(components) => components,
    None => {
      let components = analyzer.create_components(field_name)?;
      reuse_strategy.set_reusable_components(field_name, components.clone())?;
      components
    },
  };
  components.set_reader(reader)
}

impl<T> Analyzer for Arc<T>
where
  T: Analyzer + ?Sized,
{
  fn create_components(&self, field: &str) -> Result<TokenStreamComponents> {
    (**self).create_components(field)
  }

  fn normalize_from_ts(
    &self,
    field_name: &str,
    in_: NormalizeTokenStream,
  ) -> Result<NormalizeTokenStream> {
    (**self).normalize_from_ts(field_name, in_)
  }

  fn token_stream(
    &self,
    field_name: &str,
    input: ReaderEnum,
  ) -> Result<ArcMutexGuard<RawMutex, AnalyzerTokenStreams>> {
    (**self).token_stream(field_name, input)
  }

  fn token_stream_from_text(
    &self,
    field_name: &str,
    text: AnalyzerText<'_>,
  ) -> Result<ArcMutexGuard<RawMutex, AnalyzerTokenStreams>> {
    (**self).token_stream_from_text(field_name, text)
  }

  fn normalize(&self, field_name: &str, text: &str) -> Result<BytesRef<Vec<u8>>> {
    (**self).normalize(field_name, text)
  }

  fn init_reader(&self, field_name: &str, reader: ReaderEnum) -> ReaderEnum {
    (**self).init_reader(field_name, reader)
  }

  fn init_reader_for_normalization(&self, field_name: &str, reader: ReaderEnum) -> ReaderEnum {
    (**self).init_reader_for_normalization(field_name, reader)
  }

  fn attribute_factory(&self, field_name: &str) -> Attributes {
    (**self).attribute_factory(field_name)
  }

  fn get_position_increment_gap(&self, field_name: &str) -> i32 {
    (**self).get_position_increment_gap(field_name)
  }

  fn get_offset_gap(&self, field_name: &str) -> i32 {
    (**self).get_offset_gap(field_name)
  }

  fn get_reuse_strategy(&self) -> &dyn AnalyzerReuseStrategy {
    (**self).get_reuse_strategy()
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    (**self).stored_value()
  }

  fn fmt_analyzer(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    (**self).fmt_analyzer(f)
  }
}
impl_from_for_enum!(
    AnalyzerEnum,
    WhitespaceAnalyzer=> Whitespace,
    KeywordAnalyzer => Keyword,
    SimpleAnalyzer => Simple,
    StopAnalyzer => Stop,
    UnicodeWhitespaceAnalyzer => UnicodeWhitespace,
    StandardAnalyzer => Standard,
    ClassicAnalyzer => Classic,
    UAX29URLEmailAnalyzer => UAX29URLEmail,
    EnglishAnalyzer => English,
    CJKAnalyzer => CJK,
);
#[cfg(test)]
impl From<MockAnalyzer> for AnalyzerEnum {
  fn from(v: MockAnalyzer) -> Self {
    AnalyzerEnum::Custom(Box::new(v))
  }
}
impl From<Box<dyn Analyzer>> for AnalyzerEnum {
  fn from(v: Box<dyn Analyzer>) -> Self {
    AnalyzerEnum::Custom(v)
  }
}

/// Dispatches analysis and normalization to a built-in analyzer or a caller-supplied
/// [`Analyzer`]. The default is [`StandardAnalyzer`].
pub enum AnalyzerEnum {
  Whitespace(WhitespaceAnalyzer),
  Keyword(KeywordAnalyzer),
  Simple(SimpleAnalyzer),
  Stop(StopAnalyzer),
  UnicodeWhitespace(UnicodeWhitespaceAnalyzer),
  Standard(StandardAnalyzer),
  /// Uses the pre-3.1 grammar and normalizes possessives and acronyms before lowercasing.
  Classic(ClassicAnalyzer),
  /// Keeps recognized URLs and email addresses together during Unicode word segmentation.
  UAX29URLEmail(UAX29URLEmailAnalyzer),
  English(EnglishAnalyzer),
  CJK(CJKAnalyzer),
  Custom(Box<dyn Analyzer>),
}
impl Default for AnalyzerEnum {
  fn default() -> Self {
    StandardAnalyzer::default().into()
  }
}

impl Closeable for AnalyzerEnum {
  fn close(&mut self) -> Result<()> {
    match self {
      AnalyzerEnum::Whitespace(v) => v.close(),
      AnalyzerEnum::Keyword(v) => v.close(),
      AnalyzerEnum::Simple(v) => v.close(),
      AnalyzerEnum::Stop(v) => v.close(),
      AnalyzerEnum::UnicodeWhitespace(v) => v.close(),
      AnalyzerEnum::Standard(v) => v.close(),
      AnalyzerEnum::Classic(v) => v.close(),
      AnalyzerEnum::UAX29URLEmail(v) => v.close(),
      AnalyzerEnum::English(v) => v.close(),
      AnalyzerEnum::CJK(v) => v.close(),
      AnalyzerEnum::Custom(v) => v.as_mut().close(),
    }
  }
}

impl Drop for AnalyzerEnum {
  fn drop(&mut self) {
    let _ = self.close();
  }
}

impl Analyzer for AnalyzerEnum {
  fn create_components(&self, field: &str) -> Result<TokenStreamComponents> {
    match self {
      AnalyzerEnum::Whitespace(v) => v.create_components(field),
      AnalyzerEnum::Keyword(v) => v.create_components(field),
      AnalyzerEnum::Simple(v) => v.create_components(field),
      AnalyzerEnum::Stop(v) => v.create_components(field),
      AnalyzerEnum::UnicodeWhitespace(v) => v.create_components(field),
      AnalyzerEnum::Standard(v) => v.create_components(field),
      AnalyzerEnum::Classic(v) => v.create_components(field),
      AnalyzerEnum::UAX29URLEmail(v) => v.create_components(field),
      AnalyzerEnum::English(v) => v.create_components(field),
      AnalyzerEnum::CJK(v) => v.create_components(field),
      AnalyzerEnum::Custom(v) => v.create_components(field),
    }
  }

  fn get_reuse_strategy(&self) -> &dyn AnalyzerReuseStrategy {
    if let Self::Custom(analyzer) = self {
      return analyzer.get_reuse_strategy();
    }
    self.stored_value()
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    match self {
      AnalyzerEnum::Whitespace(v) => v.stored_value(),
      AnalyzerEnum::Keyword(v) => v.stored_value(),
      AnalyzerEnum::Simple(v) => v.stored_value(),
      AnalyzerEnum::Stop(v) => v.stored_value(),
      AnalyzerEnum::UnicodeWhitespace(v) => v.stored_value(),
      AnalyzerEnum::Standard(v) => v.stored_value(),
      AnalyzerEnum::Classic(v) => v.stored_value(),
      AnalyzerEnum::UAX29URLEmail(v) => v.stored_value(),
      AnalyzerEnum::English(v) => v.stored_value(),
      AnalyzerEnum::CJK(v) => v.stored_value(),
      AnalyzerEnum::Custom(v) => v.stored_value(),
    }
  }

  fn normalize_from_ts(
    &self,
    field_name: &str,
    in_: NormalizeTokenStream,
  ) -> Result<NormalizeTokenStream> {
    match self {
      AnalyzerEnum::Whitespace(v) => v.normalize_from_ts(field_name, in_),
      AnalyzerEnum::Keyword(v) => v.normalize_from_ts(field_name, in_),
      AnalyzerEnum::Simple(v) => v.normalize_from_ts(field_name, in_),
      AnalyzerEnum::Stop(v) => v.normalize_from_ts(field_name, in_),
      AnalyzerEnum::UnicodeWhitespace(v) => v.normalize_from_ts(field_name, in_),
      AnalyzerEnum::Standard(v) => v.normalize_from_ts(field_name, in_),
      AnalyzerEnum::Classic(v) => v.normalize_from_ts(field_name, in_),
      AnalyzerEnum::UAX29URLEmail(v) => v.normalize_from_ts(field_name, in_),
      AnalyzerEnum::English(v) => v.normalize_from_ts(field_name, in_),
      AnalyzerEnum::CJK(v) => v.normalize_from_ts(field_name, in_),
      AnalyzerEnum::Custom(v) => v.normalize_from_ts(field_name, in_),
    }
  }

  fn token_stream(
    &self,
    field_name: &str,
    input: ReaderEnum,
  ) -> Result<ArcMutexGuard<RawMutex, AnalyzerTokenStreams>> {
    match self {
      AnalyzerEnum::Whitespace(v) => v.token_stream(field_name, input),
      AnalyzerEnum::Keyword(v) => v.token_stream(field_name, input),
      AnalyzerEnum::Simple(v) => v.token_stream(field_name, input),
      AnalyzerEnum::Stop(v) => v.token_stream(field_name, input),
      AnalyzerEnum::UnicodeWhitespace(v) => v.token_stream(field_name, input),
      AnalyzerEnum::Standard(v) => v.token_stream(field_name, input),
      AnalyzerEnum::Classic(v) => v.token_stream(field_name, input),
      AnalyzerEnum::UAX29URLEmail(v) => v.token_stream(field_name, input),
      AnalyzerEnum::English(v) => v.token_stream(field_name, input),
      AnalyzerEnum::CJK(v) => v.token_stream(field_name, input),
      AnalyzerEnum::Custom(v) => v.token_stream(field_name, input),
    }
  }

  fn token_stream_from_text(
    &self,
    field_name: &str,
    text: AnalyzerText<'_>,
  ) -> Result<ArcMutexGuard<RawMutex, AnalyzerTokenStreams>> {
    match self {
      AnalyzerEnum::Whitespace(v) => v.token_stream_from_text(field_name, text),
      AnalyzerEnum::Keyword(v) => v.token_stream_from_text(field_name, text),
      AnalyzerEnum::Simple(v) => v.token_stream_from_text(field_name, text),
      AnalyzerEnum::Stop(v) => v.token_stream_from_text(field_name, text),
      AnalyzerEnum::UnicodeWhitespace(v) => v.token_stream_from_text(field_name, text),
      AnalyzerEnum::Standard(v) => v.token_stream_from_text(field_name, text),
      AnalyzerEnum::Classic(v) => v.token_stream_from_text(field_name, text),
      AnalyzerEnum::UAX29URLEmail(v) => v.token_stream_from_text(field_name, text),
      AnalyzerEnum::English(v) => v.token_stream_from_text(field_name, text),
      AnalyzerEnum::CJK(v) => v.token_stream_from_text(field_name, text),
      AnalyzerEnum::Custom(v) => v.token_stream_from_text(field_name, text),
    }
  }

  fn normalize(&self, field_name: &str, text: &str) -> Result<BytesRef<Vec<u8>>> {
    match self {
      AnalyzerEnum::Whitespace(v) => v.normalize(field_name, text),
      AnalyzerEnum::Keyword(v) => v.normalize(field_name, text),
      AnalyzerEnum::Simple(v) => v.normalize(field_name, text),
      AnalyzerEnum::Stop(v) => v.normalize(field_name, text),
      AnalyzerEnum::UnicodeWhitespace(v) => v.normalize(field_name, text),
      AnalyzerEnum::Standard(v) => v.normalize(field_name, text),
      AnalyzerEnum::Classic(v) => v.normalize(field_name, text),
      AnalyzerEnum::UAX29URLEmail(v) => v.normalize(field_name, text),
      AnalyzerEnum::English(v) => v.normalize(field_name, text),
      AnalyzerEnum::CJK(v) => v.normalize(field_name, text),
      AnalyzerEnum::Custom(v) => v.normalize(field_name, text),
    }
  }

  fn init_reader(&self, _filed_name: &str, reader: ReaderEnum) -> ReaderEnum {
    match self {
      AnalyzerEnum::Whitespace(v) => v.init_reader(_filed_name, reader),
      AnalyzerEnum::Keyword(v) => v.init_reader(_filed_name, reader),
      AnalyzerEnum::Simple(v) => v.init_reader(_filed_name, reader),
      AnalyzerEnum::Stop(v) => v.init_reader(_filed_name, reader),
      AnalyzerEnum::UnicodeWhitespace(v) => v.init_reader(_filed_name, reader),
      AnalyzerEnum::Standard(v) => v.init_reader(_filed_name, reader),
      AnalyzerEnum::Classic(v) => v.init_reader(_filed_name, reader),
      AnalyzerEnum::UAX29URLEmail(v) => v.init_reader(_filed_name, reader),
      AnalyzerEnum::English(v) => v.init_reader(_filed_name, reader),
      AnalyzerEnum::CJK(v) => v.init_reader(_filed_name, reader),
      AnalyzerEnum::Custom(v) => v.init_reader(_filed_name, reader),
    }
  }

  fn init_reader_for_normalization(&self, _filed_name: &str, reader: ReaderEnum) -> ReaderEnum {
    match self {
      AnalyzerEnum::Whitespace(v) => v.init_reader_for_normalization(_filed_name, reader),
      AnalyzerEnum::Keyword(v) => v.init_reader_for_normalization(_filed_name, reader),
      AnalyzerEnum::Simple(v) => v.init_reader_for_normalization(_filed_name, reader),
      AnalyzerEnum::Stop(v) => v.init_reader_for_normalization(_filed_name, reader),
      AnalyzerEnum::UnicodeWhitespace(v) => v.init_reader_for_normalization(_filed_name, reader),
      AnalyzerEnum::Standard(v) => v.init_reader_for_normalization(_filed_name, reader),
      AnalyzerEnum::Classic(v) => v.init_reader_for_normalization(_filed_name, reader),
      AnalyzerEnum::UAX29URLEmail(v) => v.init_reader_for_normalization(_filed_name, reader),
      AnalyzerEnum::English(v) => v.init_reader_for_normalization(_filed_name, reader),
      AnalyzerEnum::CJK(v) => v.init_reader_for_normalization(_filed_name, reader),
      AnalyzerEnum::Custom(v) => v.init_reader_for_normalization(_filed_name, reader),
    }
  }

  fn attribute_factory(&self, field_name: &str) -> Attributes {
    match self {
      AnalyzerEnum::Whitespace(v) => v.attribute_factory(field_name),
      AnalyzerEnum::Keyword(v) => v.attribute_factory(field_name),
      AnalyzerEnum::Simple(v) => v.attribute_factory(field_name),
      AnalyzerEnum::Stop(v) => v.attribute_factory(field_name),
      AnalyzerEnum::UnicodeWhitespace(v) => v.attribute_factory(field_name),
      AnalyzerEnum::Standard(v) => v.attribute_factory(field_name),
      AnalyzerEnum::Classic(v) => v.attribute_factory(field_name),
      AnalyzerEnum::UAX29URLEmail(v) => v.attribute_factory(field_name),
      AnalyzerEnum::English(v) => v.attribute_factory(field_name),
      AnalyzerEnum::CJK(v) => v.attribute_factory(field_name),
      AnalyzerEnum::Custom(v) => v.attribute_factory(field_name),
    }
  }

  fn get_position_increment_gap(&self, field_name: &str) -> i32 {
    match self {
      AnalyzerEnum::Whitespace(v) => v.get_position_increment_gap(field_name),
      AnalyzerEnum::Keyword(v) => v.get_position_increment_gap(field_name),
      AnalyzerEnum::Simple(v) => v.get_position_increment_gap(field_name),
      AnalyzerEnum::Stop(v) => v.get_position_increment_gap(field_name),
      AnalyzerEnum::UnicodeWhitespace(v) => v.get_position_increment_gap(field_name),
      AnalyzerEnum::Standard(v) => v.get_position_increment_gap(field_name),
      AnalyzerEnum::Classic(v) => v.get_position_increment_gap(field_name),
      AnalyzerEnum::UAX29URLEmail(v) => v.get_position_increment_gap(field_name),
      AnalyzerEnum::English(v) => v.get_position_increment_gap(field_name),
      AnalyzerEnum::CJK(v) => v.get_position_increment_gap(field_name),
      AnalyzerEnum::Custom(v) => v.get_position_increment_gap(field_name),
    }
  }

  fn get_offset_gap(&self, field_name: &str) -> i32 {
    match self {
      AnalyzerEnum::Whitespace(v) => v.get_offset_gap(field_name),
      AnalyzerEnum::Keyword(v) => v.get_offset_gap(field_name),
      AnalyzerEnum::Simple(v) => v.get_offset_gap(field_name),
      AnalyzerEnum::Stop(v) => v.get_offset_gap(field_name),
      AnalyzerEnum::UnicodeWhitespace(v) => v.get_offset_gap(field_name),
      AnalyzerEnum::Standard(v) => v.get_offset_gap(field_name),
      AnalyzerEnum::Classic(v) => v.get_offset_gap(field_name),
      AnalyzerEnum::UAX29URLEmail(v) => v.get_offset_gap(field_name),
      AnalyzerEnum::English(v) => v.get_offset_gap(field_name),
      AnalyzerEnum::CJK(v) => v.get_offset_gap(field_name),
      AnalyzerEnum::Custom(v) => v.get_offset_gap(field_name),
    }
  }

  fn fmt_analyzer(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      Self::Whitespace(v) => v.fmt_analyzer(f),
      Self::Keyword(v) => v.fmt_analyzer(f),
      Self::Simple(v) => v.fmt_analyzer(f),
      Self::Stop(v) => v.fmt_analyzer(f),
      Self::UnicodeWhitespace(v) => v.fmt_analyzer(f),
      Self::Standard(v) => v.fmt_analyzer(f),
      Self::Classic(v) => v.fmt_analyzer(f),
      Self::UAX29URLEmail(v) => v.fmt_analyzer(f),
      Self::English(v) => v.fmt_analyzer(f),
      Self::CJK(v) => v.fmt_analyzer(f),
      Self::Custom(v) => v.fmt_analyzer(f),
    }
  }
}

/// An analyzer's bound strategy. The thread-local cache itself is a [ReuseStrategy].
/// A component handle is cloned before any user callback can mutate that cache.
pub trait AnalyzerReuseStrategy: Send + Sync {
  /// Gets the components selected for this field on the current thread.
  fn get_reusable_components(&self, field_name: &str) -> Result<Option<TokenStreamComponents>>;
  /// Saves new components on the same analyzer that handles cache lookups.
  fn set_reusable_components(
    &self,
    field_name: &str,
    components: TokenStreamComponents,
  ) -> Result<()>;
  /// The strategy for a different analyzer that reuses this policy.
  fn fallback_strategy(&self) -> ReuseStrategyFactory;
}

impl AnalyzerReuseStrategy for AnalyzerStoredValue {
  fn get_reusable_components(&self, field_name: &str) -> Result<Option<TokenStreamComponents>> {
    Ok(
      self
        .reuse_strategy()?
        .get_reusable_components(field_name)?
        .map(|c| c.clone()),
    )
  }
  fn set_reusable_components(
    &self,
    field_name: &str,
    components: TokenStreamComponents,
  ) -> Result<()> {
    self
      .reuse_strategy()?
      .set_reusable_components(field_name, components)
  }
  fn fallback_strategy(&self) -> ReuseStrategyFactory {
    self.reuse_strategy
  }
}

pub enum ReuseStrategyEnum {
  Global(Box<GlobalReuseStrategy>),
  PerField(PerFieldReuseStrategy),
}

impl ReuseStrategy for ReuseStrategyEnum {
  fn get_reusable_components(
    &mut self,
    field_name: &str,
  ) -> Result<Option<&mut TokenStreamComponents>> {
    match self {
      ReuseStrategyEnum::Global(v) => v.get_reusable_components(field_name),
      ReuseStrategyEnum::PerField(v) => v.get_reusable_components(field_name),
    }
  }

  fn set_reusable_components(
    &mut self,
    field_name: &str,
    components: TokenStreamComponents,
  ) -> Result<()> {
    match self {
      ReuseStrategyEnum::Global(v) => v.set_reusable_components(field_name, components),
      ReuseStrategyEnum::PerField(v) => v.set_reusable_components(field_name, components),
    }
  }
}

/// Defines how [`Analyzer::token_stream`] reuses components between calls.
pub trait ReuseStrategy {
  /// Looks up the current thread's components for the reuse key.
  /// Global reuse ignores `field_name`. Per-field reuse looks up that
  /// name. Returns `None` when this key has no cached components.
  fn get_reusable_components(
    &mut self,
    field_name: &str,
  ) -> Result<Option<&mut TokenStreamComponents>>;
  /// Stores `components` under this thread's reuse key, replacing any
  /// previous entry. Only the per-field strategy uses `field_name`.
  fn set_reusable_components(
    &mut self,
    field_name: &str,
    components: TokenStreamComponents,
  ) -> Result<()>;
}
/// Reuses one set of components across all fields.
pub struct GlobalReuseStrategy {
  store_value: Option<TokenStreamComponents>,
  first: bool,
}
impl Default for GlobalReuseStrategy {
  fn default() -> Self {
    Self {
      store_value: None,
      first: true,
    }
  }
}
impl ReuseStrategy for GlobalReuseStrategy {
  fn get_reusable_components(
    &mut self,
    _field_name: &str,
  ) -> Result<Option<&mut TokenStreamComponents>> {
    match self.store_value {
      Some(ref mut v) => Ok(Some(v)),
      _ => Ok(None),
    }
  }

  fn set_reusable_components(
    &mut self,
    _field_name: &str,
    components: TokenStreamComponents,
  ) -> Result<()> {
    if self.first {
      self.first = false;
      self.store_value = Some(components);
      return Ok(());
    }
    let v = self
      .store_value
      .as_mut()
      .ok_or_else(|| LuceneError::already_closed("this Analyzer is closed"))?;
    *v = components;
    Ok(())
  }
}

/// Reuses components per field by mapping each field name to its components.
pub struct PerFieldReuseStrategy {
  store_value: Option<HashMap<String, TokenStreamComponents>>,
}
impl Default for PerFieldReuseStrategy {
  fn default() -> Self {
    Self {
      store_value: Some(HashMap::new()),
    }
  }
}
impl ReuseStrategy for PerFieldReuseStrategy {
  fn get_reusable_components(
    &mut self,
    field_name: &str,
  ) -> Result<Option<&mut TokenStreamComponents>> {
    match self.store_value {
      Some(ref mut v) => Ok(v.get_mut(field_name)),
      _ => Ok(None),
    }
  }

  fn set_reusable_components(
    &mut self,
    field_name: &str,
    components: TokenStreamComponents,
  ) -> Result<()> {
    match self.store_value {
      Some(ref mut v) => {
        if let Some(existing) = v.get_mut(field_name) {
          let _ = std::mem::replace(existing, components);
        } else {
          let _ = v.insert(field_name.to_string(), components);
        }
        Ok(())
      },
      None => Err(LuceneError::already_closed("this Analyzer is closed")),
    }
  }
}

/// Holds both ends of an analysis chain. The source accepts a reader and
/// the sink is the stream returned by [`Analyzer::token_stream`]. The sink
/// owns the chain through which the source tokenizer is reached.
#[derive(Clone)]
pub struct TokenStreamComponents {
  /// The outermost filter, or the tokenizer itself when there are no filters.
  sink: Arc<Mutex<AnalyzerTokenStreams>>,
  // Shared with the analyzer so cached components see later changes.
  max_token_length: Option<Arc<AtomicUsize>>,
  // An explicit reader consumer takes precedence over the built-in tokenizer paths.
  source: Option<Arc<ReaderSource>>,
}
type ReaderSource = dyn Fn(ReaderEnum) -> Result<()> + Send + Sync;

impl TokenStreamComponents {
  /// Creates components from the final stream, which may be a bare
  /// tokenizer. Standard, Classic and UAX29 URL/email streams require a
  /// token length limit when a reader is installed.
  pub fn new<T>(sink: T, max_token_length: Option<usize>) -> Self
  where
    T: Into<AnalyzerTokenStreams>,
  {
    Self::with_max_token_length(
      sink.into(),
      max_token_length.map(|length| Arc::new(AtomicUsize::new(length))),
    )
  }

  // Share the analyzer's live limit with cached components. Each new reader uses the current
  // value, even if the filter chain was built with an earlier limit.
  pub(crate) fn with_max_token_length(
    sink: AnalyzerTokenStreams,
    max_token_length: Option<Arc<AtomicUsize>>,
  ) -> Self {
    Self {
      sink: Arc::new(Mutex::new(sink)),
      max_token_length,
      source: None,
    }
  }

  /// Uses an explicit reader consumer as the source of the component chain.
  pub fn with_source<F, T>(source: F, sink: T) -> Self
  where
    F: Fn(ReaderEnum) -> Result<()> + Send + Sync + 'static,
    T: Into<AnalyzerTokenStreams>,
  {
    let mut components = Self::new(sink, None);
    components.source = Some(Arc::new(source));
    components
  }

  /// Wraps a freshly created sink in a filter while preserving the reader source.
  pub fn wrap<F, T>(self, wrap: F) -> Result<Self>
  where
    F: FnOnce(AnalyzerTokenStreams) -> T,
    T: TokenStream<Attrs = Attributes> + Send + Sync + 'static,
  {
    let sink = Arc::try_unwrap(self.sink)
      .map_err(|_| LuceneError::illegal_state("cannot wrap shared components"))?
      .into_inner();
    let filtered = wrap(sink);
    Ok(Self {
      sink: Arc::new(Mutex::new(AnalyzerTokenStreams::Custom(Box::new(filtered)))),
      max_token_length: self.max_token_length,
      source: self.source,
    })
  }

  // Refresh the limit on every reuse, even for components created before the setting changed.
  fn max_token_length(&self) -> Result<usize> {
    let length = self
      .max_token_length
      .as_ref()
      .ok_or_else(|| LuceneError::illegal_state("max_token_length is not set"))?;
    Ok(length.load(Ordering::Relaxed))
  }

  /// Borrows the sink exclusively, installs the reader and returns the guard.
  /// Standard, Classic and UAX29 URL/email tokenizers read the current length
  /// limit before accepting the reader. The caller still has to reset the stream.
  ///
  /// Fails if the sink is already borrowed, the source rejects the reader,
  /// or a required token length limit is missing or invalid.
  fn set_reader(
    &mut self,
    reader: ReaderEnum,
  ) -> Result<ArcMutexGuard<RawMutex, AnalyzerTokenStreams>> {
    let mut sink = self.get_token_stream()?;
    if let Some(source) = &self.source {
      source(reader)?;
      return Ok(sink);
    }
    match &mut *sink {
      AnalyzerTokenStreams::Standard(ts) => {
        let src = &mut ts.base.input_mut().token_filter_base.input;
        src.set_max_token_length(self.max_token_length()?)?;
        src.set_reader(reader)?;
      },
      AnalyzerTokenStreams::Whitespace(ts) => {
        ts.set_reader(reader)?;
      },
      AnalyzerTokenStreams::Keyword(ts) => {
        ts.set_reader(reader)?;
      },
      AnalyzerTokenStreams::Simple(ts) => {
        ts.set_reader(reader)?;
      },
      AnalyzerTokenStreams::Stop(ts) => {
        ts.set_reader(reader)?;
      },
      AnalyzerTokenStreams::UnicodeWhitespace(ts) => {
        ts.set_reader(reader)?;
      },
      AnalyzerTokenStreams::Classic(ts) => {
        // ClassicFilter sits between the lowercase filter and the tokenizer. Reach through it to
        // apply the limit before any term is shortened.
        let src = &mut ts.base.input_mut().token_filter_base.input.base.input;
        src.set_max_token_length(self.max_token_length()?)?;
        src.set_reader(reader)?;
      },
      AnalyzerTokenStreams::English(ts) => ts.set_reader(reader)?,
      AnalyzerTokenStreams::EnglishWithExclusions(ts) => ts.set_reader(reader)?,
      AnalyzerTokenStreams::CJK(ts) => ts.set_reader(reader)?,
      AnalyzerTokenStreams::UAX29URLEmail(ts) => {
        let src = &mut ts.base.input_mut().token_filter_base.input;
        src.set_max_token_length(self.max_token_length()?)?;
        src.set_reader(reader)?;
      },
      AnalyzerTokenStreams::Custom(ts) => {
        ts.set_reader(reader)?;
      },
      AnalyzerTokenStreams::Dummy(_) => return Err(LuceneError::unsupported_operation("")),
    }
    Ok(sink)
  }

  /// Borrows this component's stream independently of the analyzer's reuse cache.
  /// Drop the returned guard before borrowing the same stream again.
  pub fn get_token_stream(&mut self) -> Result<ArcMutexGuard<RawMutex, AnalyzerTokenStreams>> {
    self
      .sink
      .try_lock_arc()
      .ok_or_else(|| LuceneError::illegal_state("Analyzer token stream is already borrowed"))
  }
}

pub struct StringTokenStream {
  value: String,
  length: i32,
  used: bool,
  att: Attributes,
}
impl StringTokenStream {
  fn new(mut att: Attributes, value: String, length: i32) -> Self {
    att.ensure_packed_token_attributes(&[AttributeKey::CharTerm, AttributeKey::Offset]);
    Self {
      value,
      length,
      used: true,
      att,
    }
  }
}

impl Drop for StringTokenStream {
  fn drop(&mut self) {
    let _ = self.close();
  }
}

impl Closeable for StringTokenStream {}

impl TokenStream for StringTokenStream {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    if self.used {
      return Ok(false);
    }
    self.att.set_string_token(&self.value, self.length)?;
    self.used = true;
    Ok(true)
  }

  fn end(&mut self) -> Result<()> {
    self.default_end()?;
    self.att.set_offset(self.length, self.length)
  }

  fn reset(&mut self) -> Result<()> {
    self.used = false;
    Ok(())
  }

  fn get_attribute_source(&self) -> &Attributes {
    &self.att
  }

  fn get_attribute_source_mut(&mut self) -> &mut Attributes {
    &mut self.att
  }
}
