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
use crate::core::analysis::analyzer::Analyzer;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::document::feature_double_values_source::FeatureDoubleValuesSource;
use crate::core::document::feature_query::FeatureQuery;
use crate::core::document::feature_sort_field::FeatureSortField;
use crate::core::document::field::{Field, FieldBase, FieldDataEnum, IndexingTokenStreamEnum3};
use crate::core::document::field_type::FieldType;
use crate::core::document::invertable_field::InvertableType;
use crate::core::index::index_options::IndexOptions;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::indexable_field::{
  IndexableField, IndexingTokenStream, ReusedIndexingTokenStream,
};
use crate::core::index::term::Term;
use crate::core::index::term_states;
use crate::core::index::{BinaryValueEnum, BytesRef};
use crate::core::search::boost_query::BoostQuery;
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::Query;
use crate::core::search::similarities_impl::similarities::{SimScorer, Similarity};
use crate::core::util::attribute_source::{AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::number::{Number, format_java_float};
use std::borrow::Cow;
use std::fmt::{self, Formatter};
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::LazyLock;

/// A field for storing static scoring factors such as PageRank in documents.
///
/// Inspired by *Relevance weighting for query independent evidence* by
/// Nick Craswell, Stephen Robertson, Hugo Zaragoza and Michael Taylor (SIGIR 2005).
///
/// Feature values are encoded as term frequencies. This lets queries skip
/// non-competitive documents when the total hit count is not required.
/// Store factors positively correlated with the score. For an inverse factor
/// such as URL length, store its reciprocal.
///
/// The term frequency retains the exponent and the top eight fraction
/// bits of a positive normal `f32`. Including the implicit leading bit,
/// this gives nine significant bits and a relative error below 2^-8
/// (0.00390625) for a single occurrence.
///
/// A feature value `S > 0` with weight `w > 0` can contribute to the score in four ways.
///
/// - [Logarithmic](Self::new_log_query) uses `w * log(a + S)` with `a >= 1`.
///   This is useful for features with a power-law distribution such as PageRank.
/// - [Saturation](Self::new_saturation_query_with_pivot) uses `w * S / (S + k)` with
///   `k > 0`, much like the term frequency contribution in BM25. At `S = k` the score is `w / 2`.
/// - [Sigmoid](Self::new_sigmoid_query) uses `w * S^a / (S^a + k^a)` with `k > 0` and
///   `a > 0`. It also scores `w / 2` at `S = k`, with a second parameter to tune.
/// - [Linear](Self::new_linear_query) uses `w * S`. The indexed value must already be
///   suitable for scoring.
///
/// These parameters typically need training. As a starting point,
/// [`Self::new_saturation_query`] uses a weight of one and estimates the pivot from
/// index statistics. Add the feature as a SHOULD clause to combine it with a required
/// text query. This example uses the `pagerank` feature in the `features` field.
///
/// ```text
/// let mut builder = Builder::new();
/// builder.add(TermQuery::new(Term::from_text("body", "apache")), Occur::Should)?;
/// builder.add(TermQuery::new(Term::from_text("body", "lucene")), Occur::Should)?;
/// let query = builder.build();
/// let boost = FeatureField::new_saturation_query("features", "pagerank")?;
/// let mut builder = Builder::new();
/// builder.add(query, Occur::Must)?;
/// builder.add(boost, Occur::Should)?;
/// let boosted_query = builder.build();
/// let top_docs = searcher.search(boosted_query, 10)?;
/// ```
pub struct FeatureField {
  parent_field: Field,
  feature_value: f32,
}

static FIELD_TYPE: LazyLock<FieldType> = LazyLock::new(|| {
  let mut ft = FieldType::new();
  expect_invariant!(ft.set_tokenized(false), "feature field type is mutable");
  expect_invariant!(ft.set_omit_norms(true), "feature field type is mutable");
  expect_invariant!(
    ft.set_index_options(IndexOptions::DocsAndFreqs),
    "features store frequencies"
  );
  ft.freeze();
  ft
});

static FIELD_TYPE_STORE_TERM_VECTORS: LazyLock<FieldType> = LazyLock::new(|| {
  let mut ft = expect_invariant!(
    FieldType::from_ref(&*FIELD_TYPE),
    "valid feature field type"
  );
  expect_invariant!(
    ft.set_store_term_vectors(true),
    "feature field type is mutable"
  );
  ft.freeze();
  ft
});

impl FeatureField {
  /// Creates a feature. All features may share one field. The feature name
  /// is indexed as a term and its value must be positive, finite and normal.
  pub fn new<'a, F: Into<Cow<'static, str>>, N: Into<Cow<'a, str>>>(
    field_name: F,
    feature_name: N,
    feature_value: f32,
  ) -> Result<Self> {
    Self::with_store_term_vectors(field_name, feature_name, feature_value, false)
  }

  /// Creates a feature, optionally storing term vectors.
  pub fn with_store_term_vectors<'a, F: Into<Cow<'static, str>>, N: Into<Cow<'a, str>>>(
    field_name: F,
    feature_name: N,
    feature_value: f32,
    store_term_vectors: bool,
  ) -> Result<Self> {
    let field_type = if store_term_vectors {
      FIELD_TYPE_STORE_TERM_VECTORS.clone()
    } else {
      FIELD_TYPE.clone()
    };
    let mut field = Self {
      parent_field: Field::from_string(field_name, feature_name, field_type)?,
      feature_value: 0.0,
    };
    field.set_feature_value(feature_value)?;
    Ok(field)
  }

  /// Updates the value used to compute the next token's frequency. Rejects
  /// nonpositive, subnormal and nonfinite inputs before changing the field.
  pub fn set_feature_value(&mut self, feature_value: f32) -> Result<()> {
    if !feature_value.is_finite() {
      return Err(LuceneError::illegal_argument(format!(
        "featureValue must be finite, got: {} for feature {} on field {}",
        format_java_float(feature_value),
        self.parent_field.fields_data,
        self.name()
      )));
    }
    if feature_value < f32::MIN_POSITIVE {
      return Err(LuceneError::illegal_argument(format!(
        "featureValue must be a positive normal float, got: {} for feature {} on field {} which is less than the minimum positive normal float: {}",
        format_java_float(feature_value),
        self.parent_field.fields_data,
        self.name(),
        format_java_float(f32::MIN_POSITIVE)
      )));
    }
    self.feature_value = feature_value;
    Ok(())
  }
}

