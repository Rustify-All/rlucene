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

/// Marker for a reader that filters a wrapped leaf reader.
///
/// A filtering reader can transform data, supply additional state and forward
/// other operations to its input. This marker supplies no forwarding methods
/// and does not manage the lifetime of the input.
///
/// * Keep the live-document bits and the document count consistent when
///   filtering documents. Document counts are queried frequently, so avoid
///   redundant open-state checks on this path.
/// * If content is unchanged, consider forwarding both cache helpers.
/// * When filters are nested, the immediate input may itself be a filter.
///   Reaching the original reader requires following the entire chain.
pub trait FilterLeafReader {}

/// Marker for a filter constructed over an underlying `Fields` implementation.
#[allow(dead_code)]
pub struct FilterFields;

/// Marker for a filter constructed over an underlying `Terms` implementation.
///
/// If the filter preserves term and document order and intersects terms with
/// automata, specializing `intersect` can improve performance.
#[allow(dead_code)]
pub struct FilterTerms;
/// Marker for a filter constructed over an underlying `TermsEnum` implementation.
#[allow(dead_code)]
pub struct FilterTermsEnum;
