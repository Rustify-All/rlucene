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
use super::word2vec_model::Word2VecModel;
use crate::analysis::common::analysis_impl::util::zip_entry_reader::ZipEntryReader;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::index::BytesRef;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::term_and_vector::TermAndVector;
use base64::Engine;
use base64::alphabet;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use oxiarc_archive::zip::ZipStreamReader;
use std::io::{BufRead, BufReader, Read};

const MODEL_FILE_NAME_PREFIX: &str = "syn0";

/// Reads a Deeplearning4j Word2Vec ZIP archive from a sequential stream. The first entry whose
/// name starts with `syn0` supplies the vocabulary and vectors. The model normalizes each vector
/// as it is added.
pub struct Dl4jModelReader<R: Read> {
  word2vec_model_zip_file: Option<ZipStreamReader<BufReader<R>>>,
}

impl<R: Read> Dl4jModelReader<R> {
  /// Takes ownership of the archive stream. Reading the header is deferred until [`Self::read`].
  pub fn new(stream: R) -> Self {
    Self {
      word2vec_model_zip_file: Some(ZipStreamReader::new(BufReader::new(stream))),
    }
  }

  /// Scans the remaining entries for a model. The header declares the dictionary size and vector
  /// dimension. Each subsequent row contains a term followed by that many floating-point
  /// components.
  ///
  /// Returns an error if the stream is closed, the model entry or header is missing, or a row has
  /// the wrong dimension.
  pub fn read(&mut self) -> Result<Word2VecModel> {
    let zip = self
      .word2vec_model_zip_file
      .as_mut()
      .ok_or_else(|| std::io::Error::other("Stream closed"))?;

    while let Some(entry) = ZipEntryReader::next(zip)? {
      if entry.name().starts_with(MODEL_FILE_NAME_PREFIX) {
        let mut reader = BufReader::new(entry);
        let mut buffer = Vec::new();

        let header = read_line(&mut reader, &mut buffer)?
          .ok_or_else(|| LuceneError::illegal_state("missing model header"))?;
        let mut header_values = header.trim_end_matches(' ').split(' ');
        let mut next_header = || {
          let field = header_values
            .next()
            .ok_or_else(|| LuceneError::array_index_out_of_bounds("missing model header field"))?;
          AbstractAnalysisFactory::parse_int(field)
        };
        // Parse both fields before allocating the dictionary.
        let dictionary_size = next_header()?;
        let vector_dimension = next_header()?;
        let dictionary_size = usize::try_from(dictionary_size)
          .map_err(|e| LuceneError::illegal_argument(e.to_string()))?;
        let vector_dimension = usize::try_from(vector_dimension)
          .map_err(|e| LuceneError::illegal_argument(e.to_string()))?;

        let mut model = Word2VecModel::new(dictionary_size, vector_dimension)?;
        let line = read_line(&mut reader, &mut buffer)?;
        let mut is_term_b64_encoded = false;
        // The first term determines the encoding for every row. Parse that row now so probing the
        // prefix does not discard the first vector.
        if let Some(line) = line {
          let tokens = line.trim_end_matches(' ').split(' ');
          let prefix = tokens.clone().next().unwrap_or_default();
          // The prefix check requires at least three UTF-16 code units, even for unencoded terms.
          if prefix.chars().take(3).map(char::len_utf16).sum::<usize>() < 3 {
            return Err(LuceneError::array_index_out_of_bounds(
              "First model term is shorter than three UTF-16 units",
            ));
          }
          is_term_b64_encoded = prefix
            .get(..3)
            .is_some_and(|s| s.eq_ignore_ascii_case("b64"));
          model.add_term_and_vector(extract_term_and_vector(
            tokens,
            vector_dimension,
            is_term_b64_encoded,
          )?)?;
        }

        while let Some(line) = read_line(&mut reader, &mut buffer)? {
          let tokens = line.trim_end_matches(' ').split(' ');
          model.add_term_and_vector(extract_term_and_vector(
            tokens,
            vector_dimension,
            is_term_b64_encoded,
          )?)?;
        }
        return Ok(model);
      }
      // Consume the skipped entry and check its size and checksum before looking for another
      // header.
      entry.finish()?;
    }
    Err(LuceneError::illegal_argument(format!(
      "Cannot read Dl4j word2vec model - '{MODEL_FILE_NAME_PREFIX}' file is missing in the zip. '{MODEL_FILE_NAME_PREFIX}' is a mandatory file containing the mapping between terms and vectors generated by the DL4j library."
    )))
  }
}

// Decode the term and verify the component count before parsing any numeric values.
fn extract_term_and_vector(
  mut tokens: std::str::Split<'_, char>,
  vector_dimension: usize,
  is_term_b64_encoded: bool,
) -> Result<TermAndVector> {
  let first = tokens.next().unwrap_or_default();
  let term = if is_term_b64_encoded {
    decode_b64_term(first)?
  } else {
    BytesRef::from_string(first)
  };
  let size = tokens.clone().count();
  if vector_dimension != size {
    return Err(LuceneError::illegal_state(format!(
      "Word2Vec model file corrupted. Declared vectors of size {vector_dimension} but found vector of size {size} for word {first} ({})",
      term.utf8_to_string()?
    )));
  }
  let mut vector = Vec::with_capacity(size);
  for token in tokens {
    vector.push(AbstractAnalysisFactory::parse_float(token)?);
  }
  Ok(TermAndVector::new(term, vector))
}

/// Skips the four-byte DL4J prefix and decodes the remaining Base64 text into term bytes. Padding
/// may be omitted. A padded spelling must fill the final four-character group.
pub fn decode_b64_term(term: &str) -> Result<BytesRef<Vec<u8>>> {
  const DECODER: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new()
      .with_decode_padding_mode(DecodePaddingMode::Indifferent)
      .with_decode_allow_trailing_bits(true),
  );
  let encoded = term
    .get(4..)
    .ok_or_else(|| LuceneError::array_index_out_of_bounds("Missing Base64 term prefix"))?;
  if encoded.ends_with('=') && !encoded.len().is_multiple_of(4) {
    return Err(LuceneError::illegal_argument("Invalid Base64 padding"));
  }
  let bytes = DECODER
    .decode(encoded)
    .map_err(|e| LuceneError::illegal_argument(e.to_string()))?;
  Ok(BytesRef::from_bytes(bytes))
}

impl<R: Read> Closeable for Dl4jModelReader<R> {
  fn close(&mut self) -> Result<()> {
    self.word2vec_model_zip_file = None;
    Ok(())
  }
}

// Accept LF, CRLF and bare CR, including CRLF split across buffer fills. Reuse the row buffer and
// return an unterminated final line once.
fn read_line<'a, R: BufRead>(
  reader: &mut R,
  buffer: &'a mut Vec<u8>,
) -> Result<Option<std::borrow::Cow<'a, str>>> {
  buffer.clear();
  loop {
    let input = reader.fill_buf()?;
    if input.is_empty() {
      if buffer.is_empty() {
        return Ok(None);
      }
      break;
    }
    if let Some(pos) = input.iter().position(|&b| b == b'\n' || b == b'\r') {
      buffer.extend_from_slice(&input[..pos]);
      let cr = input[pos] == b'\r';
      reader.consume(pos + 1);
      if cr && reader.fill_buf()?.first() == Some(&b'\n') {
        reader.consume(1);
      }
      break;
    }
    let len = input.len();
    buffer.extend_from_slice(input);
    reader.consume(len);
  }
  Ok(Some(String::from_utf8_lossy(buffer)))
}