impl IndexableField for FeatureField {
  fn name(&self) -> &str {
    self.parent_field.name()
  }

  type FieldType<'a>
    = &'a FieldType
  where
    Self: 'a;

  fn field_type(&self) -> Self::FieldType<'_> {
    self.parent_field.field_type()
  }

  fn token_stream<'a, A: Analyzer>(
    &'a mut self,
    _analyzer: &'a A,
    reuse: &'a mut Option<ReusedIndexingTokenStream>,
  ) -> Result<IndexingTokenStream<'a>> {
    if !matches!(reuse, Some(ReusedIndexingTokenStream::Feature(_))) {
      *reuse = Some(ReusedIndexingTokenStream::Feature(FeatureTokenStream::new()));
    }
    let Some(ReusedIndexingTokenStream::Feature(stream)) = reuse else {
      return Err(LuceneError::illegal_state("expected a FeatureTokenStream"));
    };
    let freq_bits = self.feature_value.to_bits();
    let name = self
      .string_value()?
      .ok_or_else(|| LuceneError::illegal_state("missing feature name"))?;
    stream.set_values(&name, (freq_bits >> 15) as i32);
    Ok(reuse.as_mut().map(IndexingTokenStreamEnum3::Reused))
  }

  fn binary_value(&self) -> Result<Option<BinaryValueEnum<'_>>> {
    self.parent_field.binary_value()
  }

  fn take_binary_value(&mut self) -> Result<Option<BytesRef<Vec<u8>>>> {
    self.parent_field.take_binary_value()
  }

  fn string_value(&self) -> Result<Option<Cow<'_, str>>> {
    self.parent_field.string_value()
  }

  fn take_string_value(&mut self) -> Result<Option<String>> {
    self.parent_field.take_string_value()
  }

  fn get_char_sequence_value(&self) -> Result<Option<Cow<'_, str>>> {
    self.parent_field.get_char_sequence_value()
  }

  fn take_reader_value(&mut self) -> Result<Option<ReaderEnum>> {
    self.parent_field.take_reader_value()
  }

  fn numeric_value(&self) -> Result<Option<Number>> {
    self.parent_field.numeric_value()
  }

  type StoredValue<'a>
    = &'a FieldDataEnum
  where
    Self: 'a;

  fn stored_value(&self) -> Result<Option<Self::StoredValue<'_>>> {
    self.parent_field.stored_value()
  }

  fn invertable_type(&self) -> &InvertableType {
    self.parent_field.invertable_type()
  }
}

