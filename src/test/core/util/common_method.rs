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

/// Checks lengths first, then reports the first pair of unequal elements.
pub fn assert_vecs_equal<T>(expected: &[T], actual: &[T])
where
  T: PartialEq + std::fmt::Debug,
{
  if expected.len() != actual.len() {
    assert_eq!(expected.len(), actual.len(),);
  }

  for (exp, act) in expected.iter().zip(actual.iter()) {
    if exp != act {
      assert_eq!(exp, act,);
    }
  }
}
