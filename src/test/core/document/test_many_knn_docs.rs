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
#[allow(dead_code)] // for quick search
struct TestManyKnnDocs;

#[cfg(feature = "monster")]
mod monster {
  use crate::core::codecs::lucene99::lucene99_hnsw_vectors_format::{
    DEFAULT_BEAM_WIDTH, Lucene99HnswVectorsFormat,
  };
  use crate::core::document::document::Document;
  use crate::core::document::fields::Fields;
  use crate::core::document::knn_float_vector_field::KnnFloatVectorField;
  use crate::core::index::directory_reader;
  use crate::core::index::index_writer::IndexWriter;
  use crate::core::index::index_writer_config::IndexWriterConfig;
  use crate::core::index::live_index_writer_config::LiveIndexWriterConfig;
  use crate::core::index::tiered_merge_policy::TieredMergePolicy;
  use crate::core::index::two_phase_commit::TwoPhaseCommit;
  use crate::core::index::vector_similarity_function::VectorSimilarityFunction;
  use crate::core::search::knn_float_vector_query::KnnFloatVectorQuery;
  use crate::core::search::top_docs::TopDocsLike;
  use crate::core::store::FSDirectories;
  use crate::core::store::directory::DirEnum;
  use crate::core::util::close::CloseableRef;
  use crate::core::util::error::lucene_error::Result;
  use crate::test_framework::core::util::lucene_test_case::{
    create_temp_dir_with_prefix, new_searcher_with_reader,
  };
  use crate::test_framework::core::util::test_util::TestUtil;

  #[test]
  #[ignore = "monster"]
  fn test_large_segment() -> Result<()> {
    let mut iwc = IndexWriterConfig::new()?;
    // Pin the HNSW format to 128 maximum connections and the default beam width so random codec
    // selection cannot change the graph parameters.
    iwc.set_codec(TestUtil::always_knn_vectors_format(
      Lucene99HnswVectorsFormat::with_graph_para(128, DEFAULT_BEAM_WIDTH)?,
    ));
    iwc.set_ram_buffer_size_mb(64.0); // Use a 64 MiB flush threshold for larger initial segments.
    let mut mp = TieredMergePolicy::new();
    mp.set_max_merge_at_once(256)?; // Allow up to 256 segments per merge.
    mp.set_segments_per_tier(256.0)?; // Allow more segments per tier to reduce intermediate graph rebuilds.
    iwc.set_merge_policy(mp);
    let field_name = "field";
    let similarity_function = VectorSimilarityFunction::DotProduct;

    let dir = DirEnum::for_test(FSDirectories::open(
      create_temp_dir_with_prefix("ManyKnnVectorDocs")?.keep(),
    )?);
    let iw = IndexWriter::new(dir.clone(), iwc)?;

    let num_vectors = 2_088_992;
    let mut vector = [0.0f32; 1];
    let mut doc = Document::new();
    doc.add(KnnFloatVectorField::with_similarity_function(
      field_name,
      vector,
      similarity_function,
    )?);
    for i in 0..num_vectors {
      vector[0] = (i % 256) as f32;
      let Some(Fields::KnnFloatVector(field)) = doc.get_field_mut(field_name) else {
        unreachable!("field must be a KnnFloatVectorField")
      };
      field.set_vector_value(vector)?;
      iw.add_document(&mut doc)?;
    }

    // Merge to one segment and reopen the committed index. A query asking for
    // ten neighbors must fill the five result slots requested by the searcher.
    iw.force_merge(1)?;
    iw.commit()?;
    let searcher = new_searcher_with_reader(directory_reader::open(dir.clone())?)?;
    let docs = searcher.search(KnnFloatVectorQuery::new("field", vec![120.0], 10)?, 5)?;
    assert_eq!(5, docs.score_docs().len());

    iw.close()?;
    dir.close()
  }
}
