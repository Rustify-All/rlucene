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
use crate::test_framework::core::util::lucene_test_case::DEFAULT_LINE_DOCS_FILE;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use chrono::{NaiveDate, NaiveDateTime};
use flate2::read::MultiGzDecoder;
use rand::prelude::StdRng;
use rand::{Rng, RngExt, SeedableRng};

use crate::core::document::document::Document;
use crate::core::document::field::{Field, FieldBase, Store};
use crate::core::document::field_type::FieldType;
use crate::core::document::fields::Fields;
use crate::core::document::int_field::IntField;
use crate::core::document::int_point::IntPoint;
use crate::core::document::keyword_field::KeywordField;
use crate::core::document::numeric_doc_values_field::NumericDocValuesField;
use crate::core::document::string_field::StringField;
use crate::core::index::index_options::IndexOptions;
use crate::core::util::error::lucene_error::{LuceneError, Result};

// Buffer up to 64 KiB per read.
const BUFFER_SIZE: usize = 1 << 16;
const SEP: char = '\t';

/// Parses Europarl dates (`2023-02-23`) and English Wikipedia timestamps
/// (`12-JAN-2010 12:32:45.000`) as `NaiveDateTime`. Date-only values use midnight.
pub const DATE_FIELD_VALUE_TO_LOCALDATETIME: fn(&str) -> Result<NaiveDateTime> =
  date_field_value_to_local_date_time;

/// Minimal port of benchmark's LineDocSource + DocMaker, so tests can enum docs from a line file
/// created by benchmark's WriteLineDoc task.
pub struct LineFileDocs {
  reader: Option<Box<dyn BufRead + Send>>,
  id: i32,
  path: String,
  random: StdRng,
  thread_docs: Option<DocState>,
}

impl LineFileDocs {
  pub fn new<R>(random: &mut R) -> Result<Self>
  where
    R: Rng + ?Sized,
  {
    Self::with_path(random, DEFAULT_LINE_DOCS_FILE)
  }

  pub fn with_path<R>(random: &mut R, path: &str) -> Result<Self>
  where
    R: Rng + ?Sized,
  {
    let mut line_file_docs = Self {
      reader: None,
      id: 0,
      path: path.to_string(),
      random: StdRng::seed_from_u64(random.random()),
      thread_docs: None,
    };
    line_file_docs.open()?;
    Ok(line_file_docs)
  }

  pub fn close(&mut self) {
    self.reader = None;
    self.thread_docs = None;
  }

  fn random_seek_pos(&mut self, size: u64) -> u64 {
    if size <= 3 {
      0
    } else {
      self.random.random::<u64>() % (size / 3)
    }
  }

  fn open(&mut self) -> Result<()> {
    let file = resolve_line_file_path(&self.path)?;
    let size = file.metadata()?.len();
    // Remember whether a compressed input still needs a random starting offset.
    let need_skip;

    let is: Box<dyn Read + Send> = if self.path.ends_with(".gz") {
      need_skip = true;
      Box::new(file)
    } else {
      // Uncompressed files can seek directly to a random byte offset.
      let seek_to = self.random_seek_pos(size);
      let mut file = file;
      file.seek(SeekFrom::Start(seek_to))?;
      if seek_to > 0 {
        // The offset may split a UTF-8 character. Discard the partial line
        // as raw bytes before asking the reader to decode text.
        let mut b = [0u8; 1];
        loop {
          if file.read(&mut b)? == 0 || b[0] == b'\r' || b[0] == b'\n' {
            break;
          }
        }
      }
      need_skip = false;
      Box::new(file)
    };

    let is: Box<dyn Read + Send> = if need_skip {
      // LUCENE-9191. The companion seek file lists safe gzip restart points
      // computed by dev-tools/scripts/create_line_file_docs.py.
      let v = seek_file_path(&self.path)?;
      let seek_file = resolve_line_file_path(&v)?;
      let mut skip_points = Vec::new();
      // The beginning of the file is an implicit restart point.
      skip_points.push(0);

      let reader = BufReader::new(seek_file);
      for line in reader.lines() {
        skip_points.push(line?.trim().parse::<u64>()?);
      }

      let seek_to = skip_points[self.random.random_range(0..skip_points.len())];
      let mut is = is;
      let mut skipped = 0;
      let mut buffer = [0u8; BUFFER_SIZE];
      while skipped < seek_to {
        let left = (seek_to - skipped) as usize;
        let count = is.read(&mut buffer[..left.min(BUFFER_SIZE)])?;
        if count == 0 {
          break;
        }
        skipped += count as u64;
      }
      // The selected offset is at the start of a gzip member.
      Box::new(MultiGzDecoder::new(is))
    } else {
      is
    };

    self.reader = Some(Box::new(BufReader::with_capacity(BUFFER_SIZE, is)));
    Ok(())
  }

