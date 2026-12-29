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
//! Test scenarios for virtual filesystems and filesystem diagnostics.
//!
//! The ignored cases track behavior that depends on filesystem providers
//! unavailable in this test harness. They cover leaked file handles, logging
//! of destructive operations, Windows restrictions on open files, skipping
//! physical `fsync` calls, extra directory entries and deterministic
//! shuffling of directory listings.

pub mod mock_file_system_test_case;
