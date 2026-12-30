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
use super::limit_token_offset_filter::LimitTokenOffsetFilter;
use super::token_stream_from_term_vector::TokenStreamFromTermVector;
use crate::core::analysis::analyzer::Analyzer;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_stream::{AnalyzerTokenStreams, TokenStream};
use crate::core::document::document::Document;
use crate::core::index::fields::Fields;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::stored_fields::StoredFields;
use crate::core::index::term_vectors::TermVectors;
use crate::core::index::terms::Terms;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::either_token_stream;
use parking_lot::{ArcMutexGuard, RawMutex};

type AnalyzerStream = ArcMutexGuard<RawMutex, AnalyzerTokenStreams>;
type VectorTerms<R> = <<<R as IndexReader>::TermVectors as TermVectors>::Fields as Fields>::Terms;

either_token_stream!(pub TokenSourceStream { TermVector: V, Analyzer: A, Limited: L });
pub type TokenSource<T> = TokenSourceStream<
  TokenStreamFromTermVector<T>,
  AnalyzerStream,
  LimitTokenOffsetFilter<AnalyzerStream>,
>;

/// Obtains a [`TokenStream`] for the [`Highlighter`](super::highlighter::Highlighter)
/// from a term vector with offsets. Positions are optional. If the vector
/// or its offsets are missing, [`Self::get_token_stream`] uses an [`Analyzer`]
/// to parse the text again. See [`TokenStreamFromTermVector`].
pub struct TokenSources;

#[allow(deprecated)]
impl TokenSources {
  /// Returns a stream reconstructed from the term vector for `field` if possible.
  /// Otherwise, uses `analyzer` to analyze `text` for that field. A successful call
  /// always returns a stream.
  ///
  /// **Warning** — Do not use this for multi-valued fields. If a term vector
  /// exists, its offsets describe a single stream with all field values concatenated.
  ///
  /// Pass the optional result of [`TermVectors::get`] as `tv_fields`. For efficiency,
  /// reuse it when highlighting several fields in the same document.
  /// Terms starting after `max_start_offset` are excluded. Use `-1` for no limit,
  /// or set it to [`get_max_doc_chars_to_analyze`](super::highlighter::Highlighter::get_max_doc_chars_to_analyze)
  /// minus one.
  pub fn get_token_stream<F: Fields, A: Analyzer + ?Sized>(
    field: &str,
    tv_fields: Option<&F>,
    text: &str,
    analyzer: &A,
    max_start_offset: i32,
  ) -> Result<TokenSource<F::Terms>> {
    if let Some(token_stream) =
      Self::get_term_vector_token_stream_or_null(field, tv_fields, max_start_offset)?
    {
      return Ok(TokenSourceStream::TermVector(token_stream));
    }
    let token_stream = analyzer.token_stream_from_text(field, text.into())?;
    // Offsets count UTF-16 code units. Avoid wrapping the stream when even
    // the last code unit is within the inclusive start-offset limit.
    if max_start_offset >= 0 && max_start_offset < text.encode_utf16().count() as i32 - 1 {
      return Ok(TokenSourceStream::Limited(LimitTokenOffsetFilter::new(
        token_stream,
        max_start_offset,
      )?));
    }
    Ok(TokenSourceStream::Analyzer(token_stream))
  }

  /// Reconstructs a token stream from the term vector for `field`. Returns `None`
  /// if `tv_fields` is `None`, the field has no term vector or its vector has no
  /// offsets. Positions are recommended but optional.
  ///
  /// Reuse the optional result of [`TermVectors::get`] as `tv_fields` for efficient
  /// highlighting of multiple fields in the same document. Terms starting after
  /// `max_start_offset` are excluded. Use `-1` for no limit, or the highlighter's
  /// [maximum character count](super::highlighter::Highlighter::get_max_doc_chars_to_analyze)
  /// minus one.
  pub fn get_term_vector_token_stream_or_null<F: Fields>(
    field: &str,
    tv_fields: Option<&F>,
    max_start_offset: i32,
  ) -> Result<Option<TokenStreamFromTermVector<F::Terms>>> {
    let Some(tv_fields) = tv_fields else {
      return Ok(None);
    };
    let Some(tv_terms) = tv_fields.terms(field)? else {
      return Ok(None);
    };
    if !tv_terms.has_offsets() {
      return Ok(None);
    }
    TokenStreamFromTermVector::new(tv_terms, max_start_offset).map(Some)
  }

  /// Returns the stream for `field` in the document identified by `doc_id`.
  /// First tries to obtain a [`TokenStreamFromTermVector`] from `reader`. If the
  /// vector is absent, uses `analyzer` on the field from `document`. This is useful
  /// when the document is already available but the vector is preferred.
  ///
  /// Returns an error if loading fails. Deprecated for maintenance reasons.
  #[deprecated(note = "LUCENE-6445")]
  pub fn get_any_token_stream_with_document<R: IndexReader, A: Analyzer + ?Sized>(
    reader: &R,
    doc_id: i32,
    field: &str,
    document: &Document,
    analyzer: &A,
  ) -> Result<TokenSource<VectorTerms<R>>> {
    if let Some(vectors) = reader.term_vectors()?.get(doc_id)?
      && let Some(vector) = vectors.terms(field)?
    {
      return Ok(TokenSourceStream::TermVector(
        Self::get_token_stream_from_terms(vector)?,
      ));
    }
    // No token info stored, so fall back to analyzing raw content.
    Self::get_token_stream_from_document(document, field, analyzer).map(TokenSourceStream::Analyzer)
  }