impl fmt::Display for FeatureField {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    self.parent_field.fmt(f)
  }
}

impl FieldBase for FeatureField {
  fn set_string_value<'a, T: Into<Cow<'a, str>>>(&mut self, value: T) -> Result<()> {
    self.parent_field.set_string_value(value)
  }
}

impl FeatureField {
  /// Returns the full input value before frequency encoding. This can be
  /// used to deduplicate features with the same name before indexing.
  pub fn get_feature_value(&self) -> f32 {
    self.feature_value
  }
}

pub struct FeatureTokenStream {
  attrs: Attributes,
  used: bool,
  value: String,
  freq: i32,
}

impl FeatureTokenStream {
  fn new() -> Self {
    Self {
      attrs: Attributes::default(),
      used: true,
      value: String::new(),
      freq: 0,
    }
  }

  /// Sets the term and its encoded frequency.
  fn set_values(&mut self, value: &str, freq: i32) {
    self.value.clear();
    self.value.push_str(value);
    self.freq = freq;
  }
}

impl TokenStream for FeatureTokenStream {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    if self.used {
      return Ok(false);
    }
    self.attrs.clear_attributes()?;
    self.attrs.append_str(Some(&self.value))?;
    self.attrs.set_term_frequency(self.freq)?;
    self.used = true;
    Ok(true)
  }

  fn reset(&mut self) -> Result<()> {
    self.used = false;
    Ok(())
  }

  fn end(&mut self) -> Result<()> {
    self.default_end()
  }

  fn get_attribute_source(&self) -> &Attributes {
    &self.attrs
  }

  fn get_attribute_source_mut(&mut self) -> &mut Attributes {
    &mut self.attrs
  }
}

impl Closeable for FeatureTokenStream {
  fn close(&mut self) -> Result<()> {
    self.value.clear();
    Ok(())
  }
}

impl FeatureField {
  pub(crate) const MAX_FREQ: i32 = (f32::MAX.to_bits() >> 15) as i32;

  pub(crate) fn decode_feature_value(freq: f32) -> f32 {
    if freq > Self::MAX_FREQ as f32 {
      // A scorer can request an upper bound with f32::MAX. Clamp frequencies
      // above the encodable range before shifting the bits back into place.
      return f32::MAX;
    }
    let tf = freq as i32; // The average used for pivot estimation can have a fractional part. Truncate it.
    let feature_bits = (tf as u32) << 15;
    f32::from_bits(feature_bits)
  }
}

/// The scoring function is selected when building the term scorer.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum FeatureFunction {
  Linear(LinearFunction),
  Log(LogFunction),
  Saturation(SaturationFunction),
  Sigmoid(SigmoidFunction),
}

impl FeatureFunction {
  pub(crate) fn explain(
    &self,
    field: &str,
    feature: &str,
    weight: f32,
    freq: i32,
  ) -> Result<Explanation> {
    match self {
      Self::Linear(function) => function.explain(field, feature, weight, freq),
      Self::Log(function) => function.explain(field, feature, weight, freq),
      Self::Saturation(function) => function.explain(field, feature, weight, freq),
      Self::Sigmoid(function) => function.explain(field, feature, weight, freq),
    }
  }

