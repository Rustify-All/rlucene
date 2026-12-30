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

use crate::core::document::long_range::LongRange;
use crate::core::util::error::lucene_error::Result;

#[allow(dead_code)] // Checks the display order of the range bounds.
struct TestLongRange;

#[test]
fn test_to_string_long_range() -> Result<()> {
  let range = LongRange::new("foo", [1, 11, 21, 31], [2, 12, 22, 32])?;

  assert_eq!(
    "LongRange <foo: [1 : 2] [11 : 12] [21 : 22] [31 : 32]>",
    range.to_string()
  );
  Ok(())
}
