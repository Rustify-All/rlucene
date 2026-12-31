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
//! Character filters transform text before tokenization and map offsets back through the chain of
//! readers. Both lengths and corrections are measured in UTF-16 code units.
//!
//! Equal-length substitutions need no adjustment. For a shorter replacement, including a
//! deletion, add the length difference to the cumulative correction at the output end of the
//! replacement. For a longer replacement, start where the original substring would have ended in
//! the output. Decrease the correction by one at each extra output position so that the added
//! units map back to the same input position.
pub mod base_char_filter;
pub mod html_strip_char_filter;
pub mod html_strip_char_filter_factory;
pub mod mapping_char_filter;
pub mod mapping_char_filter_factory;
pub mod normalize_char_map;
