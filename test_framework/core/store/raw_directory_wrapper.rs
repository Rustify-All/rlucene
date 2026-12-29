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
use crate::test_framework::core::store::base_directory_wrapper::BaseDirectoryWrapper;

/// Forwards directory operations to the wrapped directory and retains the
/// optional integrity check on close. Use this wrapper to exercise the underlying
/// directory directly. Use
/// [`MockDirectoryWrapper`](crate::test_framework::core::store::mock_directory_wrapper::MockDirectoryWrapper)
/// for extra assertions and simulated failures.
pub(crate) type RawDirectoryWrapper<D> = BaseDirectoryWrapper<D>;