  pub(crate) fn rewrite<IRC: IndexReaderContext, SIM: Similarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self>> {
    match self {
      Self::Saturation(function) => Ok(function.rewrite(searcher)?.map(Self::Saturation)),
      _ => Ok(None),
    }
  }
}

impl fmt::Display for FeatureFunction {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    match self {
      Self::Linear(function) => fmt::Display::fmt(function, f),
      Self::Log(function) => fmt::Display::fmt(function, f),
      Self::Saturation(function) => fmt::Display::fmt(function, f),
      Self::Sigmoid(function) => fmt::Display::fmt(function, f),
    }
  }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct LinearFunction;

impl LinearFunction {
  pub(crate) fn scorer(&self, weight: f32) -> LinearScorer {
    LinearScorer { weight }
  }

  fn explain(&self, field: &str, feature: &str, weight: f32, freq: i32) -> Result<Explanation> {
    let feature_value = FeatureField::decode_feature_value(freq as f32);
    let scorer = self.scorer(weight);
    let score = scorer.score(freq as f32, 1);
    Ok(Explanation::match_(
      score,
      format!(
        "Linear function on the {field} field for the {feature} feature, computed as w * S from:"
      ),
      [
        Explanation::match_no_details(weight, "w, weight of this function"),
        Explanation::match_no_details(feature_value, "S, feature value"),
      ],
    ))
  }
}

impl fmt::Display for LinearFunction {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.write_str("LinearFunction")
  }
}

pub(crate) struct LinearScorer {
  weight: f32,
}

impl SimScorer for LinearScorer {
  fn score(&self, freq: f32, _norm: i64) -> f32 {
    self.weight * FeatureField::decode_feature_value(freq)
  }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LogFunction {
  scaling_factor: f32,
}

impl LogFunction {
  pub(crate) fn new(scaling_factor: f32) -> Self {
    Self { scaling_factor }
  }
}

impl Eq for LogFunction {}

impl Hash for LogFunction {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.scaling_factor.to_bits().hash(state);
  }
}

impl fmt::Display for LogFunction {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "LogFunction(scalingFactor={})",
      format_java_float(self.scaling_factor)
    )
  }
}

impl LogFunction {
  pub(crate) fn scorer(&self, weight: f32) -> LogScorer {
    LogScorer {
      weight,
      scaling_factor: self.scaling_factor,
    }
  }

  fn explain(&self, field: &str, feature: &str, weight: f32, freq: i32) -> Result<Explanation> {
    let feature_value = FeatureField::decode_feature_value(freq as f32);
    let scorer = self.scorer(weight);
    let score = scorer.score(freq as f32, 1);
    Ok(Explanation::match_(
      score,
      format!(
        "Log function on the {field} field for the {feature} feature, computed as w * log(a + S) from:"
      ),
      [
        Explanation::match_no_details(weight, "w, weight of this function"),
        Explanation::match_no_details(self.scaling_factor, "a, scaling factor"),
        Explanation::match_no_details(feature_value, "S, feature value"),
      ],
    ))
  }
}

pub(crate) struct LogScorer {
  weight: f32,
  scaling_factor: f32,
}

impl SimScorer for LogScorer {
  fn score(&self, freq: f32, _norm: i64) -> f32 {
    let sum = self.scaling_factor + FeatureField::decode_feature_value(freq);
    (f64::from(self.weight) * f64::from(sum).ln()) as f32
  }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SaturationFunction {
  field: Arc<str>,
  feature: Arc<str>,
  pivot: Option<f32>,
}

impl SaturationFunction {
  pub(crate) fn new(field: &str, feature: &str, pivot: Option<f32>) -> Self {
    Self {
      field: field.into(),
      feature: feature.into(),
      pivot,
    }
  }

