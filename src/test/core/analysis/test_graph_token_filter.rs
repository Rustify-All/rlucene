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
use super::test_graph_tokenizers::GraphTokenizer;
use crate::core::analysis::graph_token_filter::{GraphTokenFilter, MAX_TOKEN_CACHE_SIZE};
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::AttributeSource;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::canned_token_stream::CannedTokenStream;
use crate::test_framework::core::analysis::token::{with_all, with_pos_inc, with_range};

#[allow(dead_code)] // for quick search
struct TestGraphTokenFilter;
struct TestFilter<T: TokenStream> {
  graph: GraphTokenFilter<T>,
}
impl<T: TokenStream> TestFilter<T> {
  fn new(input: T) -> Self {
    Self {
      graph: GraphTokenFilter::new(input),
    }
  }
}
impl<T: TokenStream> TokenStream for TestFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    self.graph.increment_base_token()
  }
  fn end(&mut self) -> Result<()> {
    self.graph.end()
  }
  fn reset(&mut self) -> Result<()> {
    self.graph.reset()
  }
  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.graph.base.set_reader(input)
  }
  fn get_attribute_source(&self) -> &Self::Attrs {
    self.graph.base.get_attribute_source()
  }
  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.graph.base.get_attribute_source_mut()
  }
}
impl<T: TokenStream> Closeable for TestFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.graph.base.close()
  }
}
#[test]
fn test_graph_token_stream() -> Result<()> {
  let tok = GraphTokenizer::new()?;
  let mut graph = TestFilter::new(tok);
  graph
    .graph
    .base
    .input
    .set_reader("a b/c d e/f:3 g/h i j k".into())?;
  graph.graph.base.input.reset()?;
  assert!(!graph.graph.increment_graph()?);
  assert_eq!(0, graph.graph.cached_token_count());
  assert!(graph.graph.increment_base_token()?);
  assert_eq!("a", graph.get_attribute_source().to_string());
  assert_eq!(1, graph.get_attribute_source().get_position_increment()?);
  assert!(graph.graph.increment_graph_token()?);
  assert_eq!("b", graph.get_attribute_source().to_string());
  assert!(graph.graph.increment_graph_token()?);
  assert_eq!("d", graph.get_attribute_source().to_string());
  assert!(graph.graph.increment_graph()?);
  assert_eq!("a", graph.get_attribute_source().to_string());
  assert!(graph.graph.increment_graph_token()?);
  assert_eq!("c", graph.get_attribute_source().to_string());
  assert!(graph.graph.increment_graph_token()?);
  assert_eq!("d", graph.get_attribute_source().to_string());
  assert!(!graph.graph.increment_graph()?);
  assert_eq!(5, graph.graph.cached_token_count());
  assert!(graph.graph.increment_base_token()?);
  assert_eq!("b", graph.get_attribute_source().to_string());
  assert!(graph.graph.increment_graph_token()?);
  assert_eq!("d", graph.get_attribute_source().to_string());
  assert!(graph.graph.increment_graph_token()?);
  assert_eq!("e", graph.get_attribute_source().to_string());
  assert!(graph.graph.increment_graph()?);
  assert_eq!("b", graph.get_attribute_source().to_string());
  assert!(graph.graph.increment_graph_token()?);
  assert_eq!("d", graph.get_attribute_source().to_string());
  assert!(graph.graph.increment_graph_token()?);
  assert_eq!("f", graph.get_attribute_source().to_string());
  assert!(!graph.graph.increment_graph()?);
  assert_eq!(6, graph.graph.cached_token_count());
  assert!(graph.graph.increment_base_token()?);
  assert_eq!("c", graph.get_attribute_source().to_string());
  assert_eq!(0, graph.get_attribute_source().get_position_increment()?);
  assert!(graph.graph.increment_graph_token()?);
  assert_eq!("d", graph.get_attribute_source().to_string());
  assert!(!graph.graph.increment_graph()?);
  assert_eq!(6, graph.graph.cached_token_count());
  assert!(graph.graph.increment_base_token()?);
  assert_eq!("d", graph.get_attribute_source().to_string());
  assert!(graph.graph.increment_graph_token()?);
  assert_eq!("e", graph.get_attribute_source().to_string());
  assert!(graph.graph.increment_graph_token()?);
  assert_eq!("g", graph.get_attribute_source().to_string());
  assert!(graph.graph.increment_graph()?);
  assert_eq!("d", graph.get_attribute_source().to_string());
  assert!(graph.graph.increment_graph_token()?);
  assert_eq!("e", graph.get_attribute_source().to_string());
  assert!(graph.graph.increment_graph_token()?);
  assert_eq!("h", graph.get_attribute_source().to_string());
  assert!(graph.graph.increment_graph()?);
  assert_eq!("d", graph.get_attribute_source().to_string());
  assert!(graph.graph.increment_graph_token()?);
  assert_eq!("f", graph.get_attribute_source().to_string());
  assert!(graph.graph.increment_graph_token()?);
  assert_eq!("j", graph.get_attribute_source().to_string());
  assert!(!graph.graph.increment_graph()?);
  assert_eq!(8, graph.graph.cached_token_count());
  assert!(graph.graph.increment_base_token()?);
  assert_eq!("e", graph.get_attribute_source().to_string());
  assert!(graph.graph.increment_graph_token()?);
  assert_eq!("g", graph.get_attribute_source().to_string());
  assert!(graph.graph.increment_graph_token()?);
  assert_eq!("i", graph.get_attribute_source().to_string());
  assert!(graph.graph.increment_graph_token()?);
  assert_eq!("j", graph.get_attribute_source().to_string());
  assert!(graph.graph.increment_graph()?);
  assert_eq!("e", graph.get_attribute_source().to_string());
  assert!(graph.graph.increment_graph_token()?);
  assert_eq!("h", graph.get_attribute_source().to_string());
  assert!(!graph.graph.increment_graph()?);
  assert_eq!(8, graph.graph.cached_token_count());
  assert!(graph.graph.increment_base_token()?);
  assert_eq!("f", graph.get_attribute_source().to_string());
  assert!(graph.graph.increment_graph_token()?);
  assert_eq!("j", graph.get_attribute_source().to_string());
  assert!(graph.graph.increment_graph_token()?);
  assert_eq!("k", graph.get_attribute_source().to_string());
  assert!(!graph.graph.increment_graph_token()?);
  assert!(!graph.graph.increment_graph()?);
  assert_eq!(8, graph.graph.cached_token_count());
  assert!(graph.graph.increment_base_token()?);
  assert_eq!("g", graph.get_attribute_source().to_string());
  assert!(graph.graph.increment_graph_token()?);
  assert_eq!("i", graph.get_attribute_source().to_string());
  assert!(!graph.graph.increment_graph()?);
  assert_eq!(8, graph.graph.cached_token_count());
  assert!(graph.graph.increment_base_token()?);
  assert_eq!("h", graph.get_attribute_source().to_string());
  assert!(!graph.graph.increment_graph()?);
  assert_eq!(8, graph.graph.cached_token_count());
  assert!(graph.graph.increment_base_token()?);
  assert!(graph.graph.increment_base_token()?);
  assert!(graph.graph.increment_base_token()?);
  assert_eq!("k", graph.get_attribute_source().to_string());
  assert!(!graph.graph.increment_graph_token()?);
  assert_eq!(0, graph.graph.get_trailing_positions());
  assert!(!graph.graph.increment_graph()?);
  assert!(!graph.graph.increment_base_token()?);
  assert_eq!(8, graph.graph.cached_token_count());
  Ok(())
}
#[test]
fn test_trailing_positions() -> Result<()> {
  let cts = CannedTokenStream::with_offset_pos_inc(
    5,
    1,
    vec![
      with_range(Some("a"), 0, 1)?,
      with_all("b", 0, 0, 1, 2)?,
      with_pos_inc("c", 1, 2, 3)?,
    ],
  );
  let mut gts = TestFilter::new(cts);
  assert!(!gts.graph.increment_graph()?);
  assert!(gts.graph.increment_base_token()?);
  assert!(gts.graph.increment_graph_token()?);
  assert!(!gts.graph.increment_graph_token()?);
  assert_eq!(1, gts.graph.get_trailing_positions());
  assert!(!gts.graph.increment_graph()?);
  assert!(gts.graph.increment_base_token()?);
  assert!(!gts.graph.increment_graph_token()?);
  assert_eq!(1, gts.graph.get_trailing_positions());
  assert!(!gts.graph.increment_graph()?);
  Ok(())
}
#[test]
fn test_maximum_graph_cache_size() -> Result<()> {
  let mut tokens = Vec::with_capacity(MAX_TOKEN_CACHE_SIZE + 5);
  for i in 0..MAX_TOKEN_CACHE_SIZE as i32 + 5 {
    tokens.push(with_pos_inc("a", 1, i * 2, i * 2 + 1)?);
  }
  let mut gts = TestFilter::new(CannedTokenStream::new(tokens));
  let e = (|| -> Result<()> {
    gts.reset()?;
    gts.graph.increment_base_token()?;
    loop {
      gts.graph.increment_graph_token()?;
    }
  })()
  .unwrap_err();
  let LuceneErrorKind::IllegalState(err) = e.kind() else {
    panic!("{e}")
  };
  assert_eq!("Too many cached tokens (> 100)", err.message);
  gts.reset()?;
  gts.graph.increment_base_token()?;
  gts.graph.increment_graph_token()?;
  Ok(())
}
#[test]
fn test_graph_path_count_limits() -> Result<()> {
  let mut tokens = Vec::with_capacity(50);
  tokens.push(with_pos_inc("term", 1, 0, 1)?);
  tokens.push(with_pos_inc("term1", 1, 2, 3)?);
  for i in 2..50 {
    tokens.push(with_pos_inc(&format!("term{i}"), i % 2, 2, 3)?);
  }
  let e = (|| -> Result<()> {
    let mut graph = TestFilter::new(CannedTokenStream::new(tokens));
    graph.reset()?;
    graph.graph.increment_base_token()?;
    for _ in 0..10 {
      graph.graph.increment_graph_token()?;
    }
    while graph.graph.increment_graph()? {
      for _ in 0..10 {
        graph.graph.increment_graph_token()?;
      }
    }
    Ok(())
  })()
  .unwrap_err();
  let LuceneErrorKind::IllegalState(err) = e.kind() else {
    panic!("{e}")
  };
  assert_eq!("Too many graph paths (> 1000)", err.message);
  Ok(())
}
