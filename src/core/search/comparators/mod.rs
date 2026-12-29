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
//! Comparators determine the sort order of hits when
//! [`TopFieldCollector`](super::top_field_collector::TopFieldCollector) collects the top results.

pub mod doc_comparator;
pub(crate) mod double_comparator;
pub(crate) mod float_comparator;
pub mod int_comparator;
pub(crate) mod long_comparator;
pub mod min_doc_iterator;
pub mod numeric_comparator;
pub(crate) mod term_ord_val_comparator;