  fn rewrite<IRC: IndexReaderContext, SIM: Similarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self>> {
    if self.pivot.is_some() {
      return Ok(None);
    }
    let new_pivot =
      FeatureField::compute_pivot_feature_value(searcher, &self.field, &self.feature)?;
    Ok(Some(Self {
      pivot: Some(new_pivot),
      ..self.clone()
    }))
  }
}

impl Eq for SaturationFunction {}

impl Hash for SaturationFunction {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.field.hash(state);
    self.feature.hash(state);
    self.pivot.map(f32::to_bits).hash(state);
  }
}

impl fmt::Display for SaturationFunction {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    match self.pivot {
      Some(pivot) => write!(f, "SaturationFunction(pivot={})", format_java_float(pivot)),
      None => f.write_str("SaturationFunction(pivot=null)"),
    }
  }
}

impl SaturationFunction {
  pub(crate) fn scorer(&self, weight: f32) -> Result<SaturationScorer> {
    let pivot = self
      .pivot
      .ok_or_else(|| LuceneError::illegal_state("Rewrite first"))?;
    Ok(SaturationScorer { weight, pivot })
  }

  fn explain(&self, field: &str, feature: &str, weight: f32, freq: i32) -> Result<Explanation> {
    let feature_value = FeatureField::decode_feature_value(freq as f32);
    let scorer = self.scorer(weight)?;
    let score = scorer.score(freq as f32, 1);
    Ok(Explanation::match_(
      score,
      format!(
        "Saturation function on the {field} field for the {feature} feature, computed as w * S / (S + k) from:"
      ),
      [
        Explanation::match_no_details(weight, "w, weight of this function"),
        Explanation::match_no_details(
          scorer.pivot,
          "k, pivot feature value that would give a score contribution equal to w/2",
        ),
        Explanation::match_no_details(feature_value, "S, feature value"),
      ],
    ))
  }
}

pub(crate) struct SaturationScorer {
  weight: f32,
  pivot: f32,
}

impl SimScorer for SaturationScorer {
  fn score(&self, freq: f32, _norm: i64) -> f32 {
    let f = FeatureField::decode_feature_value(freq);
    // Rewrite f / (f + k) as 1 - k / (f + k) so rounding cannot make the score decrease.
    self.weight * (1.0 - self.pivot / (f + self.pivot))
  }
}

#[derive(Clone, Debug)]
pub(crate) struct SigmoidFunction {
  pivot: f32,
  a: f32,
  pivot_pa: f64,
}

impl SigmoidFunction {
  pub(crate) fn new(pivot: f32, a: f32) -> Self {
    Self {
      pivot,
      a,
      pivot_pa: f64::from(pivot).powf(f64::from(a)),
    }
  }
}

impl PartialEq for SigmoidFunction {
  fn eq(&self, other: &Self) -> bool {
    self.pivot == other.pivot && self.a == other.a
  }
}

impl Eq for SigmoidFunction {}

impl Hash for SigmoidFunction {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.pivot.to_bits().hash(state);
    self.a.to_bits().hash(state);
  }
}

impl fmt::Display for SigmoidFunction {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "SigmoidFunction(pivot={}, a={})",
      format_java_float(self.pivot),
      format_java_float(self.a)
    )
  }
}

impl SigmoidFunction {
  pub(crate) fn scorer(&self, weight: f32) -> SigmoidScorer {
    SigmoidScorer {
      weight,
      a: self.a,
      pivot_pa: self.pivot_pa,
    }
  }

  fn explain(&self, field: &str, feature: &str, weight: f32, freq: i32) -> Result<Explanation> {
    let feature_value = FeatureField::decode_feature_value(freq as f32);
    let scorer = self.scorer(weight);
    let score = scorer.score(freq as f32, 1);
    Ok(Explanation::match_(
      score,
      format!(
        "Sigmoid function on the {field} field for the {feature} feature, computed as w * S^a / (S^a + k^a) from:"
      ),
      [
        Explanation::match_no_details(weight, "w, weight of this function"),
        Explanation::match_no_details(
          self.pivot,
          "k, pivot feature value that would give a score contribution equal to w/2",
        ),
        Explanation::match_no_details(
          self.a,
          "a, exponent, higher values make the function grow slower before k and faster after k",
        ),
        Explanation::match_no_details(feature_value, "S, feature value"),
      ],
    ))
  }
}

