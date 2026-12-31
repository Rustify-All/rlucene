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
use crate::analysis::common::analysis_impl::util::rolling_char_buffer::RollingCharBuffer;
use crate::core::analysis::reader::StringReader;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::util::lucene_test_case::{at_least, random};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::RngExt;

#[allow(dead_code)] // for quick search
struct TestRollingCharBuffer;

#[test]
fn test() -> Result<()> {
  let iters = at_least(&mut random(), 100);
  let mut buffer = RollingCharBuffer::new();
  let mut rng = random();
  for _ in 0..iters {
    let string_len = if rng.random() {
      rng.random_range(0..50)
    } else {
      rng.random_range(0..20000)
    };
    let s = if string_len == 0 {
      String::new()
    } else {
      TestUtil::random_unicode_string_with_len(&mut rng, string_len)
    };
    let units: Vec<u16> = s.encode_utf16().collect();
    buffer.reset(StringReader::new(s));
    let mut next_read = 0;
    let mut avail_count = 0;
    while next_read < units.len() {
      if avail_count == 0 || rng.random() {
        // Read next char
        assert_eq!(i32::from(units[next_read]), buffer.get(next_read)?);
        next_read += 1;
        avail_count += 1;
      } else if rng.random() {
        // Read previous char
        let pos = rng.random_range(next_read - avail_count..next_read);
        assert_eq!(i32::from(units[pos]), buffer.get(pos)?);
      } else {
        // Read slice
        let length = if avail_count == 1 {
          1
        } else {
          rng.random_range(1..=avail_count)
        };
        let start = if length == avail_count {
          next_read - avail_count
        } else {
          next_read - avail_count + rng.random_range(0..avail_count - length)
        };
        assert_eq!(
          units[start..start + length],
          buffer.get_range(start, length)
        );
      }
      if avail_count > 0 && rng.random_range(0..20) == 17 {
        let to_free = rng.random_range(0..avail_count);
        buffer.free_before(next_read - (avail_count - to_free));
        avail_count -= to_free;
      }
    }
  }
  Ok(())
}
