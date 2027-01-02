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
/// Donna Harman's minimal English plural stemmer from *How Effective Is Suffixing?*.
pub(super) struct EnglishMinimalStemmer;
impl EnglishMinimalStemmer {
  pub(super) fn stem(&self, s: &mut [char], len: usize) -> usize {
    // A supplementary character followed by 's' meets the three-code-unit minimum.
    if len < 2 || (len == 2 && s[0].len_utf16() == 1) || s[len - 1] != 's' {
      return len;
    }
    let penultimate = s[len - 2];
    if penultimate == 'u' || penultimate == 's' {
      return len;
    }
    if penultimate == 'e' {
      if len > 3 && s[len - 3] == 'i' && s[len - 4] != 'a' && s[len - 4] != 'e' {
        s[len - 3] = 'y';
        return len - 2;
      }
      let c = s[len - 3];
      if c == 'i' || c == 'a' || c == 'o' || c == 'e' {
        return len;
      }
      // Intentionally fall through.
    }
    len - 1
  }
}