pub(crate) struct SigmoidScorer {
  weight: f32,
  a: f32,
  pivot_pa: f64,
}

impl SimScorer for SigmoidScorer {
  fn score(&self, freq: f32, _norm: i64) -> f32 {
    let f = FeatureField::decode_feature_value(freq);
    // Rewrite f^a / (f^a + k^a) as 1 - k^a / (f^a + k^a) for monotonicity despite rounding.
    (f64::from(self.weight)
      * (1.0 - self.pivot_pa / (f64::from(f).powf(f64::from(self.a)) + self.pivot_pa))) as f32
  }
}

impl FeatureField {
  // IDF grows logarithmically, and term frequency and length contributions usually saturate.
  // Cap the multiplier to limit the influence of a static feature on the score.
  const MAX_WEIGHT: f32 = i64::BITS as f32;

  /// Scores documents as `weight * S` for the value S of `feature_name` in `field_name`.
  /// The weight must be in `(0, 64]`.
  pub fn new_linear_query(field_name: &str, feature_name: &str, weight: f32) -> Result<Query> {
    if weight <= 0.0 || weight > Self::MAX_WEIGHT {
      return Err(LuceneError::illegal_argument(format!(
        "weight must be in (0, {:?}], got: {}",
        Self::MAX_WEIGHT,
        format_java_float(weight)
      )));
    }
    let function = FeatureFunction::Linear(LinearFunction);
    let mut q: Query = FeatureQuery::new(field_name, feature_name, function).into();
    if weight != 1.0 {
      q = BoostQuery::new(q, weight)?.into();
    }
    Ok(q)
  }

  /// Scores documents as `weight * log(scaling_factor + S)` for the feature value S.
  /// The weight must be in `(0, 64]` and the scaling factor must be finite and at least one.
  pub fn new_log_query(
    field_name: &str,
    feature_name: &str,
    weight: f32,
    scaling_factor: f32,
  ) -> Result<Query> {
    if weight <= 0.0 || weight > Self::MAX_WEIGHT {
      return Err(LuceneError::illegal_argument(format!(
        "weight must be in (0, {:?}], got: {}",
        Self::MAX_WEIGHT,
        format_java_float(weight)
      )));
    }
    if scaling_factor < 1.0 || !scaling_factor.is_finite() {
      return Err(LuceneError::illegal_argument(format!(
        "scalingFactor must be >= 1, got: {}",
        format_java_float(scaling_factor)
      )));
    }
    let function = FeatureFunction::Log(LogFunction::new(scaling_factor));
    let mut q: Query = FeatureQuery::new(field_name, feature_name, function).into();
    if weight != 1.0 {
      q = BoostQuery::new(q, weight)?.into();
    }
    Ok(q)
  }

  /// Scores documents as `weight * S / (S + pivot)` for the feature value S.
  /// The weight must be in `(0, 64]`. The pivot is the positive, finite feature value
  /// that contributes half the weight.
  pub fn new_saturation_query_with_pivot(
    field_name: &str,
    feature_name: &str,
    weight: f32,
    pivot: f32,
  ) -> Result<Query> {
    Self::new_saturation_query_impl(field_name, feature_name, weight, Some(pivot))
  }

  /// Like [`Self::new_saturation_query_with_pivot`], with a weight of one and a pivot
  /// estimated from index statistics. The pivot approximates the geometric mean of
  /// the feature values in the index.
  pub fn new_saturation_query(field_name: &str, feature_name: &str) -> Result<Query> {
    Self::new_saturation_query_impl(field_name, feature_name, 1.0, None)
  }