  /// Tries term vectors before loading and analyzing the stored document.
  /// Checking for absent term vectors is inexpensive. The original Lucene
  /// measurement reported 0 ms for 1,000 checks, motivating this lazy fallback.
  ///
  /// Returns an error for a low-level I/O failure or if the fallback cannot
  /// retrieve a stored value for `field`. Deprecated for maintenance reasons.
  #[deprecated(note = "LUCENE-6445")]
  pub fn get_any_token_stream<R: IndexReader, A: Analyzer + ?Sized>(
    reader: &R,
    doc_id: i32,
    field: &str,
    analyzer: &A,
  ) -> Result<TokenSource<VectorTerms<R>>> {
    if let Some(vectors) = reader.term_vectors()?.get(doc_id)?
      && let Some(vector) = vectors.terms(field)?
    {
      return Ok(TokenSourceStream::TermVector(
        Self::get_token_stream_from_terms(vector)?,
      ));
    }
    // No token info stored, so fall back to analyzing raw content.
    Self::get_token_stream_from_reader(reader, doc_id, field, analyzer)
      .map(TokenSourceStream::Analyzer)
  }

  /// Simply calls [`get_token_stream_from_terms`](Self::get_token_stream_from_terms)
  /// now. Deprecated for maintenance reasons.
  #[deprecated(note = "LUCENE-6445")]
  pub fn get_token_stream_with_contiguous_positions<T: Terms>(
    vector: T,
    _token_positions_guaranteed_contiguous: bool,
  ) -> Result<TokenStreamFromTermVector<T>> {
    Self::get_token_stream_from_terms(vector)
  }

  /// Generates a pre-parsed token stream for the highlighter from [`Terms`].
  /// Without stored positions, position increments make tokens adjacent, or
  /// coincident when they share a start offset. If the index filters out stop
  /// words, store positions in term vectors to avoid matching phrases across them.
  ///
  /// Returns an illegal argument error when offsets are unavailable.
  /// Deprecated for maintenance reasons.
  #[deprecated(note = "LUCENE-6445")]
  pub fn get_token_stream_from_terms<T: Terms>(tpv: T) -> Result<TokenStreamFromTermVector<T>> {
    if !tpv.has_offsets() {
      // TokenStreamFromTermVector can handle positions alone, but highlighters need offsets.
      return Err(LuceneError::illegal_argument(
        "Highlighting requires offsets from the TokenStream.",
      ));
    }
    TokenStreamFromTermVector::new(tpv, -1) // TODO: Propagate max_start_offset (LUCENE-6445).
  }

  /// Uses `reader` to construct a stream with positions and offsets from the
  /// term vector for `field` in document `doc_id`. Returns `None` if the field
  /// has no term vector or its vector lacks offsets. For positions inferred
  /// when none are stored, see [`get_token_stream_from_terms`](Self::get_token_stream_from_terms).
  ///
  /// Returns an error for low-level I/O failures. Deprecated for maintenance reasons.
  #[deprecated(note = "LUCENE-6445")]
  pub fn get_token_stream_with_offsets<R: IndexReader>(
    reader: &R,
    doc_id: i32,
    field: &str,
  ) -> Result<Option<TokenStreamFromTermVector<VectorTerms<R>>>> {
    let Some(vectors) = reader.term_vectors()?.get(doc_id)? else {
      return Ok(None);
    };
    let Some(vector) = vectors.terms(field)? else {
      return Ok(None);
    };
    if !vector.has_offsets() {
      return Ok(None);
    }
    Self::get_token_stream_from_terms(vector).map(Some)
  }

  /// Deprecated for maintenance reasons.
  #[deprecated(note = "LUCENE-6445")]
  pub fn get_token_stream_from_reader<R: IndexReader, A: Analyzer + ?Sized>(
    reader: &R,
    doc_id: i32,
    field: &str,
    analyzer: &A,
  ) -> Result<AnalyzerStream> {
    let doc = reader.stored_fields()?.document(doc_id)?;
    Self::get_token_stream_from_document(&doc, field, analyzer)
  }

  /// Deprecated for maintenance reasons.
  #[deprecated(note = "LUCENE-6445")]
  pub fn get_token_stream_from_document<A: Analyzer + ?Sized>(
    doc: &Document,
    field: &str,
    analyzer: &A,
  ) -> Result<AnalyzerStream> {
    let contents = doc.get(field)?.ok_or_else(|| {
      LuceneError::illegal_argument(format!(
        "Field {field} in document is not stored and cannot be analyzed"
      ))
    })?;
    Self::get_token_stream_from_text(field, &contents, analyzer)
  }

  /// Deprecated for maintenance reasons.
  #[deprecated(note = "LUCENE-6445")]
  pub fn get_token_stream_from_text<A: Analyzer + ?Sized>(
    field: &str,
    contents: &str,
    analyzer: &A,
  ) -> Result<AnalyzerStream> {
    analyzer.token_stream_from_text(field, contents.into())
  }
}
