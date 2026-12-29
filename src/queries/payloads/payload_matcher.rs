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

use crate::core::index::bytes_ref::BytesRef;
use crate::core::util::access::ByteSource;
use crate::core::util::error::lucene_error::Result;

/// Determines whether two payloads match.
pub(super) trait PayloadMatcher {
  /// Returns `true` if the two [`BytesRef`] values match and `false` otherwise.
  /// The first argument, `source`, is the reference. The second, `payload`,
  /// is the value tested against that reference.
  fn compare_payload<S: ByteSource, P: ByteSource>(
    &self,
    source: &BytesRef<S>,
    payload: &BytesRef<P>,
  ) -> Result<bool>;
}