  #[allow(unused)]
  pub fn reset(&mut self) -> Result<()> {
    self.reader = None;
    self.open()?;
    self.id = 0;
    Ok(())
  }

  /// Refreshes the stored Document from the current field values in DocState.
  pub fn next_doc(&mut self) -> Result<&mut Document> {
    let mut line = String::new();
    {
      let reader = self
        .reader
        .as_mut()
        .ok_or_else(|| LuceneError::illegal_state("reader is closed"))?;
      if reader.read_line(&mut line)? == 0 {
        // At end of input reopen the file and continue reading documents.
        self.reader = None;
        self.open()?;
        line.clear();
        self
          .reader
          .as_mut()
          .ok_or_else(|| LuceneError::illegal_state("reader is closed"))?
          .read_line(&mut line)?;
      }
    }
    while line.ends_with('\n') || line.ends_with('\r') {
      line.pop();
    }

    if self.thread_docs.is_none() {
      self.thread_docs = Some(DocState::new()?);
    }
    let doc_state = self.thread_docs.as_mut().unwrap();

    let spot = line.find(SEP).ok_or_else(|| {
      LuceneError::illegal_argument(format!("line: [{}] is in an invalid format !", line))
    })?;
    let spot2 = line[spot + 1..]
      .find(SEP)
      .map(|pos| spot + 1 + pos)
      .ok_or_else(|| {
        LuceneError::illegal_argument(format!("line: [{}] is in an invalid format !", line))
      })?;

    let Some(Fields::Field(body)) = doc_state.doc.get_field_mut("body") else {
      return Err(LuceneError::illegal_state("body field is missing"));
    };
    body.set_string_value(&line[spot2 + 1..])?;
    let title = &line[..spot];
    let Some(Fields::Keyword(title_field)) = doc_state.doc.get_field_mut("title") else {
      return Err(LuceneError::illegal_state("title field is missing"));
    };
    title_field.set_string_value(title)?;
    let Some(Fields::Field(title_tokenized)) = doc_state.doc.get_field_mut("titleTokenized") else {
      return Err(LuceneError::illegal_state(
        "titleTokenized field is missing",
      ));
    };
    title_tokenized.set_string_value(title)?;
    let Some(Fields::String(date)) = doc_state.doc.get_field_mut("date") else {
      return Err(LuceneError::illegal_state("date field is missing"));
    };
    date.set_string_value(&line[spot + 1..spot2])?;
    let i = self.id;
    self.id += 1;
    let Some(Fields::String(id)) = doc_state.doc.get_field_mut("docid") else {
      return Err(LuceneError::illegal_state("docid field is missing"));
    };
    id.set_string_value(i.to_string())?;
    let Some(Fields::IntField(id_num)) = doc_state.doc.get_field_mut("docid_int") else {
      return Err(LuceneError::illegal_state("docid_int field is missing"));
    };
    id_num.set_int_value(i)?;
    let Some(Fields::NumericDocValues(page_views)) = doc_state.doc.get_field_mut("page_views")
    else {
      return Err(LuceneError::illegal_state("page_views field is missing"));
    };
    page_views.set_long_value(self.random.random_range(0..10_000))?;

    if self.random.random_range(0..5) == 4 {
      // These sparse fields go into a temporary document, so the returned doc_state.doc does
      // not include them. TODO: Consider additional sparse fields when populating the returned
      // document.
      let mut doc = Document::new();

      if self.random.random_range(0..3) == 1 {
        let x = self.random.random_range(0..4);
        doc.add(IntPoint::new(
          format!("docLength{}", x),
          [line.chars().count() as i32],
        )?);
      }

      if self.random.random_range(0..3) == 1 {
        let x = self.random.random_range(0..4);
        doc.add(IntPoint::new(
          format!("docTitleLength{}", x),
          [title.chars().count() as i32],
        )?);
      }

      if self.random.random_range(0..3) == 1 {
        let x = self.random.random_range(0..4);
        doc.add(NumericDocValuesField::new(
          format!("docLength{}", x),
          line.chars().count() as i64,
        ));
      }
    }

    Ok(&mut doc_state.doc)
  }
}

