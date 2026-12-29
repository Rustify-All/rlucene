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
//! Support for testing storage. `MockDirectoryWrapper` wraps a directory
//! implementation to perform additional checks.

pub mod base_chunked_directory_test_case;
pub mod base_data_output_test_case;
pub mod base_directory_test_case;
pub mod base_directory_wrapper;
pub mod base_lock_factory_test_case;
pub mod corrupting_index_output;
pub mod mock_directory_wrapper;
pub mod mock_index_input_wrapper;
pub mod mock_index_output_wrapper;
pub mod raw_directory_wrapper;
pub mod serial_io_counting_directory;
pub(crate) mod test_nrt_caching_directory;
