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
//! General-purpose attributes for text analysis.

pub mod bytes_term_attribute;
pub mod bytes_term_attribute_impl;
pub mod char_term_attribute;
pub mod char_term_attribute_impl;
pub mod dummy;
pub mod flags_attribute;
pub mod keyword_attribute;
pub mod offset_attribute;
pub mod packed_token_and_binary;
pub mod packed_token_attribute_impl;
pub mod payload_attribute;
pub mod position_increment_attribute;
pub mod position_length_attribute;
pub mod term_frequency_attribute;
pub mod term_to_bytes_ref_attribute;
pub mod type_attribute;