impl Drop for LineFileDocs {
  fn drop(&mut self) {
    self.close();
  }
}

/// Normalizes the supported line-file date formats to a local date and time.
/// An invalid date or timestamp returns an argument error.
pub fn date_field_value_to_local_date_time(s: &str) -> Result<NaiveDateTime> {
  if s.len() == 10
    && s.as_bytes()[0..4].iter().all(u8::is_ascii_digit)
    && s.as_bytes()[4] == b'-'
    && s.as_bytes()[5..7].iter().all(u8::is_ascii_digit)
    && s.as_bytes()[7] == b'-'
    && s.as_bytes()[8..10].iter().all(u8::is_ascii_digit)
  {
    Ok(
      NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .map_err(|err| LuceneError::illegal_argument(err.to_string()))?
        .and_hms_opt(0, 0, 0)
        .ok_or_else(|| LuceneError::illegal_argument(format!("invalid date: {}", s)))?,
    )
  } else {
    let lower = s.to_ascii_lowercase();
    let mut normalized = String::with_capacity(lower.len());
    let mut make_upper = true;
    for ch in lower.chars() {
      if make_upper && ch.is_ascii_alphabetic() {
        normalized.push(ch.to_ascii_uppercase());
        make_upper = false;
      } else {
        normalized.push(ch);
        make_upper = ch == '-' || ch == ' ';
      }
    }
    let date = NaiveDateTime::parse_from_str(&normalized, "%d-%b-%Y %H:%M:%S%.f")
      .map_err(|err| LuceneError::illegal_argument(err.to_string()))?;
    Ok(date)
  }
}

struct DocState {
  doc: Document,
}

impl DocState {
  fn new() -> Result<Self> {
    let title = KeywordField::from_string("title", "", Store::No)?;

    let mut ft = FieldType::from_ref(&*crate::core::document::text_field::TYPE_STORED)?;
    ft.set_index_options(IndexOptions::DocsAndFreqsAndPositions)?;
    ft.set_store_term_vectors(true)?;
    ft.set_store_term_vector_offsets(true)?;
    ft.set_store_term_vector_positions(true)?;

    let title_tokenized = Field::from_string("titleTokenized", "", ft.clone())?;
    let body = Field::from_string("body", "", ft)?;
    let id = StringField::from_string("docid", "", Store::Yes)?;
    let id_num = IntField::new("docid_int", 0, Store::No)?;
    let date = StringField::from_string("date", "", Store::Yes)?;
    // A numeric doc-values field that tests can update.
    let page_views = NumericDocValuesField::new("page_views", 0);

    let mut doc = Document::new();
    doc.add(title);
    doc.add(title_tokenized);
    doc.add(body);
    doc.add(id);
    doc.add(id_num);
    doc.add(date);
    doc.add(page_views);
    Ok(Self { doc })
  }
}

fn seek_file_path(path: &str) -> Result<String> {
  // Replace the last extension, for example foo.txt.gz becomes foo.txt.seek.
  let index = path.rfind('.').ok_or_else(|| {
    LuceneError::illegal_argument(format!(
      "could not determine extension for path \"{}\"",
      path
    ))
  })?;
  Ok(format!("{}.seek", &path[..index]))
}

fn resolve_line_file_path(path: &str) -> Result<File> {
  let path = Path::new(path);

  let resolved_path = if path.is_absolute() {
    path.to_path_buf()
  } else {
    let source_file_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(file!());
    let source_dir = source_file_path.parent().ok_or_else(|| {
      LuceneError::illegal_state(format!(
        "could not determine LineFileDocs source directory from {}",
        source_file_path.display()
      ))
    })?;
    let candidates = [
      source_dir.join(path),
      PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("resources")
        .join(path),
    ];
    candidates
      .into_iter()
      .find(|candidate| candidate.exists())
      .unwrap_or_else(|| source_dir.join(path))
  };

  File::open(&resolved_path)
    .map_err(|err| LuceneError::io_with_path(resolved_path.display().to_string(), err))
}
