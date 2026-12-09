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

use crate::core::search::doc_id_set_iterator::NO_MORE_DOCS;
use crate::core::util::error::lucene_error::Result;
use crate::queries::span::spans::{NO_MORE_POSITIONS, Spans};

#[allow(dead_code)] // for quick search
struct SpanTestUtil;

/// Asserts the next position, advancing to the next document when needed.
pub(super) fn assert_next<S: Spans>(spans: &mut S, doc: i32, start: i32, end: i32) -> Result<()> {
  if spans.doc_id() >= doc {
    assert_eq!(doc, spans.doc_id(), "docId");
  } else {
    // next_doc is needed before testing the start and end positions.
    if spans.doc_id() >= 0 {
      assert_eq!(
        NO_MORE_POSITIONS,
        spans.next_start_position()?,
        "nextStartPosition of previous doc"
      );
      assert_eq!(
        NO_MORE_POSITIONS,
        spans.end_position(),
        "endPosition of previous doc"
      );
    }
    assert_eq!(doc, spans.next_doc()?, "nextDoc");
    if doc != NO_MORE_DOCS {
      assert_eq!(-1, spans.start_position(), "first startPosition");
      assert_eq!(-1, spans.end_position(), "first endPosition");
    }
  }
  if doc != NO_MORE_DOCS {
    assert_eq!(start, spans.next_start_position()?, "nextStartPosition");
    assert_eq!(start, spans.start_position(), "startPosition");
    assert_eq!(end, spans.end_position(), "endPosition");
  }
  Ok(())
}

/// Asserts that the spans are exhausted.
pub(super) fn assert_finished<S: Spans>(spans: Option<&mut S>) -> Result<()> {
  // Absent spans are empty.
  if let Some(spans) = spans {
    // Start and end positions are ignored for the end-of-documents sentinel.
    assert_next(spans, NO_MORE_DOCS, -2, -2)?;
  }
  Ok(())
}