  /// An absent pivot is resolved at rewrite time.
  fn new_saturation_query_impl(
    field_name: &str,
    feature_name: &str,
    weight: f32,
    pivot: Option<f32>,
  ) -> Result<Query> {
    if weight <= 0.0 || weight > Self::MAX_WEIGHT {
      return Err(LuceneError::illegal_argument(format!(
        "weight must be in (0, {:?}], got: {}",
        Self::MAX_WEIGHT,
        format_java_float(weight)
      )));
    }
    if let Some(pivot) = pivot
      && (pivot <= 0.0 || !pivot.is_finite())
    {
      return Err(LuceneError::illegal_argument(format!(
        "pivot must be > 0, got: {}",
        format_java_float(pivot)
      )));
    }
    let function =
      FeatureFunction::Saturation(SaturationFunction::new(field_name, feature_name, pivot));
    let mut q: Query = FeatureQuery::new(field_name, feature_name, function).into();
    if weight != 1.0 {
      q = BoostQuery::new(q, weight)?.into();
    }
    Ok(q)
  }

  /// Scores documents as `weight * S^exp / (S^exp + pivot^exp)`.
  /// The weight must be in `(0, 64]`. The pivot and exponent must be positive and finite.
  /// At the pivot the score is half the weight. Increasing the exponent lowers
  /// scores below the pivot and raises them above it.
  pub fn new_sigmoid_query(
    field_name: &str,
    feature_name: &str,
    weight: f32,
    pivot: f32,
    exp: f32,
  ) -> Result<Query> {
    if weight <= 0.0 || weight > Self::MAX_WEIGHT {
      return Err(LuceneError::illegal_argument(format!(
        "weight must be in (0, {:?}], got: {}",
        Self::MAX_WEIGHT,
        format_java_float(weight)
      )));
    }
    if pivot <= 0.0 || !pivot.is_finite() {
      return Err(LuceneError::illegal_argument(format!(
        "pivot must be > 0, got: {}",
        format_java_float(pivot)
      )));
    }
    if exp <= 0.0 || !exp.is_finite() {
      return Err(LuceneError::illegal_argument(format!(
        "exp must be > 0, got: {}",
        format_java_float(exp)
      )));
    }
    let function = FeatureFunction::Sigmoid(SigmoidFunction::new(pivot, exp));
    let mut q: Query = FeatureQuery::new(field_name, feature_name, function).into();
    if weight != 1.0 {
      q = BoostQuery::new(q, weight)?.into();
    }
    Ok(q)
  }

  /// Estimates a pivot for the saturation function from documents that have
  /// this feature. The average encoded frequency is the total term frequency
  /// divided by the document frequency. Decoding that average approximates
  /// the geometric mean because the upper bits encode the exponent.
  ///
  /// An absent feature never contributes a score. Use `1.0` as a positive
  /// pivot in that case to avoid dividing by zero.
  pub(crate) fn compute_pivot_feature_value<IRC: IndexReaderContext, SIM: Similarity>(
    searcher: &IndexSearcher<IRC, SIM>,
    feature_field: &str,
    feature_name: &str,
  ) -> Result<f32> {
    let term = Term::from_text(feature_field, feature_name);
    let states = term_states::build(searcher, term, true)?;
    if states.doc_freq()? == 0 {
      // Avoid division by zero. An absent feature will never be scored.
      return Ok(1.0);
    }
    let avg_freq = (states.total_term_freq()? as f64 / f64::from(states.doc_freq()?)) as f32;
    Ok(Self::decode_feature_value(avg_freq))
  }

  /// Sorts by the value of a feature in descending order. Each hit's FieldDoc
  /// contains the feature value as an f32. Missing values are treated as zero.
  pub fn new_feature_sort<F: Into<String>, N: Into<String>>(
    field: F,
    feature_name: N,
  ) -> Result<FeatureSortField> {
    FeatureSortField::new(field.into(), feature_name.into())
  }

  /// Creates a value source for the named feature. It reads term frequencies
  /// from postings and decodes them as feature values without using document
  /// scores. In a leaf without this feature the source returns no values.
  pub fn new_double_values<F: Into<String>, N: AsRef<str>>(
    field: F,
    feature_name: N,
  ) -> FeatureDoubleValuesSource {
    FeatureDoubleValuesSource::new(field, feature_name)
  }
}
